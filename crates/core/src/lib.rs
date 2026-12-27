//! Cœur d'Unisson, sans interface.
//!
//! Un seul chef d'orchestre ([`conductor`]) possède l'état et le fait évoluer, une
//! entrée à la fois. L'interface lit des instantanés avec [`Core::state`] et envoie des
//! [`Command`] : elle ne bloque jamais, et rien ne change dans son dos en cours d'image.
//!
//! - [`spotify`] : connexion, appels à l'API et modèles réduits ;
//! - [`player`] : le lecteur officiel, piloté dans une page invisible ;
//! - [`social`] : liaison avec le serveur d'amis, de messages et de jams ;
//! - [`jam`] : ce que le lecteur doit faire pour rester avec les autres ;
//! - [`spotify_jam`] : les Jams de Spotify, par ses adresses internes, seulement si l'utilisateur l'accepte ;
//! - [`discover`] : suggestions, radios et présentations que l'API officielle ne donne pas ;
//! - [`concerts`] : les concerts, par les mêmes pages internes ;
//! - [`blend`], [`dj`], [`canvas`] : les mélanges à plusieurs, le DJ parlant et la vidéo d'un titre ;
//! - [`plan`] : la file de l'utilisateur ;
//! - [`files`] : la musique rangée sur cet ordinateur ;
//! - [`discord`] : le titre en cours sur le profil Discord ;
//! - [`listens`] : ce qui a été écouté ici ;
//! - [`update`] : les nouvelles versions de l'application ;
//! - [`local`] : le petit serveur local qui sert cette page et le retour de connexion.

mod blend;
mod cache;
mod canvas;
mod concerts;
mod conductor;
mod discord;
mod discover;
mod dj;
mod files;
mod jam;
mod listens;
mod local;
mod lyrics;
mod network;
mod plan;
mod player;
mod random;
mod secrets;
mod settings;
mod social;
mod spotify;
#[doc(hidden)]
pub mod spotify_jam;
mod state;
mod texts;
mod update;

use std::future::Future;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use anyhow::Context as _;
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::{mpsc, watch};

pub use crate::blend::{Blend, BlendInvite, BlendPerson, BlendRights, BlendStep, BlendStory, SpotifyFolder};
pub use crate::cache::PLAYER as PLAYER_DATA;
pub use crate::canvas::Canvas;
pub use crate::concerts::{Concert, ConcertFilter, ConcertGenre, ConcertGroup, ConcertPage, ConcertPlace, Concerts, Offer, Place};
pub use crate::conductor::{Command, RadioSeed, SleepIn};
use crate::conductor::{Conductor, Input, Parts};
pub use crate::discover::{ArtistMore, ArtistPick, Credit, Discover, Merch, OpenData, Section, TRENDS};
pub use crate::dj::Dj;
pub use crate::files::FILES;
use crate::files::{COVER, Files};
pub use crate::listens::Listen;
use crate::listens::Listens;
use crate::lyrics::Lyrics;
pub use crate::lyrics::{Line, Wanted};
pub use crate::network::clean_proxy;
pub use crate::plan::Planned;
pub use crate::player::{Player, Status as PlayerStatus};
use crate::secrets::Secrets;
use crate::settings::Settings;
pub use crate::settings::{
    Accent, BANDS, Folder, Hidden, Level, LibrarySort, LibraryView, LocalFiles, Preferences, Quality, Sound, StartPage,
};
use crate::social::Link;
pub use crate::social::Status as LinkStatus;
use crate::spotify::Auth;
pub use crate::spotify::model;
pub use crate::spotify::{Api, LIKED, RepeatMode};
use crate::spotify_jam::Door;
pub use crate::spotify_jam::{
    Ask as SpotifyJamAsk, Chat as SpotifyChat, ChatAsk, ChatBody, ChatMessage, ChatTarget, Chats as SpotifyChats,
    Friends as SpotifyFriends, Member, OpenChat, Request as ChatRequest, Room, SpotifyFriend, SpotifyJam, SpotifyProfile,
    Step as SpotifyJamStep, chat_preview,
};
pub use crate::state::{Conversation, Devices, Duplicates, Notice, Session, Sleep, Social, State, Thread, from_shared, shareable};
pub use crate::texts::{Failure, plain};
use crate::update::Updater;
pub use crate::update::{AFTER_UPDATE, Update, Updates};
pub use unisson_protocol as protocol;

