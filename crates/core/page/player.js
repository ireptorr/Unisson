// Le seul JavaScript du projet : le lecteur officiel de Spotify n'existe que sous cette forme.
// Cette page invisible transmet ses événements au cœur en Rust et exécute ses ordres, rien de plus.
(() => {
  const key = window.unissonKey ?? location.hash.slice(1);
  const waiting = [];
  let socket = null;
  let sdk = null;

  const send = (message) => socket?.readyState === WebSocket.OPEN && socket.send(JSON.stringify(message));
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
    sdk.addListener('player_state_changed', (state) => send({ event: 'state', state }));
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
    pause: () => sdk?.pause(),
    resume: () => sdk?.resume(),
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
