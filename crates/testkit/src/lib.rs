//! Un monde de test : un faux Spotify, le vrai serveur d'amis, et des gens qui ont chacun
//! leur cœur d'application et un faux lecteur branché dessus.
//!
//! Tout est synchrone vu d'ici, parce qu'un [`Core`] amène son propre moteur asynchrone.
#![allow(clippy::unwrap_used)]

mod chats;
#[cfg(unix)]
mod discord;
mod player;
mod releases;
mod spotify;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use unisson_core::{Command, Config, Core, OpenData, State, Updates};

#[cfg(unix)]
pub use discord::FakeDiscord;
pub use player::FakePlayer;
pub use releases::{Publisher, package};
pub use spotify::{BLEND_LINK, JAM_LINK, JAM_SHORT_LINK, LOCKED, SPEAKER, Spotify, uri};

const PATIENCE: Duration = Duration::from_secs(12);
static WORLDS: AtomicU32 = AtomicU32::new(0);

pub struct World {
    pub spotify: Spotify,
    runtime: Runtime,
    pub folder: PathBuf,
    server: String,
    /// À part, pour que l'arrêter coupe aussi les connexions ouvertes.
    server_runtime: Option<Runtime>,
}

impl Default for World {
    fn default() -> Self {
        Self::new()
    }
}

impl World {
    pub fn new() -> Self {
        let runtime = Runtime::new().unwrap();
        let folder = std::env::temp_dir().join(format!("unisson-{}-{}", std::process::id(), WORLDS.fetch_add(1, Ordering::Relaxed)));
        std::fs::create_dir_all(&folder).unwrap();
        let spotify = runtime.block_on(Spotify::start());
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let mut world = Self { spotify, folder, server, server_runtime: None, runtime };
        world.serve(listener.into_std().unwrap());
        world
    }

    fn serve(&mut self, listener: std::net::TcpListener) {
        let config = unisson_server::Config {
            database: self.folder.join("amis.db"),
            spotify_api: self.spotify.url.clone(),
            jam_grace: Duration::from_secs(30),
        };
        let runtime = Runtime::new().unwrap();
        runtime.spawn(async move {
            unisson_server::serve(TcpListener::from_std(listener).unwrap(), config, std::future::pending()).await.unwrap()
        });
        self.server_runtime = Some(runtime);
    }

    /// Coupe le serveur d'amis comme une panne le ferait.
    pub fn stop_server(&mut self) {
        self.server_runtime.take().unwrap().shutdown_timeout(Duration::from_secs(2));
    }