/// Adresse de retour à déclarer dans le tableau de bord de Spotify.
pub const DEFAULT_PORT: u16 = 8974;
const HTTP_TIMEOUT: Duration = Duration::from_secs(20);
const KEEP: Duration = Duration::from_secs(30);

#[derive(Debug, Clone)]
pub struct Config {
    pub port: u16,
    pub data: PathBuf,
    pub spotify_accounts: String,
    pub spotify_api: String,
    pub lyrics_api: String,
    /// Remplace les adresses internes de Spotify pendant les tests.
    pub spotify_jams: Option<String>,
    pub open_data: OpenData,
    /// Où trouver l'application Discord de cet ordinateur, par ordre d'essai.
    pub discord: Vec<PathBuf>,
    /// `None` : l'application ne cherche pas de nouvelle version.
    pub updates: Option<Updates>,
    /// Ouvre une adresse dans le navigateur de l'utilisateur.
    pub browser: fn(&str) -> std::io::Result<()>,
}

impl Config {
    /// Les variables ne servent qu'au développement et aux tests.
    pub fn from_env() -> anyhow::Result<Self> {
        let var = |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
        let port = match std::env::var("UNISSON_PORT") {
            Ok(port) => port.parse().context("UNISSON_PORT n'est pas un numéro de port")?,
            Err(_) => DEFAULT_PORT,
        };
        Ok(Self {
            port,
            data: settings::data_dir()?,
            spotify_accounts: var("UNISSON_SPOTIFY_ACCOUNTS", "https://accounts.spotify.com"),
            spotify_api: var("UNISSON_SPOTIFY_API", "https://api.spotify.com"),
            lyrics_api: var("UNISSON_LYRICS_API", "https://lrclib.net"),
            spotify_jams: std::env::var("UNISSON_SPOTIFY_JAMS").ok(),
            open_data: OpenData {
                musicbrainz: var("UNISSON_MUSICBRAINZ", "https://musicbrainz.org"),
                listenbrainz: var("UNISSON_LISTENBRAINZ", "https://api.listenbrainz.org"),
                wikidata: var("UNISSON_WIKIDATA", "https://www.wikidata.org"),
                wikipedia: var("UNISSON_WIKIPEDIA", "https://fr.wikipedia.org"),
            },
            discord: discord::pipes(),
            updates: Updates::from_build(),
            browser: |url| open::that_detached(url),
        })
    }
}

/// Prévient l'interface qu'elle a quelque chose de neuf à dessiner.
pub type Wake = Arc<dyn Fn() + Send + Sync>;

type Slot<T> = Mutex<Option<Result<Arc<T>, Failure>>>;

/// Une donnée demandée en arrière-plan. `None` tant qu'elle charge.
pub struct Remote<T>(Arc<Slot<T>>);

impl<T> Clone for Remote<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Remote<T> {
    pub fn get(&self) -> Option<Result<Arc<T>, Failure>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// Une prise sur le cœur qui ne le maintient pas en marche.
#[derive(Clone)]
pub struct RemoteControl {
    inputs: mpsc::UnboundedSender<Input>,
    state: watch::Receiver<Arc<State>>,
}

impl RemoteControl {
    pub fn state(&self) -> Arc<State> {
        Arc::clone(&self.state.borrow())
    }

