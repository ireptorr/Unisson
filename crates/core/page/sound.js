// Branche le traitement du son d'Unisson, écrit en Rust (crates/sound), sur l'élément audio du lecteur de Spotify.
// Ce script est posé dans le cadre du lecteur avant tout le reste. Il ne touche à rien tant qu'aucun réglage ne le demande.
(() => {
  // Notre propre page joue les fichiers de l'ordinateur : ils passent par le même traitement.
  const ours = window === window.parent && location.pathname === '/player';
  if (window.unissonSound || (!ours && location.host !== 'sdk.scdn.co')) return;
  window.unissonSound = true;
  const CODE = '{{SOUND}}';
  const MEMORY = 'unisson-volumes';

  let set = { quality: 0, crossfade: 0, gapless: false, bands: null, mono: false, level: null, speed: 1 };
  let player = null;
  let element = null;
  let graph = null;
  let context = null;
  let failed = false;
  // Titre annoncé par le lecteur, puis adresse de celui que joue l'élément.
  let named = null;
  let playing = null;
  let report = { lead: 0, loudness: NaN, listened: 0, heard: false };

  const { port1: outside, port2 } = new MessageChannel();
  outside.onmessage = ({ data }) => orders[data[0]]?.(data[1]);
  if (ours) window.unissonFileSound = port2;
  else window.parent.postMessage('unisson-sound', location.ancestorOrigins?.[0] ?? '*', [port2]);

  // --- Qualité : la fonction existe dans le lecteur, il suffit de tenir l'objet qui la porte. ---
  if (!ours) Object.defineProperty(Object.prototype, '_abrManager', {
    configurable: true,
    set(value) {
      Object.defineProperty(this, '_abrManager', { configurable: true, enumerable: true, writable: true, value });
      if (typeof this.setPreferredBitrate !== 'function') return;
      delete Object.prototype._abrManager;
      player = this;
      queueMicrotask(quality);
    },
  });

  function quality() {
    try {
      player?.setPreferredBitrate(set.quality);
    } catch (error) {
      console.warn('qualité inchangée', error);
    }
  }

  // --- Volume mesuré de chaque titre, pour l'ajuster dès la première note la fois suivante. ---
  const volumes = new Map();
  try {
    for (const [uri, lufs] of JSON.parse(localStorage.getItem(MEMORY) ?? '[]')) volumes.set(uri, lufs);
  } catch {
    localStorage.removeItem(MEMORY);
  }

  function remember() {
    if (!/^spotify:(track|local):/.test(playing ?? '') || !(report.listened > 45) || !Number.isFinite(report.loudness)) return;
    volumes.delete(playing);
    volumes.set(playing, Math.round(report.loudness * 10) / 10);
    while (volumes.size > 5000) volumes.delete(volumes.keys().next().value);
    try {
      localStorage.setItem(MEMORY, JSON.stringify([...volumes]));
    } catch {
      volumes.clear();
    }
  }

  // --- Le graphe audio ---
  const WORKLET = `registerProcessor('unisson', class extends AudioWorkletProcessor {
    constructor({ processorOptions: { code } }) {
      super();
      this.sound = new WebAssembly.Instance(new WebAssembly.Module(code)).exports;
      this.sound.open(sampleRate);
      this.turn = 0;
      this.titles = 0;
      this.heard = false;
      this.port.onmessage = ({ data: [name, ...values] }) => {
        const result = this.sound[name](...values);
        if (name === 'begin') this.titles += 1;
        if (name === 'pace') this.port.postMessage({ pace: result });
      };
    }
    view(address) {
      if (this.memory !== this.sound.memory.buffer) this.memory = this.sound.memory.buffer;
      return new Float32Array(this.memory, address, 256);
    }
    process([source], [target]) {
      const { sound } = this;
      const into = this.view(sound.input());
      const [left, right = left] = source;
      if (left) {
        into.set(left);
        into.set(right, 128);
        this.heard ||= left.some((value) => value !== 0);
      } else into.fill(0);
      sound.process();
      const out = this.view(sound.output());
      target[0].set(out.subarray(0, 128));
      target[1]?.set(out.subarray(128));
      if (++this.turn % 32 === 0) {
        const [lead, loudness, listened] = [sound.lead(), sound.loudness(), sound.listened()];
        this.port.postMessage({ titles: this.titles, heard: this.heard, lead, loudness, listened });
      }
      return true;
    }
  });`;

  let titles = 0;
  const tell = (...message) => graph?.port.postMessage(message);
  function begin(known) {
    if (!graph) return;
    titles += 1;
    tell('begin', known);
  }
  const wanted = () => set.crossfade > 0 || set.gapless || set.mono || set.bands !== null || set.level !== null;

  function adjust() {
    tell('transition', set.crossfade, set.gapless);
    for (let band = 0; band < 6; band += 1) tell('band', band, set.bands?.[band] ?? 0);
    tell('mono', set.mono);
    tell('level', set.level ?? NaN);
  }

  async function build() {
    context = new AudioContext({ latencyHint: 'playback' });
    const url = URL.createObjectURL(new Blob([WORKLET], { type: 'text/javascript' }));
    await context.audioWorklet.addModule(url);
    URL.revokeObjectURL(url);
    await Promise.race([context.resume(), new Promise((_, refuse) => setTimeout(refuse, 3000))]);
    const code = Uint8Array.from(atob(CODE), (letter) => letter.charCodeAt(0));
    const node = new AudioWorkletNode(context, 'unisson', { outputChannelCount: [2], processorOptions: { code } });
    node.onprocessorerror = () => give('traitement arrêté');
    node.port.onmessage = ({ data }) => {
      if (data.pace) return arrive(data.pace);
      // Parti avant le changement de titre, ce relevé parle encore du précédent.
      if (data.titles !== titles) return;
      report = data;
      outside.postMessage({ lead: data.lead });
    };
    node.connect(context.destination);
    graph = node;
    adjust();
  }

  let building = null;
  async function ready() {
    if (!wanted() || failed || !element) return;
    try {
      await (building ??= build());
      if (element && !element.unisson) attach(element);
    } catch (error) {
      give(String(error));
    }
  }

  /// Sans retour possible : un élément relié à un graphe ne sort plus ailleurs. La page repart alors à neuf.
  function give(reason) {
    if (failed) return;
    failed = true;
    outside.postMessage({ failed: reason });
  }

  // --- L'élément audio ---
  const natural = (name) => Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, name);
  const rate = natural('playbackRate');
  const fallback = natural('defaultPlaybackRate');
  const loud = natural('volume');

  let pace = 1;
  let arrive = () => {};
  let paced = Promise.resolve();
  let last = 0;

  /// La vitesse choisie ne vaut que pour les podcasts.
  const tempo = () => (playing?.startsWith('spotify:episode:') ? set.speed : 1);

  /// Vitesse vraie : celle que l'utilisateur entend, fois celle qui donne de l'avance.
  function speed(of) {
    const real = tempo() * pace;
    of.preservesPitch = pace === 1;
    if (rate.get.call(of) !== real) rate.set.call(of, real);
    if (fallback.get.call(of) !== real) fallback.set.call(of, real);
  }

  function choose(of) {
    if (!of.unisson) return;
    // À une autre vitesse que la normale, la réserve n'a pas à grossir.
    const left = tempo() === 1 && Number.isFinite(of.duration) ? of.duration - of.currentTime : 0;
    paced = new Promise((done) => {
      setTimeout(done, 500);
      arrive = (value) => {
        pace = value;
        speed(of);
        done();
      };
    });
    tell('pace', left);
  }

  function attach(of) {
    of.unisson = true;
    const mine = (name, get, change) => Object.defineProperty(of, name, { configurable: true, get, set: change });
    // Le volume se règle après la réserve, sinon il s'entendrait avec le retard du fondu.
    let volume = loud.get.call(of);
    loud.set.call(of, 1);
    tell('volume', volume);
    mine('volume', () => volume, (value) => {
      volume = value;
      tell('volume', value);
      of.dispatchEvent(new Event('volumechange'));
    });
    mine('playbackRate', tempo, () => speed(of));
    mine('defaultPlaybackRate', tempo, () => speed(of));
    const play = of.play;
    of.play = () => {
      wake();
      return paced.then(() => play.call(of));
    };
    context.createMediaElementSource(of).connect(graph);
    begin(volumes.get(playing) ?? NaN);
    choose(of);
    if (!of.paused) tell('flow', true);
    tell('freeze', of.paused);
    watch(of);
  }

  let sleep = 0;
  /// En pause, plus rien à calculer : le fil audio s'arrête au bout de quelques secondes.
  function rest() {
    clearTimeout(sleep);
    sleep = setTimeout(() => element?.paused && context?.suspend(), 5000);
  }

  function wake() {
    clearTimeout(sleep);
    context?.resume();
  }

  /// Certains systèmes ne laissent sortir que du silence d'un titre protégé : mieux vaut alors rendre le son.
  function watch(of) {
    const from = of.currentTime;
    const timer = setInterval(() => {
      if (report.heard) clearInterval(timer);
      else if (!of.paused && of.currentTime > from + 15) {
        clearInterval(timer);
        give('silence');
      }
    }, 1000);
  }

  function leave(of) {
    const ended = of.finished || (of.length > 0 && of.length - last < 0.8);
    remember();
    [playing, named] = [null, null];
    tell(ended ? 'end' : 'cut');
    begin(NaN);
    outside.postMessage({ lead: 0 });
    report = { ...report, lead: 0, loudness: NaN, listened: 0 };
    [of.finished, of.length, last] = [false, 0, 0];
    pace = 1;
  }

  function enter() {
    // Le lecteur annonce le titre un peu avant ou un peu après l'avoir lancé : la durée dit si c'est bien lui.
    if (playing || !named || element.paused || Math.abs(element.duration - named.duration) > 2) return;
    playing = named.uri;
    const known = volumes.get(playing);
    if (known !== undefined) tell('known', known);
    if (tempo() !== 1) retime();
  }

  function retime() {
    if (element.unisson) choose(element);
    else speed(element);
  }

  const reactions = {
    emptied: (of) => of.length > 0 && leave(of),
    loadedmetadata(of) {
      of.length = of.duration;
      element = of;
      choose(of);
      ready();
    },
    durationchange: (of) => (of.length = of.duration),
    timeupdate: (of) => of.currentTime > 0 && (last = of.currentTime),
    seeking(of) {
      // Au chargement, le lecteur se place lui-même : il n'y a encore rien à oublier.
      last = of.currentTime;
      if (playing) {
        tell('flow', false);
        tell('seek');
      }
      choose(of);
    },
    play() {
      wake();
      tell('freeze', false);
    },
    playing(of) {
      speed(of);
      tell('flow', true);
      enter();
      wake();
    },
    waiting: () => tell('flow', false),
    pause(of) {
      tell('flow', false);
      if (!of.ended) tell('freeze', true);
      rest();
    },
    ended(of) {
      of.finished = true;
      tell('end');
    },
  };

  const create = Document.prototype.createElement;
  Document.prototype.createElement = function (name, ...rest) {
    const made = create.call(this, name, ...rest);
    if (made instanceof HTMLMediaElement) {
      for (const [event, react] of Object.entries(reactions)) made.addEventListener(event, () => react(made));
    }
    return made;
  };

  // --- Ce que demande Unisson ---
  const orders = {
    set(next) {
      const { quality: bitrate, speed: before } = set;
      set = next;
      if (set.quality !== bitrate) quality();
      adjust();
      if (element && set.speed !== before) retime();
      ready();
    },
    track(title) {
      named = title;
      if (element) enter();
    },
    freeze(on) {
      if (!on) wake();
      tell('freeze', on);
    },
  };
})();