    pub fn restart_server(&mut self) {
        let address = self.server.trim_start_matches("http://").to_owned();
        let end = Instant::now() + PATIENCE;
        let listener = loop {
            match self.runtime.block_on(TcpListener::bind(&address)) {
                Ok(listener) => break listener.into_std().unwrap(),
                Err(error) => assert!(Instant::now() < end, "{error}"),
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        self.serve(listener);
    }

    /// Où les applications de ce monde cherchent Discord.
    pub fn discord(&self) -> PathBuf {
        self.folder.join("discord")
    }

    /// Une installation neuve, avant toute connexion.
    pub fn stranger(&self, name: &str) -> Person {
        self.install(name, None)
    }

    /// La même, qui cherche ses mises à jour.
    pub fn install(&self, name: &str, updates: Option<Updates>) -> Person {
        let config = Config {
            port: 0,
            data: self.folder.join(name),
            spotify_accounts: self.spotify.url.clone(),
            spotify_api: self.spotify.url.clone(),
            lyrics_api: self.spotify.url.clone(),
            spotify_jams: Some(self.spotify.url.clone()),
            open_data: OpenData {
                musicbrainz: self.spotify.url.clone(),
                listenbrainz: self.spotify.url.clone(),
                wikidata: self.spotify.url.clone(),
                wikipedia: self.spotify.url.clone(),
            },
            discord: vec![self.discord()],
            updates,
            browser: |_| Ok(()),
        };
        let core = Core::start(config, Arc::new(|| {})).unwrap();
        let player = self.runtime.block_on(FakePlayer::attach(&core, &self.spotify, name));
        Person { name: name.to_owned(), core, player }
    }

    /// Quelqu'un de connecté à Spotify et au serveur d'amis.
    pub fn person(&self, name: &str) -> Person {
        let person = self.stranger(name);
        person.core.send(Command::Prefer(unisson_core::Preferences { codes: true, ..Default::default() }));
        person.core.send(Command::SetServer(self.server.clone()));
        self.log_in(&person);
        person.wait("en ligne", |state| state.social.me.is_some());
        person
    }

    /// Connecte quelqu'un à Spotify seulement.
    pub fn log_in(&self, person: &Person) {
        person.core.send(Command::SetClientId("0123456789abcdef0123456789abcdef".into()));
        person.core.send(Command::Login);
        self.approve(person);
        person.wait("connecté", |state| state.session.logged_in);
        person.wait("lecteur prêt", |state| state.player.status == unisson_core::PlayerStatus::Ready);
    }

    /// Fait ce que fait la page de Spotify quand l'utilisateur accepte.
    pub fn approve(&self, person: &Person) {
        let page = person.wait("page de connexion", |state| state.session.login_page.is_some()).session.login_page.clone().unwrap();
        let state = page.split('&').find_map(|part| part.strip_prefix("state=")).unwrap().to_owned();
        let callback = format!("{}?code={}&state={state}", person.core.state().session.redirect, person.name);
        assert!(self.runtime.block_on(spotify::get(&callback)).contains("200"));
    }

    /// Accepte la seconde connexion, celle des Jams de Spotify.
    pub fn approve_jams(&self, person: &Person) {
        let ready = |state: &State| state.spotify_jam.login_page.is_some();
        let page = person.wait("page de connexion des Jams", ready).spotify_jam.login_page.clone().unwrap();
        let state = page.split('&').find_map(|part| part.strip_prefix("state=")).unwrap().to_owned();
        let login = person.core.state().session.redirect.replace("/callback", "/login");
        assert!(self.runtime.block_on(spotify::get(&format!("{login}?code={}&state={state}", person.name))).contains("200"));
    }

    pub fn befriend(&self, one: &Person, other: &Person) {
        let code = other.core.state().social.friend_code.clone();
        one.social(unisson_core::protocol::ClientMessage::AddFriend { code });
        let asking = other.wait("demande reçue", |state| !state.social.incoming.is_empty()).social.incoming[0].id.clone();
        other.social(unisson_core::protocol::ClientMessage::AcceptFriend { user: asking });
        for person in [one, other] {
            person.wait("ami en ligne", |state| state.social.friends.iter().any(|friend| friend.online));
        }
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

pub struct Person {
    pub name: String,
    pub core: Core,
    pub player: FakePlayer,
}

impl Person {
    /// Identifiant donné par le serveur d'amis.
    pub fn id(&self) -> String {
        self.core.state().social.my_id().to_owned()
    }

    pub fn social(&self, message: unisson_core::protocol::ClientMessage) {
        self.core.send(Command::Social(message));
    }

    #[track_caller]
    pub fn wait(&self, what: &str, ready: impl Fn(&State) -> bool) -> Arc<State> {
        wait(&self.core, &format!("{} : {what}", self.name), ready)
    }

    /// Attend que ce qui sort vraiment du faux lecteur convienne.
    #[track_caller]
    pub fn hears(&self, what: &str, ready: impl Fn(&str, Duration, bool) -> bool) {
        let end = Instant::now() + PATIENCE;
        loop {
            let sound = self.player.sound();
            if sound.as_ref().is_some_and(|(uri, position, paused)| ready(uri, *position, *paused)) {
                return;
            }
            assert!(Instant::now() < end, "{} n'entend pas « {what} » : {sound:?}", self.name);
            std::thread::sleep(Duration::from_millis(15));
        }
    }
}

/// Un fichier WAV de silence, avec son artiste, son album et son titre.
pub fn wav(artist: &str, album: &str, title: &str, seconds: u32) -> Vec<u8> {
    let chunk = |name: &[u8], content: &[u8]| {
        let mut bytes = name.to_vec();
        bytes.extend(u32::try_from(content.len()).unwrap().to_le_bytes());
        bytes.extend(content);
        // Un morceau commence toujours à une place paire.
        bytes.resize(bytes.len().next_multiple_of(2), 0);
        bytes
    };
    let text = |name: &[u8], text: &str| chunk(name, format!("{text}\0").as_bytes());
    let rate = 8000_u32;
    let mut format = vec![1, 0, 1, 0];
    format.extend(rate.to_le_bytes());
    format.extend(rate.to_le_bytes());
    format.extend([1, 0, 8, 0]);
    let info = [b"INFO".to_vec(), text(b"IART", artist), text(b"IPRD", album), text(b"INAM", title)].concat();
    let sound = vec![128; usize::try_from(rate * seconds).unwrap()];
    chunk(b"RIFF", &[b"WAVE".to_vec(), chunk(b"fmt ", &format), chunk(b"LIST", &info), chunk(b"data", &sound)].concat())
}

#[track_caller]
pub fn wait(core: &Core, what: &str, ready: impl Fn(&State) -> bool) -> Arc<State> {
    let end = Instant::now() + PATIENCE;
    loop {
        let state = core.state();
        if ready(&state) {
            return state;
        }
        assert!(
            Instant::now() < end,
            "jamais arrivé : {what}\navis : {:?}\nlecteur : {:?}\nliaison : {:?}",
            state.notices,
            state.player.status,
            state.social.status
        );
        std::thread::sleep(Duration::from_millis(15));
    }
}