    /// Sans effet une fois le cœur arrêté.
    pub fn send(&self, command: Command) {
        let _ = self.inputs.send(Input::Command(command));
    }
}

/// Le cœur en marche. Il s'arrête quand cette valeur disparaît.
pub struct Core {
    runtime: Option<Runtime>,
    inputs: mpsc::UnboundedSender<Input>,
    state: watch::Receiver<Arc<State>>,
    api: Arc<Api>,
    discover: Arc<Discover>,
    listens: Arc<Listens>,
    files: Arc<Files>,
    profiles: mpsc::UnboundedSender<spotify_jam::ProfileAsk>,
    lyrics: Arc<Lyrics>,
    http: reqwest::Client,
    /// Origine de confiance pour les images, en plus de `https` : un faux Spotify pendant les tests.
    spotify_api: String,
    wake: Wake,
    updater: Updater,
    player_page: String,
    key: String,
    data: PathBuf,
}

impl Core {
    /// Démarre tout en arrière-plan. Échoue si le port local est occupé.
    pub fn start(config: Config, wake: Wake) -> anyhow::Result<Self> {
        // `ring` se compile partout sans outil supplémentaire, contrairement à `aws-lc`.
        // Sans effet si un fournisseur est déjà en place, ce qui convient tout autant.
        #[allow(deprecated)]
        let _ = rustls::crypto::ring::default_provider().install_default();

        let runtime = tokio::runtime::Builder::new_multi_thread().worker_threads(3).enable_all().build()?;
        let inside = runtime.enter();
        let listener = runtime.block_on(TcpListener::bind(("127.0.0.1", config.port))).context("port local indisponible")?;
        let origin = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
        std::fs::create_dir_all(&config.data).context("dossier de données inaccessible")?;

        cache::obey(&config.data);
        let settings = Arc::new(Settings::load(&config.data));
        let proxy = settings.get().preferences.proxy;
        let client = || {
            network::through(reqwest::Client::builder(), proxy.as_deref()).timeout(HTTP_TIMEOUT).redirect(reqwest::redirect::Policy::none())
        };
        let http = client().user_agent(concat!("Unisson/", env!("CARGO_PKG_VERSION"))).build()?;
        let (inputs, inbox) = mpsc::unbounded_channel();
        let secrets = Arc::new(Secrets::new(&config.data));
        let auth = Arc::new(Auth::new(
            http.clone(),
            Arc::clone(&secrets),
            &settings,
            config.spotify_accounts.clone(),
            format!("{origin}/callback"),
        ));
        let files = Arc::new(Files::load(&config.data));
        let api = Arc::new(Api::new(http.clone(), Arc::clone(&auth), config.spotify_api.clone(), Arc::clone(&files), &config.data));
        tokio::spawn(keep(Arc::clone(&api)));
        let link = Link::start(http.clone(), Arc::clone(&auth), Arc::clone(&secrets), Arc::clone(&settings), inputs.clone());
        let key = random::secret();
        let jam_auth = Arc::new(spotify_jam::auth(http.clone(), Arc::clone(&secrets), config.spotify_accounts, &origin));
        let door = Door::new(Arc::clone(&jam_auth), http.clone(), client().build()?, config.spotify_jams, proxy.as_deref());
        let (jams, profiles) = spotify_jam::start(Arc::clone(&jam_auth), http.clone(), door.clone(), inputs.clone());
        let discover = Arc::new(Discover::new(Arc::clone(&api), http.clone(), door, config.open_data));
        let listens = Arc::new(Listens::load(&config.data));

        let conductor = Conductor::new(Parts {
            auth: Arc::clone(&auth),
            api: Arc::clone(&api),
            discover: Arc::clone(&discover),
            listens: Arc::clone(&listens),
            files: Arc::clone(&files),
            link,
            jams,
            settings,
            inputs: inputs.clone(),
            wake: Arc::clone(&wake),
            browser: config.browser,
        });
        let state = conductor.watch();
        tokio::spawn(conductor.run(inbox));
        tokio::spawn(discord::run(config.discord, state.clone()));
        tokio::spawn(local::serve(listener, origin.clone(), key.clone(), auth, jam_auth, Arc::clone(&files), inputs.clone()));
        let updater = Updater::start(config.updates, proxy, Arc::clone(&wake));
        drop(inside);
        Ok(Self {
            runtime: Some(runtime),
            inputs,
            state,
            api,
            discover,
            listens,
            files,
            profiles,
            lyrics: Arc::new(Lyrics::new(http.clone(), config.lyrics_api)),
            spotify_api: config.spotify_api,
            http,
            updater,
            wake,
            player_page: format!("{origin}/player"),
            key,
            data: config.data,
        })
    }

