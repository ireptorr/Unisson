// Le seul JavaScript du projet : le lecteur officiel de Spotify n'existe que sous cette forme.
// Cette page invisible transmet ses événements au cœur en Rust et exécute ses ordres, rien de plus.
(() => {
  const key = window.unissonKey ?? location.hash.slice(1);
  const waiting = [];
  let socket = null;
  let sdk = null;
  // Le traitement du son vit dans le cadre de Spotify (sound.js). Hors de l'application, il n'y en a pas.
  let sound = null;
  let tuning = null;
  let lead = 0;

  const send = (message) => socket?.readyState === WebSocket.OPEN && socket.send(JSON.stringify(message));
  window.addEventListener('message', (event) => {
    if (event.data !== 'unisson-sound' || event.origin !== 'https://sdk.scdn.co') return;
    event.stopImmediatePropagation();
    [sound] = event.ports;
    sound.onmessage = ({ data }) => {
      lead = data.lead ?? lead;
      if (data.failed) send({ event: 'sound_failed', reason: data.failed });
    };
    if (tuning) sound.postMessage(['set', tuning]);
  });

  // --- La voix du DJ, par-dessus la musique qui baisse. ---
  const DUCKED = 0.25;
  let volume = 1;
  let voice = null;
  let current = null;
  let shown = 1;
  let ramp = 0;

  function settle() {
    clearInterval(ramp);
    const goal = voice ? DUCKED : 1;
    ramp = setInterval(() => {
      shown = Math.abs(goal - shown) < 0.1 ? goal : shown + Math.sign(goal - shown) * 0.1;
      sdk?.setVolume(volume * shown);
      if (shown === goal) clearInterval(ramp);
    }, 50);
  }

  function hush() {
    if (!voice) return;
    voice.audio.onended = null;
    voice.audio.onerror = null;
    voice.audio.pause();
    voice = null;
    settle();
  }

  function speak([first, ...rest]) {
    if (!first) return hush();
    const audio = new Audio(first);
    audio.volume = volume;
    audio.onended = () => speak(rest);
    audio.onerror = audio.onended;
    voice = { audio, uri: current };
    settle();
    return audio.play().catch(() => voice?.audio === audio && hush());
  }

  // --- La vidéo d'un titre, découpée en images que l'interface en Rust fait défiler. ---
  const STEP = 1 / 15;
  const LONGEST = 10;
  const HEIGHT = 720;
  let cutting = 0;

  const heard = (target, name) =>
    new Promise((resolve, reject) => {
      target.addEventListener(name, resolve, { once: true });
      target.addEventListener('error', reject, { once: true });
    });

  async function cut(uri, file) {
    cutting += 1;
    const turn = cutting;
    const bytes = Uint8Array.from(atob(file), (letter) => letter.charCodeAt(0));
    const address = URL.createObjectURL(new Blob([bytes], { type: 'video/mp4' }));
    const video = document.createElement('video');
    const frames = [];
    try {
      Object.assign(video, { muted: true, preload: 'auto', src: address });
      await heard(video, 'loadeddata');
      const scale = Math.min(1, HEIGHT / video.videoHeight);
      const canvas = document.createElement('canvas');
      canvas.width = Math.round(video.videoWidth * scale);
      canvas.height = Math.round(video.videoHeight * scale);
      const pen = canvas.getContext('2d');
      const end = Math.min(video.duration, LONGEST) - STEP / 2;
      for (let at = STEP / 2; at < end && turn === cutting; at += STEP) {
        video.currentTime = at;
        await heard(video, 'seeked');
        pen.drawImage(video, 0, 0, canvas.width, canvas.height);
        frames.push(canvas.toDataURL('image/jpeg', 0.75).split(',')[1]);
      }
    } catch (error) {
      console.warn('vidéo illisible', error);
    } finally {
      URL.revokeObjectURL(address);
      video.removeAttribute('src');
    }
    if (turn === cutting) send({ event: 'frames', uri, step: Math.round(STEP * 1000), frames });
  }

  const failed = (reason) => () => send({ event: 'failed', reason });

  function create() {
    sdk = new window.Spotify.Player({
      name: 'Unisson',
      volume,
      enableMediaSession: true,
      getOAuthToken(give) {
        waiting.push(give);
        send({ event: 'token' });
      },
    });
    sdk.addListener('ready', ({ device_id: device }) => send({ event: 'ready', device }));
    sdk.addListener('not_ready', () => send({ event: 'lost' }));
    sdk.addListener('player_state_changed', (state) => {
      if (state) {
        current = state.track_window.current_track?.uri;
        if (voice && voice.uri !== current) hush();
        else if (state.paused) voice?.audio.pause();
        else voice?.audio.play().catch(hush);
        sound?.postMessage(['track', { uri: state.track_window.current_track?.uri, duration: state.duration / 1000 }]);
        // Le lecteur prend de l'avance pour le fondu : on annonce ce qui s'entend, pas ce qu'il a déjà lu.
        state.position = Math.max(0, state.position - lead * 1000);
      }
      send({ event: 'state', state });
    });
    sdk.addListener('playback_error', () => send({ event: 'unplayable' }));
    sdk.addListener('initialization_error', failed('unsupported'));
    sdk.addListener('authentication_error', failed('refused'));
    sdk.addListener('account_error', failed('premium'));
    sdk.connect();
  }

  const orders = {
    start({ volume: first }) {
      volume = first;
      if (sdk) return sdk.connect();
      window.onSpotifyWebPlaybackSDKReady = create;
      const script = document.createElement('script');
      script.src = 'https://sdk.scdn.co/spotify-player.js';
      script.onerror = () => {
        script.remove();
        failed('download')();
      };
      return document.head.append(script);
    },
    token({ token }) {
      for (const give of waiting.splice(0)) give(token);
    },
    pause() {
      sound?.postMessage(['freeze', true]);
      sdk?.pause();
    },
    resume() {
      sound?.postMessage(['freeze', false]);
      sdk?.resume();
    },
    sound({ tuning: next }) {
      tuning = next;
      sound?.postMessage(['set', next]);
    },
    next: () => sdk?.nextTrack(),
    previous: () => sdk?.previousTrack(),
    seek: ({ position }) => sdk?.seek(position),
    volume({ volume: next }) {
      volume = next;
      if (voice) voice.audio.volume = next;
      sdk?.setVolume(volume * shown);
    },
    say({ voices }) {
      hush();
      speak(voices);
    },
    canvas: ({ uri, video }) => cut(uri, video),
    // Le SDK ne se décharge pas : changer de compte repart d'une page neuve.
    reset() {
      sdk?.disconnect();
      location.reload();
    },
  };

  function connect() {
    socket = new WebSocket(`ws://${location.host}/player-socket?key=${encodeURIComponent(key)}`);
    socket.onmessage = ({ data }) => {
      const order = JSON.parse(data);
      orders[order.do]?.(order);
    };
    socket.onclose = () => setTimeout(connect, 1000);
  }
  connect();
})();
