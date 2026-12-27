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

  const failed = (reason) => () => send({ event: 'failed', reason });

  function create(volume) {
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
    start({ volume }) {
      if (sdk) return sdk.connect();
      window.onSpotifyWebPlaybackSDKReady = () => create(volume);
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
    volume: ({ volume }) => sdk?.setVolume(volume),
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