    pub fn state(&self) -> Arc<State> {
        Arc::clone(&self.state.borrow())
    }

    pub fn send(&self, command: Command) {
        // Le chef d'orchestre vit aussi longtemps que `self`.
        let _ = self.inputs.send(Input::Command(command));
    }

    /// Pour lire l'état et commander depuis ailleurs que l'interface.
    pub fn remote_control(&self) -> RemoteControl {
        RemoteControl { inputs: self.inputs.clone(), state: self.state.clone() }
    }

    /// Place prise par ce que le lecteur garde en réserve, en octets.
    pub fn cache_size(&self) -> Remote<u64> {
        let data = self.data.clone();
        self.background(async move {
            tokio::task::spawn_blocking(move || cache::size(&data)).await.map_err(|_| Failure::new("taille inconnue"))
        })
    }

    /// La réserve se vide au prochain lancement. Faux si le disque refuse.
    pub fn empty_cache(&self) -> bool {
        cache::empty_next_time(&self.data)
    }

    /// Temps qu'il reste à la pause que Spotify impose, s'il y en a une.
    pub fn pause(&self) -> Option<Duration> {
        self.api.pause()
    }

    /// Où en est la mise à jour de l'application.
    pub fn update(&self) -> Update {
        self.updater.step()
    }

    /// Cherche une nouvelle version sans attendre la prochaine heure prévue.
    pub fn look_for_update(&self) {
        self.updater.look();
    }

    /// Lance la nouvelle version, qui attend que celle-ci s'arrête. Faux si elle ne démarre pas.
    pub fn relaunch(&self) -> bool {
        self.updater.relaunch()
    }

    /// Lance une lecture de données sans bloquer l'interface.
    pub fn fetch<T, F>(&self, load: impl FnOnce(Arc<Api>) -> F) -> Remote<T>
    where
        T: Send + Sync + 'static,
        F: Future<Output = Result<T, spotify::Error>> + Send + 'static,
    {
        let load = load(Arc::clone(&self.api));
        self.background(async move { load.await.map_err(Failure::from) })
    }

    /// La même chose auprès des sources de suggestions.
    pub fn discover<T, F>(&self, load: impl FnOnce(Arc<Discover>) -> F) -> Remote<T>
    where
        T: Send + Sync + 'static,
        F: Future<Output = Result<T, spotify::Error>> + Send + 'static,
    {
        let load = load(Arc::clone(&self.discover));
        self.background(async move { load.await.map_err(Failure::from) })
    }

    /// Ce qui a été écouté ici, du plus ancien au plus récent.
    pub fn listens(&self) -> Arc<Vec<Listen>> {
        self.listens.all()
    }

    /// La musique rangée sur cet ordinateur, par artiste puis album.
    pub fn local_files(&self) -> Arc<[model::Track]> {
        self.files.all()
    }

    /// Le profil d'un ami Spotify, lu avec la connexion des Jams.
    pub fn spotify_profile(&self, id: &str) -> Remote<SpotifyProfile> {
        let (reply, answer) = tokio::sync::oneshot::channel();
        let _ = self.profiles.send((id.to_owned(), reply));
        self.background(async move { answer.await.unwrap_or(Err(spotify::Error::LoggedOut)).map_err(Failure::from) })
    }

    pub fn lyrics(&self, wanted: Wanted) -> Remote<Vec<Line>> {
        let lyrics = Arc::clone(&self.lyrics);
        self.background(async move { lyrics.find(&wanted).await })
    }

    /// Télécharge une image et la confie à `decode`, hors du fil de l'interface.
    pub fn image<T: Send + Sync + 'static>(&self, url: &str, decode: impl FnOnce(&[u8]) -> Option<T> + Send + 'static) -> Remote<T> {
        const MAX_BYTES: u64 = 8 * 1024 * 1024;
        let broken = || Failure::new("image indisponible");
        let allowed = url.starts_with("https://") || url.starts_with(&self.spotify_api);
        if url.starts_with(COVER) {
            let (files, url) = (Arc::clone(&self.files), url.to_owned());
            return self.background(async move {
                let read = move || files.cover(&url).and_then(|bytes| decode(&bytes));
                tokio::task::spawn_blocking(read).await.ok().flatten().ok_or_else(broken)
            });
        }
        let request = self.http.get(url);
        self.background(async move {
            if !allowed {
                return Err(broken());
            }
            let response = request.send().await.and_then(reqwest::Response::error_for_status).map_err(|_| broken())?;
            if response.content_length().is_some_and(|length| length > MAX_BYTES) {
                return Err(broken());
            }
            let bytes = response.bytes().await.map_err(|_| broken())?;
            tokio::task::spawn_blocking(move || decode(&bytes)).await.ok().flatten().ok_or_else(broken)
        })
    }

    fn background<T: Send + Sync + 'static>(&self, work: impl Future<Output = Result<T, Failure>> + Send + 'static) -> Remote<T> {
        let slot = Arc::new(Mutex::new(None));
        let (filled, wake) = (Arc::clone(&slot), Arc::clone(&self.wake));
        if let Some(runtime) = &self.runtime {
            runtime.spawn(async move {
                let result = work.await.map(Arc::new);
                *filled.lock().unwrap_or_else(PoisonError::into_inner) = Some(result);
                wake();
            });
        }
        Remote(slot)
    }

    /// Page du lecteur officiel, à ouvrir dans une vue web invisible.
    pub fn player_page(&self) -> &str {
        &self.player_page
    }

    /// Script à poser dans le cadre du lecteur : le traitement du son, compilé depuis `crates/sound`.
    pub fn sound_script() -> String {
        let code = STANDARD.encode(include_bytes!(concat!(env!("OUT_DIR"), "/sound.wasm")));
        include_str!("../page/sound.js").replace("{{SOUND}}", &code)
    }

    /// Clé que cette page doit présenter, tirée à chaque lancement.
    pub fn player_key(&self) -> &str {
        &self.key
    }
}

/// Met de temps en temps les réponses de Spotify sur le disque : l'application peut être coupée net.
async fn keep(api: Arc<Api>) {
    loop {
        tokio::time::sleep(KEEP).await;
        let api = Arc::clone(&api);
        let _ = tokio::task::spawn_blocking(move || api.keep()).await;
    }
}

impl Drop for Core {
    fn drop(&mut self) {
        // Une requête en cours ne doit pas retenir la fermeture de la fenêtre.
        if let Some(runtime) = self.runtime.take() {
            runtime.shutdown_timeout(Duration::from_millis(300));
            self.api.keep();
        }
    }
}

/// Demande à la fenêtre déjà ouverte de revenir devant. Faux si le port est tenu par un autre programme.
pub fn focus_running(port: u16) -> bool {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else { return false };
    let request = async {
        let client = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(2)).build()?;
        client.post(format!("http://127.0.0.1:{port}{}", local::FOCUS_PATH)).header(local::FOCUS_HEADER, "1").send().await
    };
    runtime.block_on(request).is_ok_and(|response| response.status() == reqwest::StatusCode::NO_CONTENT)
}
