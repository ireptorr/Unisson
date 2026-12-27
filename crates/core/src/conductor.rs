//! Le chef d'orchestre : seul propriétaire de l'état. Tout lui arrive par
//! une file d'[`Input`], traitée dans l'ordre, puis il publie un instantané.

mod own;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use unisson_protocol::{ClientMessage, JamAction, JamState, MessageBody, ServerMessage};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;

use self::own::{Own, has_files};
use crate::Wake;
use crate::canvas::{Canvas, is_picture};
use crate::discover::Discover;
use crate::dj::{self, Dj};
use crate::files::Files;
use crate::jam::{CHECK, Follower, Order, Outside};
use crate::listens::{Listen, Listens};
use crate::plan::{Plan, Planned};
use crate::player::{MediaKey, PageEvent, PageOrder, Status as PlayerStatus, Tuning, loudness};
use crate::settings::{self, Last, Preferences, Settings};
use crate::social::{Link, Status, now_ms};
use crate::spotify::model::{Card, Device, Kind, Named, Playback, PlaylistEdit, Track, is_local};
use crate::spotify::{Api, Auth, Control, Error, LIKED, Play, RepeatMode};
use crate::spotify_jam::{Ask, SpotifyJam, Step};
use crate::state::{Conversation, Devices, Duplicates, Notice, Sleep, Social, State, shareable};
use crate::texts::{self, Failure, HOST_ONLY, OFFLINE};

const NOTICE_LIFE: Duration = Duration::from_millis(4500);
const NOTICES: usize = 3;
/// Le volume est enregistré une fois le geste fini, pas à chaque pixel.
const VOLUME_DELAY: Duration = Duration::from_millis(500);
/// Le lecteur change plusieurs fois d'état en lançant un titre : seul le dernier est annoncé aux amis.
const ACTIVITY_DELAY: Duration = Duration::from_millis(700);
/// Temps laissé au lecteur pour se déclarer avant d'abandonner une lecture demandée.
const READY_TIMEOUT: Duration = Duration::from_secs(20);
/// Spotify met parfois un instant à reconnaître un lecteur qui vient de se déclarer.
const DEVICE_RETRY: Duration = Duration::from_millis(1200);
/// « Précédent » revient au début du titre passé ce délai.
const RESTART_AFTER: Duration = Duration::from_secs(4);
/// Nombre de titres versés dans la file d'un jam quand on y lance une liste.
const JAM_BATCH: usize = 20;
const LIST_BATCH: usize = 100;
/// Au-delà, le quota de Spotify ne suivrait pas : chaque titre coûte une requête.
const QUEUE_BATCH: usize = 50;
/// Titres d'une playlist ajoutés d'un coup à la file d'Unisson.
const CARD_BATCH: usize = 500;
/// Contextes lancés dont on se souvient.
const RECENT: usize = 80;
/// Rythme de relève d'un autre appareil, en lecture puis en pause.
const REMOTE_EVERY: Duration = Duration::from_secs(20);
const REMOTE_IDLE: Duration = Duration::from_secs(25);
/// Une pause qui dure se relève de moins en moins souvent, jusqu'à ce rythme.
const REMOTE_ASLEEP: Duration = Duration::from_secs(5 * 60);
/// Temps que met Spotify à refléter une commande.
const REMOTE_SETTLE: Duration = Duration::from_millis(900);
/// Avance prise par le minuteur sur la fin du titre.
const BEFORE_END: Duration = Duration::from_millis(350);
/// Avance avec laquelle le titre suivant est confié à Spotify, qui ne le rend plus.
const HAND_OVER: Duration = Duration::from_secs(10);
/// Avance avec laquelle la suite automatique est cherchée.
const LOOK_AHEAD: Duration = Duration::from_secs(25);
const AUTOPLAY: usize = 20;
/// Temps que met le lecteur à apprendre ce qui vient d'entrer dans sa file.
const QUEUE_SETTLE: Duration = Duration::from_millis(350);
/// En dessous, un titre a été passé, pas écouté. Comme chez Spotify.
const LISTENED: Duration = Duration::from_secs(30);
const COVER_DELAY: Duration = Duration::from_secs(2);
const PLAYLIST_NAME_CHARS: usize = 100;
const NO_WEBVIEW: &str = "Le lecteur a besoin de Microsoft Edge WebView2. Installe-le depuis le site de Microsoft, puis relance Unisson.";
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

pub type Browser = fn(&str) -> std::io::Result<()>;

/// Tout ce que l'interface peut demander.
#[derive(Debug, Clone)]
pub enum Command {
    SetClientId(String),
    SetServer(String),
    OpenDashboard,
    Login,
    Logout,
    RetryPlayer,
    /// La vue web du lecteur n'a pas pu s'ouvrir.
    PlayerUnavailable,

    /// Efface le choix de ne plus avoir de compte d'amis.
    EnableFriends,
    Prefer(Preferences),

    /// Lit `tracks[start]` puis la suite. `context` est la playlist ou l'album d'où ils viennent.
    Play {
        tracks: Arc<[Track]>,
        start: usize,
        context: Option<String>,
    },
    /// Bouton « Lire » d'une page entière.
    PlayAll {
        tracks: Arc<[Track]>,
        context: Option<String>,
    },
    /// Comme [`Command::PlayAll`], dans le désordre.
    PlayShuffled {
        tracks: Arc<[Track]>,
        context: Option<String>,
    },
    /// Reprend un épisode ou un chapitre là où l'écoute s'était arrêtée.
    PlayFrom {
        track: Track,
        context: String,
        position: Duration,
    },
    Enqueue(Track),
    EnqueueAll(Arc<[Track]>),
    /// Juste après le titre en cours.
    PlayNext(Arc<[Track]>),
    /// Une playlist ou un album entier, après la file ou devant elle.
    EnqueueCard {
        card: Card,
        first: bool,
    },
    /// Joue un titre de la file maintenant.
    JumpTo(u64),
    Unqueue(u64),
    /// Place un titre de la file avant un autre, ou à la fin.
    MoveInQueue {
        id: u64,
        before: Option<u64>,
    },
    ClearQueue,
    /// Lance des titres qui ressemblent à celui-ci.
    Radio(RadioSeed),
    /// Lance le DJ de Spotify, ou lui fait choisir autre chose s'il joue déjà.
    Dj,
    /// Cherche la vidéo de ce titre, que l'interface va montrer.
    Canvas(String),
    ForgetListens,
    /// Relit les dossiers de musique de cet ordinateur.
    ScanFiles,
    Toggle,
    Next,
    Previous,
    Seek(Duration),
    /// De 0 à 1.
    Volume(f32),
    Shuffle,
    Repeat,
    Sleep(Option<SleepIn>),
    RefreshDevices,
    /// Continue l'écoute ailleurs, ou ici avec `None`.
    UseDevice(Option<Device>),

    Save {
        uri: String,
        name: String,
        saved: bool,
    },
    /// Pour plusieurs titres d'un coup.
    SaveTracks {
        uris: Vec<String>,
        saved: bool,
    },
    AddToPlaylist {
        playlist: String,
        playlist_name: String,
        tracks: Arc<[Track]>,
        /// Même ceux qui y sont déjà. Sinon l'utilisateur est prévenu d'abord.
        twice: bool,
    },
    CreatePlaylist {
        name: String,
        tracks: Arc<[Track]>,
    },
    EditPlaylist {
        playlist: String,
        edit: PlaylistEdit,
    },
    /// Image JPEG de 190 Ko au plus.
    SetPlaylistCover {
        playlist: String,
        jpeg: Arc<[u8]>,
    },
    /// Retire toutes les occurrences de ces titres.
    RemoveFromPlaylist {
        playlist: String,
        uris: Vec<String>,
    },
    /// Déplace les éléments aux positions `from`, croissantes, avant celui de la position `before`.
    MoveInPlaylist {
        playlist: String,
        from: Vec<usize>,
        before: usize,
    },

    Social(ClientMessage),
    ShareTrack {
        friend: String,
        track: Track,
    },
    InviteToJam(String),
    CreateJam,
    Jam(JamAction),
    /// Conversation affichée et regardée, ou aucune.
    Reading(Option<String>),
    LoadOlder(String),
    /// Montre une phrase brève, comme les autres avis.
    Notify(String),
    /// Une page vient de changer les playlists du compte : la bibliothèque est à relire.
    ReloadLibrary,
    /// Accepte ou retire les Jams de Spotify, dont l'accès n'est pas officiel.
    AllowSpotifyJams(bool),
    SpotifyJam(Ask),
    /// Fait jouer ici ce que Spotify joue sur un autre appareil du compte.
    ListenHere,
    /// Lance un jam Unisson dont ce titre est le premier.
    CreateJamWith(Track),
    /// La même chose avec un Jam de Spotify.
    CreateSpotifyJamWith(Track),
    /// Lit un titre dont on ne connaît que l'adresse.
    PlayUri(String),
}

/// Point de départ d'une radio.
#[derive(Debug, Clone)]
pub struct RadioSeed {
    /// Titre, album, artiste ou playlist.
    pub uri: String,
    pub name: String,
    pub artist: Option<Named>,
    /// Joué en premier.
    pub first: Option<Track>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SleepIn {
    Minutes(u16),
    EndOfTrack,
}

pub enum Input {
    Command(Command),
    LoggedIn,
    Focus,
    PageOpened(mpsc::Sender<PageOrder>),
    Page(PageEvent),
    Link(Status),
    Social(Box<ServerMessage>),
    Clock(i64),
    Notice(String),
    Queued(String),
    PlayFailed {
        uri: Option<String>,
        error: Error,
    },
    Saved {
        uri: String,
        saved: bool,
    },
    Shuffled(bool),
    Repeated(RepeatMode),
    SpotifyJam(SpotifyJam),
    SpotifyJamLoggedIn,
    /// La bibliothèque a changé, avec de quoi le dire.
    Library(Option<String>),
    /// Une playlist neuve, encore vide.
    Created(Card),
    /// Une playlist n'a pas suivi ce que l'interface montre déjà.
    Contents(Option<String>),
    Devices(Option<Vec<Device>>),
    Playback(Option<Playback>),
    PlaybackMissed,
    /// Spotify n'a pas voulu d'un titre de la file.
    Unplanned {
        id: u64,
        error: Error,
    },
    /// Spotify a refusé d'ajouter ces éléments à la bibliothèque, ou de les en retirer.
    NotSaved {
        uris: Vec<String>,
        saved: bool,
    },
    /// Spotify n'a pas pris le titre choisi dans la file : tout y revient.
    NotJumped {
        items: Vec<Planned>,
        error: Error,
    },
    /// Passe au titre suivant.
    Skip,
    /// Les dossiers de l'ordinateur sont lus. Vrai si la liste a changé.
    Files(bool),
    /// Lit ce titre, à défaut d'avoir pu l'ajouter derrière celui en cours.
    PlayOne(Track),
    /// De quoi composer une lecture aléatoire intelligente.
    Smart {
        context: String,
        tracks: Vec<Track>,
        ideas: Vec<Track>,
    },
    Radio {
        seed: RadioSeed,
        tracks: Vec<Track>,
    },
    /// Des titres choisis par le DJ : pour maintenant, ou pour après ce titre.
    Dj {
        set: Option<dj::Set>,
        after: Option<(String, bool)>,
    },
    /// Le DJ a la parole, si ce titre joue encore.
    Say {
        uri: String,
        voices: Vec<String>,
    },
    /// Fichier de la vidéo de ce titre.
    Canvas {
        uri: String,
        file: Option<Vec<u8>>,
    },
    /// Titres d'une playlist ou d'un album, pour la file.
    ForQueue {
        tracks: Vec<Track>,
        first: bool,
    },
    Duplicates(Duplicates),
    /// Suite automatique trouvée pour ce titre.
    Following {
        uri: String,
        tracks: Vec<Track>,
        now: bool,
    },
}

/// L'écoute en cours, comptée au fil des pauses.
struct Listening {
    track: Track,
    at: u64,
    heard: Duration,
    since: Option<Instant>,
}

/// Ce avec quoi le chef d'orchestre travaille.
pub struct Parts {
    pub auth: Arc<Auth>,
    pub api: Arc<Api>,
    pub discover: Arc<Discover>,
    pub listens: Arc<Listens>,
    pub files: Arc<Files>,
    pub link: Arc<Link>,
    pub jams: mpsc::UnboundedSender<(Ask, Option<String>)>,
    pub settings: Arc<Settings>,
    pub inputs: mpsc::UnboundedSender<Input>,
    pub wake: Wake,
    pub browser: Browser,
}

pub struct Conductor {
    state: State,
    published: watch::Sender<Arc<State>>,
    auth: Arc<Auth>,
    api: Arc<Api>,
    discover: Arc<Discover>,
    listens: Arc<Listens>,
    files: Arc<Files>,
    link: Arc<Link>,
    jams: mpsc::UnboundedSender<(Ask, Option<String>)>,
    settings: Arc<Settings>,
    inputs: mpsc::UnboundedSender<Input>,
    wake: Wake,
    browser: Browser,
    plan: Plan,
    /// Le lecteur ne connaît rien après le titre en cours.
    ending: bool,
    /// Titre pour lequel la suite automatique a déjà été demandée.
    followed: Option<String>,
    /// Ce que le DJ a choisi, le plus récent en dernier. Vide quand ce n'est pas lui qui choisit.
    sets: Vec<dj::Set>,
    listening: Option<Listening>,
    /// Liste qu'Unisson déroule lui-même.
    own: Option<Own>,
    /// Spotify attend, en pause derrière un fichier, et sa liste doit continuer après.
    aside: bool,
    /// Le fichier vient de se taire, le titre de Spotify n'est pas encore là.
    leaving: bool,
    /// Fichier demandé avant que la page du lecteur ne s'ouvre.
    file_waiting: Option<PageOrder>,
    /// Fichiers illisibles à la suite.
    broken: usize,
    /// Des suggestions sont demandées pour la lecture aléatoire intelligente.
    mixing: bool,
    /// Les dossiers ont changé pendant leur lecture.
    scan_again: bool,
    /// Où reprendre au premier appui sur Lecture.
    resume: Option<Last>,
    /// « Suivant » demandé avant que rien ne joue : passe au titre d'après dès que le son sort.
    skip_first: bool,
    /// Derniers réglages du son donnés à la page.
    tuning: Option<Tuning>,
    page: Option<mpsc::Sender<PageOrder>>,
    device: Option<String>,
    player_missing: bool,
    /// Lecture qui attend que le lecteur se déclare.
    waiting_play: Option<(Play, Instant)>,
    follower: Follower,
    next_check: Instant,
    reading: Option<String>,
    activity_due: Option<Instant>,
    volume_due: Option<Instant>,
    /// Prochaine relève de ce que joue un autre appareil.
    remote_due: Option<Instant>,
    /// Prochaine attente si l'autre appareil ne joue toujours pas.
    remote_idle: Duration,
    /// Volume distant à envoyer une fois le geste fini.
    remote_volume: Option<(f32, Instant)>,
    /// Dernière activité annoncée : adresse et lecture en cours.
    announced: Option<(String, bool)>,
    next_notice: u64,
}

fn preview(body: &MessageBody) -> String {
    match body {
        MessageBody::Text { text } => text.clone(),
        MessageBody::Track { track } => format!("t'envoie « {} »", track.name),
        MessageBody::JamInvite { .. } => "t'invite dans un jam".to_owned(),
    }
}

fn added(tracks: &[Track]) -> String {
    match tracks {
        [track] if !track.name.is_empty() => format!("« {} » ajouté", track.name),
        [_] => "Titre ajouté".to_owned(),
        _ => format!("{} titres ajoutés", tracks.len()),
    }
}

/// Suite de déplacements d'un seul élément qui amène les positions `from`, croissantes, avant
/// `before`. Chaque pas tient compte de ce que les précédents ont décalé.
fn steps(from: &[usize], before: usize) -> Vec<(usize, usize)> {
    let split = from.partition_point(|position| *position < before);
    let down = from[..split].iter().rev().enumerate().map(|(done, position)| (*position, before - done));
    let up = from[split..].iter().enumerate().map(|(done, position)| (*position, before + done));
    down.chain(up).filter(|(from, before)| from != before && from + 1 != *before).collect()
}

/// Adresses déjà dans une playlist. Une très longue n'est vérifiée qu'au début : le reste coûterait trop de requêtes.
async fn known_in(api: &Api, playlist: &str) -> HashSet<String> {
    const PAGES: usize = 6;
    let mut known = HashSet::new();
    let mut next = Some(0);
    for _ in 0..PAGES {
        let Some(offset) = next else { break };
        let Ok(page) = api.playlist_tracks(playlist, offset).await else { break };
        known.extend(page.items.into_iter().map(|track| track.uri));
        next = page.next;
    }
    known
}

/// Les titres likés ou ceux d'une playlist, même quand Spotify la compose lui-même.
async fn whole_list(api: &Api, discover: &Discover, context: &str) -> Result<Vec<Track>, Error> {
    if context != LIKED {
        let id = context.rsplit(':').next().unwrap_or_default();
        return match whole_playlist(api, id).await {
            Err(error @ (Error::Forbidden | Error::NotFound)) => discover.contents(context).await.map_err(|_| error),
            read => read,
        };
    }
    let mut tracks = Vec::new();
    let mut next = Some(0);
    while let Some(offset) = next.filter(|_| tracks.len() < CARD_BATCH) {
        let page = api.liked(offset).await?;
        tracks.extend(page.items);
        next = page.next;
    }
    Ok(tracks)
}

/// Les titres d'une playlist, page après page.
async fn whole_playlist(api: &Api, id: &str) -> Result<Vec<Track>, Error> {
    let mut tracks = Vec::new();
    let mut next = Some(0);
    while let Some(offset) = next.filter(|_| tracks.len() < CARD_BATCH) {
        let page = api.playlist_tracks(id, offset).await?;
        tracks.extend(page.items);
        next = page.next;
    }
    Ok(tracks)
}

impl Conductor {
    pub fn new(parts: Parts) -> Self {
        let Parts { auth, api, discover, listens, files, link, jams, settings, inputs, wake, browser } = parts;
        let mut conductor = Self {
            state: State::default(),
            published: watch::Sender::new(Arc::default()),
            auth,
            api,
            discover,
            listens,
            files,
            link,
            jams,
            settings,
            inputs,
            wake,
            browser,
            plan: Plan::default(),
            ending: false,
            followed: None,
            sets: Vec::new(),
            listening: None,
            own: None,
            aside: false,
            leaving: false,
            file_waiting: None,
            broken: 0,
            mixing: false,
            scan_again: false,
            resume: None,
            skip_first: false,
            tuning: None,
            page: None,
            device: None,
            player_missing: false,
            waiting_play: None,
            follower: Follower::default(),
            next_check: Instant::now(),
            reading: None,
            activity_due: None,
            volume_due: None,
            remote_due: None,
            remote_idle: REMOTE_IDLE,
            remote_volume: None,
            announced: None,
            next_notice: 1,
        };
        let values = conductor.settings.get();
        if let Some(volume) = values.volume {
            conductor.state.player.volume = volume.clamp(0.0, 1.0);
        }
        if conductor.settings.get().spotify_jams {
            conductor.ask_spotify(Ask::Open);
        }
        conductor.state.recent = Arc::new(values.recent);
        conductor.read_session();
        if let Some(last) = values.last.filter(|_| conductor.state.session.logged_in) {
            let player = &mut conductor.state.player;
            player.duration = Duration::from_millis(last.track.duration_ms);
            player.jump(Duration::from_millis(last.position_ms));
            player.context.clone_from(&last.context);
            player.track = Some(last.track.clone());
            conductor.resume = Some(last);
        }
        conductor.publish();
        conductor
    }

    pub fn watch(&self) -> watch::Receiver<Arc<State>> {
        self.published.subscribe()
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Input>) {
        self.link.restart();
        if self.state.session.preferences.local.on {
            self.scan_files();
        }
        let auth = Arc::clone(&self.auth);
        loop {
            let deadline = self.deadline();
            tokio::select! {
                () = auth.revoked() => {
                    self.session_changed();
                    self.notify("Ta session Spotify a expiré. Reconnecte-toi.");
                }
                input = inbox.recv() => {
                    let Some(input) = input else { return };
                    self.handle(input).await;
                    // Plusieurs entrées arrivées ensemble ne donnent qu'une image.
                    while let Ok(input) = inbox.try_recv() {
                        self.handle(input).await;
                    }
                }
                () = async { tokio::time::sleep_until(deadline.unwrap_or_else(Instant::now)).await }, if deadline.is_some() => {
                    if !self.tick() {
                        continue;
                    }
                }
            }
            self.tune();
            self.publish();
        }
    }

    fn publish(&mut self) {
        self.state.session.outdated = self.auth.outdated();
        self.state.plan = self.plan.items();
        self.published.send_replace(Arc::new(self.state.clone()));
        (self.wake)();
    }

    fn deadline(&self) -> Option<Instant> {
        let notice = self.state.notices.first().map(|notice| Instant::from_std(notice.at) + NOTICE_LIFE);
        let jam = self.state.social.jam.is_some().then_some(self.next_check);
        let play = self.waiting_play.as_ref().map(|(_, until)| *until);
        let volume = self.remote_volume.map(|(_, due)| due);
        let now = Instant::now();
        let due = [self.sleep_due(now), self.hand_over_due(now), self.following_due(now)];
        [notice, jam, play, self.activity_due, self.volume_due, self.remote_due, volume].into_iter().chain(due).flatten().min()
    }

    /// Instant où le minuteur doit couper le son.
    fn sleep_due(&self, now: Instant) -> Option<Instant> {
        match self.state.sleep? {
            Sleep::At(at) => Some(Instant::from_std(at)),
            // Un peu avant la fin : la pause doit devancer le titre suivant.
            Sleep::EndOfTrack => {
                let left = self.state.player.left(now.into_std())?;
                Some(now + left.saturating_sub(BEFORE_END))
            }
        }
    }

    fn fall_asleep(&mut self) {
        self.state.sleep = None;
        if self.state.social.jam.is_some() {
            if !self.state.social.detached {
                self.detach();
            }
        } else if !self.state.player.paused {
            self.toggle();
            self.notify("Bonne nuit. La musique est en pause.");
        }
    }

    /// Fait ce dont l'heure est venue. Vrai si l'état visible a changé.
    fn tick(&mut self) -> bool {
        let now = Instant::now();
        let mut changed = false;
        if self.volume_due.is_some_and(|due| due <= now) {
            self.volume_due = None;
            let volume = self.state.player.volume;
            changed |= !self.change_settings(|values| values.volume = Some(volume));
        }
        if self.activity_due.is_some_and(|due| due <= now) {
            self.activity_due = None;
            self.announce_activity();
        }
        if self.waiting_play.as_ref().is_some_and(|(_, until)| *until <= now) {
            self.waiting_play = None;
            self.state.player.starting = false;
            self.notify("Le lecteur de Spotify ne répond pas.");
            changed = true;
        }
        if self.sleep_due(now).is_some_and(|due| due <= now) {
            self.fall_asleep();
            changed = true;
        }
        if self.hand_over_due(now).is_some_and(|due| due <= now) {
            if self.file_next() {
                self.play_file_next()
            } else {
                self.hand_over(false)
            }
            changed = true;
        }
        if self.following_due(now).is_some_and(|due| due <= now) {
            self.find_following(false);
        }
        if self.remote_due.is_some_and(|due| due <= now) {
            self.remote_due = None;
            self.read_playback();
        }
        if let Some((volume, _)) = self.remote_volume.filter(|(_, due)| *due <= now) {
            self.remote_volume = None;
            self.control(Control::Volume(volume));
        }
        if self.next_check <= now && self.state.social.jam.is_some() {
            self.next_check = now + CHECK;
            changed |= self.follow_jam();
        }
        let before = self.state.notices.len();
        self.state.notices.retain(|notice| notice.at.elapsed() < NOTICE_LIFE);
        changed || self.state.notices.len() != before
    }

    fn notify(&mut self, text: impl Into<String>) {
        self.notify_from(text, None);
    }

    fn notify_from(&mut self, text: impl Into<String>, friend: Option<String>) {
        let notice = Notice { id: self.next_notice, text: text.into(), friend, at: std::time::Instant::now() };
        self.next_notice += 1;
        self.state.notices.push(notice);
        let extra = self.state.notices.len().saturating_sub(NOTICES);
        self.state.notices.drain(..extra);
    }

    fn order(&self, order: PageOrder) {
        if let Some(page) = &self.page
            && page.try_send(order).is_err()
        {
            tracing::warn!("ordre perdu : la page du lecteur est fermée");
        }
    }

    /// Lance un appel en arrière-plan ; ce qu'il rend revient dans la file.
    fn spawn(&self, work: impl Future<Output = Result<Option<Input>, Error>> + Send + 'static) {
        let inputs = self.inputs.clone();
        tokio::spawn(async move {
            let input = match work.await {
                Ok(input) => input,
                Err(error) => Some(Input::Notice(Failure::from(error).to_string())),
            };
            if let Some(input) = input {
                // Le chef d'orchestre ne s'arrête qu'avec toute l'application.
                let _ = inputs.send(input);
            }
        });
    }

    fn read_session(&mut self) {
        let values = self.settings.get();
        let session = &mut self.state.session;
        session.logged_in = self.auth.logged_in();
        session.client_id = values.client_id;
        session.server = values.server;
        session.redirect = self.auth.redirect().to_owned();
        session.login_page = None;
        session.ready_made = settings::ready_made();
        session.friends_off = values.friends_off;
        session.preferences = values.preferences;
        self.open_sources();
    }

    /// Règle ce que les suggestions ont le droit d'interroger.
    fn open_sources(&mut self) {
        let outside = self.state.session.preferences.discover;
        let changed = match self.state.spotify_jam.step {
            // Un va-et-vient : ce qui était permis le reste.
            Step::Busy => self.discover.allow_outside(outside),
            step => self.discover.allow(step == Step::Ready, outside),
        };
        if changed {
            self.state.sources += 1;
        }
    }

    fn change_settings(&mut self, change: impl FnOnce(&mut settings::Values)) -> bool {
        let saved = self.settings.update(change);
        if let Err(error) = &saved {
            tracing::error!(%error, "réglages non enregistrés");
            self.notify("Les réglages n'ont pas pu être enregistrés.");
        }
        saved.is_ok()
    }

    /// Compte connecté, déconnecté ou remplacé : rien de l'ancien ne doit rester.
    fn session_changed(&mut self) {
        self.finish_listening();
        self.api.forget_everything();
        self.discover.forget_everything();
        self.plan = Plan::default();
        self.resume = None;
        self.forget_own();
        self.leaving = false;
        self.file_waiting = None;
        self.change_settings(|values| values.last = None);
        self.state.station = None;
        self.state.dj = None;
        self.sets.clear();
        self.state.canvas = None;
        self.device = None;
        self.waiting_play = None;
        self.announced = None;
        self.remote_due = None;
        self.state.devices = Devices::default();
        self.state.sleep = None;
        self.state.created = None;
        self.state.library += 1;
        let volume = self.state.player.volume;
        let sound_failed = self.state.player.sound_failed;
        self.state.player = crate::Player { volume, sound_failed, ..Default::default() };
        if self.player_missing {
            self.state.player.status = PlayerStatus::Failed(NO_WEBVIEW);
        }
        self.read_session();
        self.order(PageOrder::Reset);
        self.link.restart();
    }

    async fn handle(&mut self, input: Input) {
        match input {
            Input::Command(command) => self.command(command).await,
            Input::LoggedIn => {
                self.session_changed();
            }
            Input::Focus => self.state.focus_requests += 1,
            Input::PageOpened(page) => {
                self.page = Some(page);
                self.start_player();
                if let Some(order) = self.file_waiting.take() {
                    self.order(order);
                }
            }
            Input::Page(event) => self.page_event(event).await,
            Input::Link(status) => self.link_changed(status),
            Input::Social(message) => self.social(*message),
            Input::Clock(offset) => self.state.social.clock_offset = offset,
            Input::Notice(text) => self.notify(text),
            Input::Queued(text) => {
                self.state.queue += 1;
                self.notify(text);
            }
            Input::PlayFailed { uri, error } => {
                self.state.player.starting = false;
                self.skip_first = false;
                if let Some(uri) = uri {
                    self.follower.refuse(uri, std::time::Instant::now());
                }
                self.notify(Failure::from(error).to_string());
            }
            Input::Saved { uri, saved } => {
                if self.state.player.is_current(&uri) {
                    self.state.player.saved = Some(saved);
                }
            }
            Input::NotSaved { uris, saved } => {
                if uris.iter().any(|uri| self.state.player.is_current(uri)) {
                    self.state.player.saved = Some(!saved);
                }
                self.state.refusals += 1;
                self.state.library += 1;
            }
            Input::Shuffled(on) => self.state.player.shuffle = on,
            Input::Repeated(mode) => self.state.player.repeat = mode,
            Input::SpotifyJam(jam) => {
                if let Some(page) = jam.login_page.as_ref().filter(|page| self.state.spotify_jam.login_page.as_ref() != Some(*page)) {
                    self.open_in_browser(page);
                }
                self.state.spotify_jam = jam;
                self.open_sources();
            }
            Input::SpotifyJamLoggedIn => self.ask_spotify(Ask::Open),
            Input::Library(text) => {
                self.state.library += 1;
                text.into_iter().for_each(|text| self.notify(text));
            }
            Input::Created(playlist) => {
                self.state.library += 1;
                self.state.created = Some(playlist);
            }
            Input::Contents(text) => {
                self.state.contents += 1;
                text.into_iter().for_each(|text| self.notify(text));
            }
            Input::Devices(list) => {
                self.state.devices.loading = false;
                if let Some(list) = list {
                    self.state.devices.list = list;
                }
            }
            Input::Playback(playback) => self.playback_read(playback),
            Input::PlaybackMissed => self.remote_due = Some(Instant::now() + self.idle_reading()),
            Input::Unplanned { id, error } => {
                self.plan.refused(id);
                self.notify(Failure::from(error).to_string());
            }
            Input::NotJumped { items, error } => {
                self.plan.restore(items);
                self.notify(Failure::from(error).to_string());
            }
            Input::Skip => {
                self.plan.skipped();
                self.order(PageOrder::Next);
            }
            Input::Files(changed) => self.files_read(changed),
            Input::PlayOne(track) => self.play_one(track),
            Input::Smart { context, tracks, ideas } => self.smart_found(context, tracks, ideas),
            Input::Radio { seed, tracks } => self.start_radio(seed, tracks),
            Input::Dj { set, after } => self.dj_found(set, after),
            Input::Say { uri, voices } => {
                if self.state.player.is_current(&uri) && self.state.dj.is_some() {
                    self.order(PageOrder::Say { voices });
                }
            }
            Input::Canvas { uri, file } => self.canvas_found(uri, file),
            Input::ForQueue { tracks, first } => {
                if first {
                    self.play_next(tracks.into())
                } else {
                    self.enqueue_all(tracks.into())
                }
            }
            Input::Duplicates(duplicates) => self.state.duplicates = Some(Arc::new(duplicates)),
            Input::Following { uri, tracks, now } => self.following_found(&uri, tracks, now),
        }
    }

    // --- File et suite automatique ---------------------------------------------

    /// Vrai quand la file d'Unisson commande : ni jam, ni autre appareil.
    fn here(&self) -> bool {
        self.state.devices.remote.is_none() && self.state.social.jam.is_none() && self.state.spotify_jam.room.is_none()
    }

    /// Rien n'a encore joué ici : Spotify n'a ni titre en cours, ni file où ajouter.
    fn idle(&self) -> bool {
        self.here() && (self.resume.is_some() || self.state.player.track.is_none())
    }

    fn hand_over_due(&self, now: Instant) -> Option<Instant> {
        let head = self.plan.head().filter(|_| self.here() && !self.file() && self.state.player.repeat != RepeatMode::Track)?;
        if head.track.is_local() {
            // Un fichier prend la suite au dernier moment : Spotify ne le connaît pas.
            return Some(now + self.state.player.left(now.into_std())?.saturating_sub(BEFORE_END + self.lead()));
        }
        // Sans lecteur, personne à qui le confier : l'échéance attend son retour.
        self.device.as_ref()?;
        Some(now + self.state.player.left(now.into_std())?.saturating_sub(HAND_OVER + self.lead()))
    }

    /// Confie le premier titre de la file à Spotify, et y passe tout de suite si `skip`.
    fn hand_over(&mut self, skip: bool) {
        let Some(device) = self.device.clone() else { return };
        let Some(item) = self.plan.send() else { return };
        let api = Arc::clone(&self.api);
        self.spawn(async move {
            if let Err(error) = api.enqueue(&device, &item.track.uri).await {
                return Ok(Some(Input::Unplanned { id: item.id, error }));
            }
            if skip {
                tokio::time::sleep(QUEUE_SETTLE).await;
            }
            Ok(skip.then_some(Input::Skip))
        });
    }

    fn jump_to(&mut self, id: u64) {
        if self.jump_across(id) {
            return;
        }
        let idle = self.idle();
        if !idle && self.device.is_none() {
            return self.notify("Le lecteur n'est pas encore prêt.");
        }
        let Some(items) = self.plan.jump(id) else { return };
        let Some(uri) = items.last().map(|item| item.track.uri.clone()) else { return };
        let Some(device) = self.device.clone().filter(|_| !idle) else {
            return self.play(Play { uris: vec![uri], ..Play::default() });
        };
        let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
        self.spawn(async move {
            if let Err(error) = api.enqueue(&device, &uri).await {
                return Ok(Some(Input::NotJumped { items, error }));
            }
            tokio::time::sleep(QUEUE_SETTLE).await;
            // Ceux que Spotify avait déjà passent devant.
            for _ in items.iter().filter(|item| item.sent) {
                let _ = inputs.send(Input::Skip);
            }
            Ok(Some(Input::Skip))
        });
    }

    /// Titre dont il faut chercher la suite.
    fn to_follow(&self) -> Option<&Track> {
        let track = self.state.player.track.as_ref()?;
        let wanted = self.ending
            && self.here()
            && self.plan.is_empty()
            && (self.state.session.preferences.autoplay || !self.sets.is_empty())
            && self.state.player.repeat == RepeatMode::Off
            && !track.is_episode()
            && !track.is_local();
        wanted.then_some(track)
    }

    fn following_due(&self, now: Instant) -> Option<Instant> {
        self.to_follow().filter(|track| self.followed.as_ref() != Some(&track.uri))?;
        Some(now + self.state.player.left(now.into_std())?.saturating_sub(LOOK_AHEAD + self.lead()))
    }

    fn find_following(&mut self, now: bool) {
        let Some(track) = self.to_follow().cloned() else { return };
        self.followed = Some(track.uri.clone());
        if !self.sets.is_empty() {
            return self.ask_dj(Some((track.uri, now)));
        }
        let discover = Arc::clone(&self.discover);
        self.spawn(async move {
            // Sans suite, la musique s'arrête : ce n'est pas une erreur à annoncer.
            let tracks = discover.radio(&track.uri, track.artists.first()).await.unwrap_or_default();
            Ok(Some(Input::Following { uri: track.uri, tracks, now }))
        });
    }

    fn following_found(&mut self, uri: &str, tracks: Vec<Track>, now: bool) {
        if !self.to_follow().is_some_and(|track| track.uri == uri) {
            return;
        }
        let heard: HashSet<String> = self.listens.all().iter().rev().take(LIST_BATCH).map(|listen| listen.uri.clone()).collect();
        let tracks: Vec<Track> = tracks.into_iter().filter(|track| self.allows(track) && track.uri != uri).collect();
        let fresh: Vec<Track> = tracks.iter().filter(|track| !heard.contains(&track.uri)).cloned().collect();
        let chosen = if fresh.is_empty() { tracks } else { fresh };
        self.plan.automatic(chosen.into_iter().take(AUTOPLAY));
        if now {
            self.hand_over(true);
        }
    }

    fn start_radio(&mut self, seed: RadioSeed, tracks: Vec<Track>) {
        let first = seed.first.as_ref().map(|track| track.uri.clone());
        let list: Vec<Track> =
            seed.first.into_iter().chain(tracks.into_iter().filter(|track| Some(&track.uri) != first.as_ref())).collect();
        if list.len() < 2 {
            return self.notify("Pas assez de titres proches pour une radio.");
        }
        self.play_all(&list, None);
        if self.state.social.jam.is_none() {
            self.state.station = Some(seed.name);
        }
    }

    // --- DJ ----------------------------------------------------------------------

    fn start_dj(&mut self) {
        if !self.here() {
            return self.notify("Le DJ ne joue que sur cet ordinateur, et hors d'un Jam.");
        }
        if self.state.dj.as_ref().is_some_and(|dj| dj.looking) {
            return;
        }
        self.state.dj.get_or_insert_default().looking = true;
        self.ask_dj(None);
    }

    fn ask_dj(&self, after: Option<(String, bool)>) {
        let discover = Arc::clone(&self.discover);
        let path = self.sets.last().and_then(|set| set.next.clone());
        self.spawn(async move {
            let set = match path {
                Some(path) => discover.dj_next(&path).await,
                None => discover.dj().await,
            };
            Ok(Some(Input::Dj { set: set.inspect_err(|error| tracing::warn!(%error, "DJ muet")).ok(), after }))
        });
    }

    fn dj_found(&mut self, set: Option<dj::Set>, after: Option<(String, bool)>) {
        // Autre chose a été lancé entre-temps.
        if self.state.dj.is_none() || after.as_ref().is_some_and(|(uri, _)| self.to_follow().is_none_or(|track| track.uri != *uri)) {
            return;
        }
        let tracks: Vec<Track> = set.iter().flat_map(|set| &set.tracks).filter(|track| self.allows(track)).cloned().collect();
        let Some(mut set) = set.filter(|_| !tracks.is_empty()) else {
            if self.sets.is_empty() {
                self.state.dj = None;
            } else if let Some(dj) = &mut self.state.dj {
                dj.looking = false;
            }
            return self.notify("Le DJ de Spotify ne répond pas. Il n'est pas proposé à tous les comptes.");
        };
        set.tracks.clone_from(&tracks);
        if let Some((_, now)) = after {
            self.sets.push(set);
            self.plan.automatic(tracks);
            if now {
                self.hand_over(true);
            }
            return;
        }
        set.intro.clone_from(&set.jump);
        // Oublie aussi ce qu'il avait choisi avant.
        self.play_all(&tracks, None);
        self.state.dj = Some(Dj { theme: set.theme.clone(), words: dj::written(&set.intro), looking: false });
        self.state.station = Some("DJ".to_owned());
        self.sets.push(set);
    }

    /// Un titre commence : s'il ouvre un nouveau thème, le DJ le présente.
    fn introduce(&mut self) {
        let player = &self.state.player;
        let Some(at) = self.sets.iter().position(|set| set.tracks.iter().any(|track| player.is_current(&track.uri))) else { return };
        let set = &mut self.sets[at];
        let opening = player.is_current(&set.tracks[0].uri);
        let words = dj::written(&set.intro);
        // Dit une seule fois, même si l'on revient au début.
        let speech = if opening { std::mem::take(&mut set.intro) } else { Vec::new() };
        let dj = self.state.dj.get_or_insert_default();
        dj.theme.clone_from(&set.theme);
        if !words.is_empty() {
            dj.words = words;
        }
        self.sets.drain(..at);
        if speech.is_empty() || !self.state.session.preferences.dj_voice {
            return;
        }
        let Some(uri) = self.state.player.track.as_ref().map(|track| track.uri.clone()) else { return };
        let discover = Arc::clone(&self.discover);
        self.spawn(async move {
            // Sans voix, la musique continue.
            let voices = discover.dj_voices(&speech).await.inspect_err(|error| tracing::warn!(%error, "voix du DJ non reçue"));
            Ok(voices.ok().map(|voices| Input::Say { uri, voices }))
        });
    }

    // --- Vidéo du titre ------------------------------------------------------------

    fn find_canvas(&mut self, uri: String) {
        if self.state.canvas.as_ref().is_some_and(|canvas| canvas.uri == uri) {
            return;
        }
        self.state.canvas = Some(Arc::new(Canvas { uri: uri.clone(), ..Canvas::default() }));
        let discover = Arc::clone(&self.discover);
        self.spawn(async move {
            let file = discover.canvas(&uri).await.inspect_err(|error| tracing::warn!(%error, "vidéo du titre non lue"));
            Ok(Some(Input::Canvas { uri, file: file.ok().flatten() }))
        });
    }

    fn canvas_found(&mut self, uri: String, file: Option<Vec<u8>>) {
        let Some(file) = file.filter(|_| self.state.canvas.as_ref().is_some_and(|canvas| canvas.uri == uri)) else { return };
        if is_picture(&file) {
            self.state.canvas = Some(Arc::new(Canvas { uri, frames: vec![file], step: Duration::ZERO }));
        } else {
            self.order(PageOrder::Canvas { uri, video: STANDARD.encode(file) });
        }
    }

    fn canvas_cut(&mut self, uri: String, step: u64, frames: Vec<String>) {
        if self.state.canvas.as_ref().is_some_and(|canvas| canvas.uri == uri) {
            let frames: Vec<Vec<u8>> = frames.into_iter().filter_map(|frame| STANDARD.decode(frame).ok()).collect();
            tracing::info!(count = frames.len(), "vidéo du titre prête");
            self.state.canvas = Some(Arc::new(Canvas { uri, frames, step: Duration::from_millis(step) }));
        }
    }

    /// Faux pour un titre retiré du catalogue, explicite quand l'utilisateur n'en veut pas, ou qu'il ne veut plus entendre.
    fn allows(&self, track: &Track) -> bool {
        track.playable && !(track.explicit && self.state.session.preferences.hide_explicit) && !self.hides(track)
    }

    fn hides(&self, track: &Track) -> bool {
        let preferences = &self.state.session.preferences;
        !preferences.hidden.is_empty()
            && (preferences.hides(&track.uri)
                || track
                    .artists
                    .iter()
                    .filter_map(|artist| artist.id.as_ref())
                    .any(|id| preferences.hides(&format!("spotify:artist:{id}"))))
    }

    // --- Écoutes -----------------------------------------------------------------

    fn count_listening(&mut self) {
        let now = Instant::now();
        if let Some(listening) = &mut self.listening
            && let Some(since) = listening.since.take()
        {
            listening.heard += now - since;
        }
        let player = &self.state.player;
        let same = self.listening.as_ref().is_some_and(|listening| {
            // Au-delà de sa durée, le titre a recommencé.
            player.is_current(&listening.track.uri) && listening.heard < player.duration.max(LISTENED)
        });
        if !same {
            self.finish_listening();
            let track = self.state.player.track.clone();
            self.listening = track.map(|track| Listening { track, at: now_ms(), heard: Duration::ZERO, since: None });
        }
        if let Some(listening) = self.listening.as_mut().filter(|_| !self.state.player.paused) {
            listening.since = Some(now);
        }
    }

    fn finish_listening(&mut self) {
        let Some(listening) = self.listening.take() else { return };
        let heard = listening.heard + listening.since.map_or(Duration::ZERO, |since| since.elapsed());
        let short = Duration::from_millis(listening.track.duration_ms / 2);
        if heard >= LISTENED.min(short.max(Duration::from_secs(1)))
            && self.state.session.preferences.keep_listens
            && !self.state.session.preferences.private
        {
            let heard = u64::try_from(heard.as_millis()).unwrap_or(0);
            self.listens.add(Listen::new(&listening.track, listening.at, heard));
            self.state.listened += 1;
        }
    }

    /// Retient où en est la musique, pour le prochain lancement.
    fn keep_place(&mut self) {
        let player = &self.state.player;
        if !self.here() || self.resume.is_some() {
            return;
        }
        let Some(track) = player.track.clone() else { return };
        let position = player.position_at(std::time::Instant::now());
        let last = Last { track, context: player.context.clone(), position_ms: u64::try_from(position.as_millis()).unwrap_or(0) };
        self.change_settings(|values| values.last = Some(last));
    }

    fn play_resumed(&mut self) -> bool {
        let Some(last) = self.resume.take() else { return false };
        if last.track.is_local() {
            self.resume_file(last.track, last.context, last.position_ms);
            return true;
        }
        let start = last.context.is_some().then(|| last.track.uri.clone());
        self.play(Play { context: last.context, uris: vec![last.track.uri], start, position_ms: last.position_ms, ..Play::default() });
        true
    }

    /// « Suivant » alors que rien ne joue encore.
    fn next_from_idle(&mut self) {
        if let Some(track) = self.plan.take() {
            self.play_one(track);
        } else if self.play_resumed() || self.state.player.starting {
            self.skip_first = true;
        }
    }

    // --- Lecteur -----------------------------------------------------------

    fn start_player(&mut self) {
        if self.page.is_some() && self.state.session.logged_in {
            self.state.player.status = PlayerStatus::Loading;
            self.tuning = None;
            self.tune();
            self.order(PageOrder::Start { volume: loudness(self.state.player.volume) });
        }
    }

    /// Donne à la page les réglages du son, s'ils ont changé.
    fn tune(&mut self) {
        let together = self.state.social.jam.is_some() || self.state.spotify_jam.room.is_some();
        let tuning = Tuning::new(&self.state.session.preferences.sound, together, self.state.player.sound_failed);
        let speed = if self.state.devices.remote.is_none() && !together { tuning.speed() } else { 1.0 };
        #[allow(clippy::float_cmp)]
        if self.state.player.podcast_speed != speed {
            self.change_player(|player| {
                player.jump(player.position_at(std::time::Instant::now()));
                player.podcast_speed = speed;
            });
        }
        if self.page.is_some() && self.tuning != Some(tuning) {
            self.tuning = Some(tuning);
            self.order(PageOrder::Sound { tuning });
        }
    }

    fn lead(&self) -> Duration {
        self.tuning.map_or(Duration::ZERO, |tuning| tuning.lead())
    }

    /// Le son ne peut plus sortir de cette page : on repart d'une neuve, sans traitement, là où en était le titre.
    fn sound_failed(&mut self, reason: &str) {
        tracing::warn!(reason, "traitement du son impossible");
        self.state.player.sound_failed = true;
        self.notify("Égaliseur et fondu indisponibles ici, la musique continue sans.");
        let playing = !self.state.player.paused && self.here();
        self.resume = None;
        self.keep_place();
        self.device = None;
        self.order(PageOrder::Reset);
        self.page = None;
        if self.state.player.track.is_some() && self.here() {
            self.resume = self.settings.get().last;
        }
        if playing {
            self.play_resumed();
        }
    }

    async fn page_event(&mut self, event: PageEvent) {
        match event {
            PageEvent::Token => {
                let (auth, page) = (Arc::clone(&self.auth), self.page.clone());
                self.spawn(async move {
                    let token = auth.token().await?;
                    if let Some(page) = page {
                        // Page fermée entre-temps : la suivante redemandera un jeton.
                        let _ = page.send(PageOrder::Token { token }).await;
                    }
                    Ok(None)
                });
            }
            PageEvent::Ready { device } => {
                self.device = Some(device);
                self.state.player.status = PlayerStatus::Ready;
                if let Some((play, _)) = self.waiting_play.take() {
                    self.play(play);
                } else if self.state.player.track.is_none() || self.resume.is_some() {
                    // La musique joue peut-être déjà sur le téléphone.
                    self.read_playback();
                }
            }
            PageEvent::Lost => {
                self.device = None;
                self.state.player.status = PlayerStatus::Lost;
            }
            PageEvent::Unplayable => {
                self.state.player.starting = false;
                self.notify("Ce titre ne peut pas être lu.");
            }
            PageEvent::File { uri, paused, position, duration, ended } => self.file_moved(&uri, paused, position, duration, ended),
            PageEvent::FileFailed { uri } => self.file_failed(&uri),
            PageEvent::FileDropped => self.file_dropped(),
            PageEvent::Press { key } => {
                let _ = self.inputs.send(Input::Command(match key {
                    MediaKey::Next => Command::Next,
                    MediaKey::Previous => Command::Previous,
                }));
            }
            PageEvent::SoundFailed { reason } => self.sound_failed(&reason),
            PageEvent::Failed { reason } => {
                self.device = None;
                self.state.player.status = PlayerStatus::Failed(reason.text());
            }
            PageEvent::Frames { uri, step, frames } => self.canvas_cut(uri, step, frames),
            PageEvent::State { state } => self.player_changed(state),
        }
    }

    fn player_changed(&mut self, state: Option<crate::player::SdkState>) {
        if self.file() && !self.leaving {
            // Spotify se tait derrière le fichier : ce qu'il en dit ne concerne pas ce qui s'entend.
            return;
        }
        let Some(state) = state else {
            // La lecture est partie sur un autre appareil : voyons lequel.
            if self.state.devices.remote.is_none() {
                self.change_player(|player| player.apply(None));
                if self.state.social.jam.is_none() && self.state.session.logged_in {
                    self.remote_due = Some(Instant::now() + REMOTE_SETTLE);
                }
            }
            return;
        };
        if self.state.devices.remote.is_some() && state.paused {
            // Notre lecteur se tait pendant que l'autre appareil prend le relais.
            return;
        }
        self.leave_remote();
        self.resume = None;
        self.leaving = false;
        self.ending = state.last();
        self.change_player(|player| player.apply(Some(state)));
        self.show_own();
        if self.skip_first && !self.state.player.paused {
            self.skip_first = false;
            let _ = self.inputs.send(Input::Command(Command::Next));
        }
    }

    fn change_player(&mut self, change: impl FnOnce(&mut crate::Player)) {
        let was_paused = self.state.player.paused;
        let launched = self.state.player.starting;
        let before = self.state.player.track.as_ref().map(|track| track.uri.clone());
        change(&mut self.state.player);
        let player = &self.state.player;
        let uri = player.track.as_ref().map(|track| track.uri.clone());
        let pause_changed = player.paused != was_paused;
        if uri != before
            && let Some(uri) = uri.clone().filter(|uri| !is_local(uri))
        {
            let api = Arc::clone(&self.api);
            self.spawn(async move {
                // Un cœur vide vaut mieux qu'une erreur affichée à chaque titre.
                let saved = api.saved(std::slice::from_ref(&uri)).await.ok().and_then(|saved| saved.first().copied());
                Ok(saved.map(|saved| Input::Saved { uri, saved }))
            });
        }
        if uri != before {
            let player = &self.state.player;
            self.plan.played(launched, |uri| player.is_current(uri));
            self.follow_own();
            self.skip_hidden();
            self.introduce();
        }
        self.count_listening();
        if uri != before || pause_changed {
            self.activity_due = Some(Instant::now() + ACTIVITY_DELAY);
            self.keep_place();
        }
        if pause_changed {
            self.heed_outside_change();
        }
        if let Some(playback) = self.state.social.jam.as_ref().and_then(|jam| jam.playback.as_ref()) {
            self.follower.arrived(playback, &self.state.player, std::time::Instant::now());
        }
    }

    /// Touches média, casque : une pause venue d'ailleurs vaut comme un clic sur le bouton.
    fn heed_outside_change(&mut self) {
        let social = &self.state.social;
        let Some(playback) = social.jam.as_ref().and_then(|jam| jam.playback.as_ref()).filter(|_| !social.detached) else { return };
        let outside = self.follower.outside_change(playback, &self.state.player, social.server_now(), std::time::Instant::now());
        match outside {
            Some(Outside::Paused) if social.may_control() => self.say(ClientMessage::Jam { action: JamAction::Pause }),
            Some(Outside::Resumed) if social.may_control() => self.say(ClientMessage::Jam { action: JamAction::Resume }),
            Some(Outside::Paused) => self.detach(),
            Some(Outside::Resumed) | None => {}
        }
    }

    // --- Autres appareils ----------------------------------------------------

    fn read_playback(&self) {
        let api = Arc::clone(&self.api);
        let following = self.state.devices.remote.is_some();
        self.spawn(async move {
            // Une relève manquée se retente plus tard, sans déranger.
            Ok(match api.playback().await {
                Ok(playback) => Some(Input::Playback(playback)),
                Err(_) => following.then_some(Input::PlaybackMissed),
            })
        });
    }

    fn playback_read(&mut self, playback: Option<Playback>) {
        let following = self.state.devices.remote.is_some();
        let Some(playback) = playback.filter(|_| self.state.social.jam.is_none()) else {
            if following {
                self.leave_remote();
                self.change_player(|player| player.paused = true);
            }
            return;
        };
        let ours = self.device.as_ref() == Some(&playback.device.id);
        if ours || !(following || playback.playing) {
            if ours {
                self.leave_remote();
            }
            return;
        }
        let wait = self.next_reading(&playback);
        self.remote_due = Some(Instant::now() + wait);
        self.state.devices.remote = Some(playback.device.clone());
        self.resume = None;
        self.change_player(|player| player.follow(playback));
    }

    /// Le quota est partagé avec tout le reste : une relève lente, plus une à la fin du titre.
    fn next_reading(&mut self, playback: &Playback) -> Duration {
        if !playback.playing {
            return self.idle_reading();
        }
        self.remote_idle = REMOTE_IDLE;
        let left = playback.track.as_ref().map(|track| track.duration_ms.saturating_sub(playback.position_ms));
        left.map_or(REMOTE_EVERY, |left| (Duration::from_millis(left) + REMOTE_SETTLE).min(REMOTE_EVERY))
    }

    /// Attente avant de relever un appareil muet, plus longue à chaque fois.
    fn idle_reading(&mut self) -> Duration {
        let wait = self.remote_idle;
        self.remote_idle = (wait * 2).min(REMOTE_ASLEEP);
        wait
    }

    fn leave_remote(&mut self) {
        self.remote_idle = REMOTE_IDLE;
        self.state.devices.remote = None;
        self.remote_due = None;
        self.remote_volume = None;
    }

    /// Passe une commande à l'autre appareil. Faux quand c'est à cet ordinateur d'obéir.
    fn control(&mut self, control: Control) -> bool {
        let Some(device) = self.state.devices.remote.as_ref().map(|device| device.id.clone()) else { return false };
        self.remote_idle = REMOTE_IDLE;
        let api = Arc::clone(&self.api);
        self.spawn(async move { api.control(&device, control).await.map(|()| None) });
        self.remote_due = Some(Instant::now() + REMOTE_SETTLE);
        true
    }

    fn use_device(&mut self, device: Option<Device>) {
        if self.state.social.jam.is_some() {
            return self.notify("Pendant un jam, la musique reste sur cet ordinateur.");
        }
        if self.file() {
            return self.notify("Un fichier de ton ordinateur ne se joue qu'ici.");
        }
        let playing = !self.state.player.paused;
        let Some(id) = device.as_ref().map(|device| device.id.clone()).or_else(|| self.device.clone()) else {
            return self.notify("Le lecteur n'est pas encore prêt.");
        };
        let api = Arc::clone(&self.api);
        self.spawn(async move { api.transfer(&id, playing).await.map(|()| None) });
        match device {
            Some(device) => {
                self.order(PageOrder::Pause);
                self.notify(format!("Lecture sur {}.", device.name));
                self.state.devices.remote = Some(device);
                self.remote_due = Some(Instant::now() + 2 * REMOTE_SETTLE);
            }
            None => self.leave_remote(),
        }
    }

    fn refresh_devices(&mut self) {
        self.state.devices.loading = true;
        let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
        self.spawn(async move {
            let found = api.devices().await;
            let _ = inputs.send(Input::Devices(found.as_ref().ok().cloned()));
            found.map(|_| None)
        });
    }

    /// Appareil auquel s'adresse la prochaine lecture. Un jam se joue toujours ici.
    fn target(&self) -> Option<String> {
        let remote = self.state.devices.remote.as_ref().filter(|_| self.state.social.jam.is_none());
        remote.map(|device| device.id.clone()).or_else(|| self.device.clone())
    }

    fn remember(&mut self, context: &str) {
        let mut recent = vec![context.to_owned()];
        recent.extend(self.state.recent.iter().filter(|known| *known != context).take(RECENT - 1).cloned());
        self.state.recent = Arc::new(recent.clone());
        self.change_settings(|values| values.recent = recent);
    }

    fn play(&mut self, play: Play) {
        self.start_afresh(play.context.as_deref());
        self.launch(play);
    }

    /// Autre chose commence : la liste, la radio et le DJ d'avant sont oubliés.
    fn start_afresh(&mut self, context: Option<&str>) {
        if let Some(context) = context {
            self.remember(context);
        }
        self.resume = None;
        self.forget_own();
        self.skip_first = false;
        self.state.station = None;
        self.state.dj = None;
        self.sets.clear();
        self.followed = None;
        self.plan.drop_automatic();
    }

    /// Demande cette lecture à Spotify, sans rien oublier d'autre.
    fn launch(&mut self, play: Play) {
        self.stop_file();
        self.resume = None;
        if self.state.devices.remote.is_some() {
            self.remote_due = Some(Instant::now() + REMOTE_SETTLE);
        } else if self.player_missing {
            return self.notify(NO_WEBVIEW);
        }
        self.state.player.starting = true;
        let Some(device) = self.target() else {
            // Un lecteur en échec est relancé par la demande suivante plutôt que laissé mort.
            if matches!(self.state.player.status, PlayerStatus::Failed(_)) {
                self.start_player();
            }
            self.waiting_play = Some((play, Instant::now() + READY_TIMEOUT));
            return;
        };
        let api = Arc::clone(&self.api);
        let uri = play.uris.first().cloned();
        let shuffle = play.shuffled && !self.state.player.shuffle;
        self.spawn(async move {
            let mut result = api.play(&device, &play).await;
            if matches!(result, Err(Error::NotFound)) {
                tokio::time::sleep(DEVICE_RETRY).await;
                result = api.play(&device, &play).await;
            }
            if play.context.is_some()
                && !play.uris.is_empty()
                && matches!(result, Err(Error::NotFound | Error::Forbidden | Error::Unexpected(400..500)))
            {
                // Spotify ne déroule pas cette liste lui-même : on lui donne ses titres.
                result = api.play(&device, &Play { context: None, start: None, ..play }).await;
            }
            if let Err(error) = result {
                return Ok(Some(Input::PlayFailed { uri, error }));
            }
            if !shuffle {
                return Ok(None);
            }
            tokio::time::sleep(DEVICE_RETRY).await;
            api.shuffle(&device, true).await.map(|()| Some(Input::Shuffled(true)))
        });
    }

    fn pause_locally(&mut self) {
        self.order(PageOrder::Pause);
    }

    fn follow_jam(&mut self) -> bool {
        let social = &self.state.social;
        let Some(jam) = social.jam.as_ref().filter(|_| !social.detached) else { return false };
        let now = std::time::Instant::now();
        let order = self.follower.step(jam.playback.as_ref(), &self.state.player, social.server_now(), now);
        match order {
            None => return false,
            Some(Order::Play { uri, position }) => {
                self.play(Play { uris: vec![uri], position_ms: u64::try_from(position.as_millis()).unwrap_or(0), ..Play::default() })
            }
            Some(Order::Pause) => self.pause_locally(),
            Some(Order::Resume) => self.order(PageOrder::Resume),
            Some(Order::Seek(position)) => self.seek_locally(position),
        }
        true
    }

    fn seek_locally(&mut self, position: Duration) {
        self.state.player.jump(position);
        self.order(PageOrder::Seek { position: u64::try_from(position.as_millis()).unwrap_or(0) });
    }

    fn detach(&mut self) {
        self.state.social.detached = true;
        self.pause_locally();
        self.notify("En pause pour toi seulement. Le jam continue.");
    }

    fn reattach(&mut self) {
        self.state.social.detached = false;
        self.follower.interrupt();
        self.follow_jam();
    }

    fn toggle(&mut self) {
        if self.here() && self.state.player.paused {
            if self.play_resumed() {
                return;
            }
            if self.state.player.track.is_none()
                && let Some(track) = self.plan.take()
            {
                return self.play_one(track);
            }
        }
        let social = &self.state.social;
        let Some(jam) = &social.jam else {
            let paused = self.state.player.paused;
            if self.control(if paused { Control::Resume } else { Control::Pause }) {
                let now = self.state.player.position_at(std::time::Instant::now());
                self.state.player.jump(now);
                self.state.player.paused = !paused;
                return;
            }
            return self.order(if paused { PageOrder::Resume } else { PageOrder::Pause });
        };
        let playing = jam.playback.as_ref().is_some_and(|playback| !playback.paused);
        if social.detached {
            self.reattach();
        } else if social.may_control() {
            self.say(ClientMessage::Jam { action: if playing { JamAction::Pause } else { JamAction::Resume } });
        } else if playing {
            self.detach();
        }
    }

    /// Dans un jam, passe l'action au serveur si on a la main. Vrai si le jam s'en occupe.
    fn through_jam(&mut self, action: JamAction) -> bool {
        if self.state.social.jam.is_none() {
            return false;
        }
        if self.state.social.may_control() {
            self.say(ClientMessage::Jam { action });
        } else {
            self.notify(HOST_ONLY);
        }
        true
    }

    fn enqueue(&mut self, track: Track) {
        if track.is_local() && !self.here() {
            return self.notify("Un fichier de ton ordinateur ne se joue qu'ici, et hors d'un jam.");
        }
        if self.state.spotify_jam.room.is_some() {
            return self.ask_spotify(Ask::Enqueue(vec![track.uri]));
        }
        if self.state.social.jam.is_some() {
            match shareable(&track) {
                Some(shared) => {
                    self.say(ClientMessage::Jam { action: JamAction::Enqueue { track: shared } });
                    self.notify(format!("« {} » ajouté au jam.", track.name));
                }
                None => self.notify("Ce titre ne se partage pas."),
            }
            return;
        }
        if self.here() {
            self.notify(format!("« {} » ajouté à la file.", track.name));
            self.plan.last([track]);
            return;
        }
        self.with_device(move |api, device| async move {
            api.enqueue(&device, &track.uri).await?;
            Ok(Some(Input::Queued(format!("« {} » ajouté à la file.", track.name))))
        });
    }

    fn enqueue_all(&mut self, tracks: Arc<[Track]>) {
        if self.state.spotify_jam.room.is_some() {
            let uris = tracks.iter().take(JAM_BATCH).map(|track| track.uri.clone()).collect();
            return self.ask_spotify(Ask::Enqueue(uris));
        }
        if let [track] = &*tracks {
            return self.enqueue(track.clone());
        }
        if !self.here() && has_files(&tracks) {
            return self.notify("Un fichier de ton ordinateur ne se joue qu'ici, et hors d'un jam.");
        }
        if self.here() {
            let allowed: Vec<Track> = tracks.iter().filter(|track| self.allows(track)).cloned().collect();
            self.notify(format!("{} titres ajoutés à la file.", allowed.len()));
            return self.plan.last(allowed);
        }
        let count = tracks.len().min(QUEUE_BATCH);
        if self.state.social.jam.is_some() {
            for shared in tracks.iter().filter_map(shareable).take(JAM_BATCH) {
                self.say(ClientMessage::Jam { action: JamAction::Enqueue { track: shared } });
            }
            return self.notify(format!("{} titres envoyés au jam.", count.min(JAM_BATCH)));
        }
        self.with_device(move |api, device| async move {
            // L'une après l'autre : c'est l'ordre de la file.
            for track in tracks.iter().take(QUEUE_BATCH) {
                api.enqueue(&device, &track.uri).await?;
            }
            Ok(Some(Input::Queued(format!("{count} titres ajoutés à la file."))))
        });
    }

    fn play_next(&mut self, tracks: Arc<[Track]>) {
        if !self.here() {
            return self.enqueue_all(tracks);
        }
        self.notify(match &*tracks {
            [track] => format!("« {} » jouera ensuite.", track.name),
            _ => format!("{} titres joueront ensuite.", tracks.len()),
        });
        self.plan.first(tracks.iter().cloned());
    }

    fn play_shuffled(&mut self, tracks: &[Track], context: Option<String>) {
        if self.state.social.jam.is_none() && has_files(tracks) {
            return self.play_own(self.allowed(tracks), None, context, true);
        }
        let context = self.without_explicit(context, tracks);
        let playable: Vec<&Track> = tracks.iter().filter(|track| self.allows(track)).collect();
        let pick = || crate::random::below(playable.len());
        if self.state.social.jam.is_some() || context.is_none() {
            let mut mixed: Vec<Track> = playable.into_iter().cloned().collect();
            crate::random::shuffle(&mut mixed);
            return self.play_all(&mixed, None);
        }
        // Spotify mélange la suite, mais commence toujours par le titre demandé.
        let start = (!playable.is_empty()).then(|| playable[pick()].uri.clone());
        let mut uris: Vec<String> = playable.iter().map(|track| track.uri.clone()).collect();
        crate::random::shuffle(&mut uris);
        uris.truncate(LIST_BATCH);
        self.play(Play { context, uris, start, shuffled: true, ..Play::default() });
    }

    /// Spotify lit une liste entière sans rien sauter : pour en ôter des titres, il faut les lui donner un par un.
    fn without_explicit(&self, context: Option<String>, tracks: &[Track]) -> Option<String> {
        // Un titre caché, lui, est passé quand il arrive : la liste garde ainsi sa suite au-delà des titres chargés.
        let hidden = self.state.session.preferences.hide_explicit;
        context.filter(|_| tracks.iter().all(|track| !(track.playable && track.explicit && hidden)))
    }

    fn allowed(&self, tracks: &[Track]) -> Vec<Track> {
        tracks.iter().filter(|track| self.allows(track)).cloned().collect()
    }

    fn play_all(&mut self, tracks: &[Track], context: Option<String>) {
        if self.state.social.jam.is_none() {
            if has_files(tracks) {
                return self.play_own(self.allowed(tracks), Some(0), context, false);
            }
            let context = self.without_explicit(context, tracks);
            let uris = tracks.iter().filter(|track| self.allows(track)).take(LIST_BATCH).map(|track| track.uri.clone()).collect();
            return self.play(Play { context, uris, ..Play::default() });
        }
        let mut shared = tracks.iter().filter_map(shareable).take(JAM_BATCH);
        let Some(first) = shared.next() else {
            return self.notify("Spotify ne donne pas la liste de ces titres : lance-les un par un dans le jam.");
        };
        let first = if self.state.social.may_control() { JamAction::Play { track: first } } else { JamAction::Enqueue { track: first } };
        let mut count = 1;
        self.say(ClientMessage::Jam { action: first });
        for track in shared {
            count += 1;
            self.say(ClientMessage::Jam { action: JamAction::Enqueue { track } });
        }
        self.notify(if count > 1 { format!("{count} titres envoyés au jam.") } else { "Titre envoyé au jam.".to_owned() });
    }

    // --- Commandes ---------------------------------------------------------

    async fn command(&mut self, command: Command) {
        match command {
            Command::SetClientId(id) => {
                let id = id.trim().to_ascii_lowercase();
                if !settings::is_client_id(&id) {
                    return self.notify("Un Client ID compte 32 caractères, chiffres et lettres de a à f.");
                }
                if self.change_settings(|values| values.client_id = Some(id.clone())) {
                    self.link.sign_out();
                    self.auth.set_client_id(id).await;
                    self.session_changed();
                }
            }
            Command::SetServer(text) => {
                let server = settings::normalize_server(&text);
                if server.is_none() && !text.trim().is_empty() {
                    return self.notify("L'adresse du serveur doit commencer par https://.");
                }
                let changed = self.change_settings(|values| {
                    values.server = server;
                    values.friends_off = false;
                });
                if changed {
                    self.read_session();
                    self.link.restart();
                }
            }
            Command::EnableFriends => {
                if self.change_settings(|values| values.friends_off = false) {
                    self.read_session();
                    self.link.restart();
                }
            }
            Command::Prefer(preferences) => {
                let old = &self.state.session.preferences;
                let relink = preferences.codes != old.codes;
                let rescan = preferences.local != old.local;
                let quieter = preferences.private && !old.private;
                self.state.session.preferences = preferences.clone();
                if self.change_settings(|values| values.preferences = preferences) && relink {
                    self.link.restart();
                }
                self.open_sources();
                if rescan {
                    self.scan_files();
                }
                if quieter {
                    self.hush();
                }
                if !self.state.player.paused {
                    self.skip_hidden();
                }
            }
            Command::ScanFiles => self.scan_files(),
            Command::OpenDashboard => self.open_in_browser(DASHBOARD),
            Command::Login => match self.auth.begin() {
                Ok(url) => {
                    self.open_in_browser(url.as_str());
                    self.state.session.login_page = Some(url.into());
                }
                Err(error) => self.notify(Failure::from(error).to_string()),
            },
            Command::Logout => {
                self.link.sign_out();
                self.auth.logout().await;
                // L'autre connexion vise le même compte : elle part avec lui.
                self.ask_spotify(Ask::Forget);
                self.change_settings(|values| values.spotify_jams = false);
                self.session_changed();
            }
            Command::RetryPlayer => self.start_player(),
            Command::PlayerUnavailable => {
                self.player_missing = true;
                self.state.player.status = PlayerStatus::Failed(NO_WEBVIEW);
            }

            Command::Play { tracks, start, context } => self.play_from(&tracks, start, context),
            Command::PlayAll { tracks, context } => self.play_all(&self.known_list(tracks, context.as_deref()), context),
            Command::PlayShuffled { tracks, context } => self.play_shuffled(&self.known_list(tracks, context.as_deref()), context),
            Command::PlayFrom { track, context, position } => {
                if self.state.social.jam.is_some() {
                    return self.notify("Un jam ne lit que de la musique.");
                }
                self.play(Play {
                    context: Some(context),
                    start: Some(track.uri),
                    position_ms: u64::try_from(position.as_millis()).unwrap_or(0),
                    ..Play::default()
                });
            }
            Command::Enqueue(track) => self.enqueue(track),
            Command::EnqueueAll(tracks) => self.enqueue_all(tracks),
            Command::PlayNext(tracks) => self.play_next(tracks),
            Command::EnqueueCard { card, first } => {
                let (api, discover) = (Arc::clone(&self.api), Arc::clone(&self.discover));
                self.spawn(async move {
                    let tracks = match card.kind {
                        Kind::Album => api.album(&card.id).await?.tracks,
                        Kind::Playlist => match whole_playlist(&api, &card.id).await {
                            // Spotify garde pour lui le contenu de ses propres playlists.
                            Err(error @ (Error::Forbidden | Error::NotFound)) => discover.contents(&card.uri).await.map_err(|_| error)?,
                            read => read?,
                        },
                        Kind::Artist => api.popular(&card.id, &card.name).await?,
                        Kind::Show | Kind::Book => return Err(Error::NotFound),
                    };
                    Ok(Some(Input::ForQueue { tracks, first }))
                });
            }
            Command::JumpTo(id) => self.jump_to(id),
            Command::Unqueue(id) => self.plan.remove(id),
            Command::MoveInQueue { id, before } => self.plan.move_before(id, before),
            Command::ClearQueue => self.plan.clear(),
            Command::Radio(seed) => {
                self.notify(format!("Radio de « {} »…", seed.name));
                let discover = Arc::clone(&self.discover);
                self.spawn(async move {
                    let tracks = discover.radio(&seed.uri, seed.artist.as_ref()).await?;
                    Ok(Some(Input::Radio { seed, tracks }))
                });
            }
            Command::Dj => self.start_dj(),
            Command::Canvas(uri) => self.find_canvas(uri),
            Command::ForgetListens => match self.listens.clear() {
                Ok(()) => {
                    self.state.listened += 1;
                    self.notify("Historique d'écoute effacé.");
                }
                Err(error) => {
                    tracing::error!(%error, "historique d'écoute non effacé");
                    self.notify("L'historique n'a pas pu être effacé.");
                }
            },
            Command::Toggle => self.toggle(),
            Command::Next if self.idle() => self.next_from_idle(),
            Command::Next if self.file() => self.after_file(true),
            Command::Next if self.here() && self.file_next() => self.play_file_next(),
            Command::Next if self.here() && self.plan.head().is_some() && self.state.player.track.is_some() => self.hand_over(true),
            Command::Next if self.to_follow().is_some() => self.find_following(true),
            Command::Next => {
                if !self.through_jam(JamAction::Next) && !self.control(Control::Next) {
                    self.plan.skipped();
                    self.order(PageOrder::Next);
                }
            }
            Command::Previous if self.back_own() => {}
            Command::Previous => {
                if !self.through_jam(JamAction::Seek { position_ms: 0 }) {
                    if self.state.player.position_at(std::time::Instant::now()) > RESTART_AFTER {
                        self.seek(Duration::ZERO);
                    } else if !self.control(Control::Previous) {
                        self.order(PageOrder::Previous);
                    }
                }
            }
            Command::Seek(position) => {
                let position_ms = u64::try_from(position.as_millis()).unwrap_or(0);
                if !self.through_jam(JamAction::Seek { position_ms }) {
                    self.seek(position);
                }
            }
            Command::Volume(value) => {
                let value = value.clamp(0.0, 1.0);
                if let Some(remote) = &mut self.state.devices.remote {
                    if remote.volume.is_some() {
                        remote.volume = Some(value);
                        self.remote_volume = Some((value, Instant::now() + VOLUME_DELAY));
                    }
                    return;
                }
                self.state.player.volume = value;
                self.order(PageOrder::Volume { volume: loudness(value) });
                self.volume_due = Some(Instant::now() + VOLUME_DELAY);
            }
            Command::Shuffle => self.next_shuffle(),
            Command::Repeat if self.repeat_own() => {}
            Command::Repeat => {
                let before = self.state.player.repeat;
                let mode = before.next();
                let inputs = self.inputs.clone();
                self.state.player.repeat = mode;
                let asked = self.with_device(move |api, device| async move {
                    let done = api.repeat(&device, mode).await;
                    let _ = inputs.send(Input::Repeated(if done.is_ok() { mode } else { before }));
                    done.map(|()| None)
                });
                if !asked {
                    self.state.player.repeat = before;
                }
            }

            Command::Sleep(sleep) => {
                self.state.sleep = sleep.map(|sleep| match sleep {
                    SleepIn::Minutes(minutes) => Sleep::At(std::time::Instant::now() + Duration::from_secs(60 * u64::from(minutes))),
                    SleepIn::EndOfTrack => Sleep::EndOfTrack,
                });
            }
            Command::RefreshDevices => self.refresh_devices(),
            Command::UseDevice(device) => self.use_device(device),

            Command::Save { uri, name, saved } => self.save(uri, name, saved),
            Command::SaveTracks { uris, saved } => {
                if uris.iter().any(|uri| self.state.player.is_current(uri)) {
                    self.state.player.saved = Some(saved);
                }
                let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
                self.spawn(async move {
                    if let Err(error) = api.set_saved(&uris, saved).await {
                        let _ = inputs.send(Input::NotSaved { uris, saved });
                        return Err(error);
                    }
                    let verb = if saved { "ajoutés à" } else { "retirés de" };
                    Ok(Some(Input::Library(Some(format!("{} titres {verb} tes titres likés.", uris.len())))))
                });
            }
            Command::AddToPlaylist { playlist, playlist_name, tracks, twice } => {
                let Some(tracks) = self.shareable_only(tracks) else { return };
                let api = Arc::clone(&self.api);
                self.spawn(async move {
                    if !twice {
                        let known = known_in(&api, &playlist).await;
                        let new: Vec<Track> = tracks.iter().filter(|track| !known.contains(&track.uri)).cloned().collect();
                        if new.len() < tracks.len() {
                            return Ok(Some(Input::Duplicates(Duplicates { playlist, playlist_name, tracks, new: new.into() })));
                        }
                    }
                    let uris: Vec<_> = tracks.iter().map(|track| track.uri.clone()).collect();
                    api.add_to_playlist(&playlist, &uris).await?;
                    Ok(Some(Input::Contents(Some(format!("{} à « {playlist_name} ».", added(&tracks))))))
                });
            }
            Command::CreatePlaylist { name, tracks } => {
                let Some(tracks) = self.shareable_only(tracks) else { return };
                let name: String = name.trim().chars().take(PLAYLIST_NAME_CHARS).collect();
                let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
                self.spawn(async move {
                    let playlist = api.create_playlist(&name).await?;
                    if tracks.is_empty() {
                        return Ok(Some(Input::Created(playlist)));
                    }
                    let _ = inputs.send(Input::Library(None));
                    let uris: Vec<_> = tracks.iter().map(|track| track.uri.clone()).collect();
                    api.add_to_playlist(&playlist.id, &uris).await?;
                    Ok(Some(Input::Notice(format!("{} à « {name} ».", added(&tracks)))))
                });
            }
            Command::EditPlaylist { playlist, mut edit } => {
                edit.name = edit.name.map(|name| name.trim().chars().take(PLAYLIST_NAME_CHARS).collect());
                let api = Arc::clone(&self.api);
                self.spawn(async move {
                    api.edit_playlist(&playlist, edit).await?;
                    Ok(Some(Input::Library(Some("Playlist modifiée.".to_owned()))))
                });
            }
            Command::SetPlaylistCover { playlist, jpeg } => {
                if self.auth.outdated() {
                    return self.notify("Reconnecte-toi une fois dans les réglages pour pouvoir changer l'image.");
                }
                let api = Arc::clone(&self.api);
                self.spawn(async move {
                    api.set_playlist_cover(&playlist, &jpeg).await?;
                    // Spotify prépare la nouvelle image quelques instants après l'avoir acceptée.
                    tokio::time::sleep(COVER_DELAY).await;
                    Ok(Some(Input::Library(Some("Image changée.".to_owned()))))
                });
            }
            Command::RemoveFromPlaylist { playlist, uris } => {
                self.change_contents(move |api| async move { api.remove_from_playlist(&playlist, &uris).await });
            }
            Command::MoveInPlaylist { playlist, from, before } => {
                self.change_contents(move |api| async move {
                    for (from, before) in steps(&from, before) {
                        api.move_in_playlist(&playlist, from, before).await?;
                    }
                    Ok(())
                });
            }

            Command::Social(message) => self.say(message),
            Command::ShareTrack { friend, track } => match shareable(&track) {
                Some(shared) => {
                    let name = self.state.social.name_of(&friend).to_owned();
                    if self.try_say(ClientMessage::SendMessage { to: friend, body: MessageBody::Track { track: shared } }) {
                        self.notify(format!("« {} » envoyé à {name}.", track.name));
                    }
                }
                None => self.notify("Ce titre ne se partage pas."),
            },
            Command::InviteToJam(friend) => {
                if let Some(code) = self.state.social.jam.as_ref().map(|jam| jam.code.clone()) {
                    let name = self.state.social.name_of(&friend).to_owned();
                    if self.try_say(ClientMessage::SendMessage { to: friend, body: MessageBody::JamInvite { code } }) {
                        self.notify(format!("Invitation envoyée à {name}."));
                    }
                }
            }
            Command::CreateJam => {
                let player = &self.state.player;
                let position = player.position_at(std::time::Instant::now());
                self.say(ClientMessage::CreateJam {
                    track: player.track.as_ref().and_then(shareable),
                    position_ms: u64::try_from(position.as_millis()).unwrap_or(0),
                    paused: player.paused,
                });
            }
            Command::Jam(action) => self.say(ClientMessage::Jam { action }),
            Command::Reading(friend) => {
                self.reading = friend;
                self.open_reading();
            }
            Command::LoadOlder(friend) => self.load_older(friend),
            Command::Notify(text) => self.notify(text),
            Command::ReloadLibrary => {
                self.api.forget_playlists();
                self.state.library += 1;
            }
            Command::AllowSpotifyJams(allowed) => {
                if self.change_settings(|values| values.spotify_jams = allowed) {
                    self.ask_spotify(if allowed { Ask::Open } else { Ask::Forget });
                }
            }
            Command::SpotifyJam(ask) => {
                if self.state.social.jam.is_some() && matches!(ask, Ask::Join(_) | Ask::Create) {
                    return self.notify("Quitte d'abord ton jam Unisson.");
                }
                if self.settings.get().spotify_jams {
                    self.ask_spotify(ask);
                }
            }
            Command::CreateJamWith(track) => match shareable(&track) {
                Some(shared) => self.say(ClientMessage::CreateJam { track: Some(shared), position_ms: 0, paused: false }),
                None => self.notify("Ce titre ne se partage pas."),
            },
            Command::CreateSpotifyJamWith(track) => {
                self.play(Play { uris: vec![track.uri], ..Play::default() });
                self.ask_spotify(Ask::Create);
            }
            Command::PlayUri(uri) => {
                if self.state.social.jam.is_some() {
                    return self.notify("Quitte d'abord ton jam Unisson.");
                }
                self.play(Play { uris: vec![uri], ..Play::default() });
            }
            Command::ListenHere => {
                self.with_device(|api, device| async move { api.transfer(&device, true).await.map(|()| None) });
            }
        }
    }

    fn ask_spotify(&self, ask: Ask) {
        // La tâche des Jams vit aussi longtemps que l'application.
        let _ = self.jams.send((ask, self.device.clone()));
    }

    fn open_in_browser(&mut self, url: &str) {
        if let Err(error) = (self.browser)(url) {
            tracing::error!(%error, "navigateur non ouvert");
            self.notify("Le navigateur ne s'est pas ouvert.");
        }
    }

    fn play_from(&mut self, tracks: &[Track], start: usize, context: Option<String>) {
        let Some(track) = tracks.get(start) else { return };
        if self.state.social.jam.is_some() {
            if !self.state.social.may_control() {
                return self.enqueue(track.clone());
            }
            return match shareable(track) {
                Some(shared) => self.say(ClientMessage::Jam { action: JamAction::Play { track: shared } }),
                None => self.notify("Ce titre ne se partage pas."),
            };
        }
        if has_files(tracks) {
            // Le rang change quand des titres illisibles sortent de la liste.
            let before = tracks[..start].iter().filter(|track| self.allows(track)).count();
            return self.play_own(self.allowed(tracks), Some(before), context, self.state.player.shuffle);
        }
        let context = self.without_explicit(context, tracks);
        let uris = tracks[start..].iter().filter(|track| self.allows(track)).take(LIST_BATCH).map(|track| track.uri.clone()).collect();
        let start = context.is_some().then(|| track.uri.clone());
        self.play(Play { context, uris, start, ..Play::default() });
    }

    fn seek(&mut self, position: Duration) {
        if let Some(resume) = &mut self.resume {
            resume.position_ms = u64::try_from(position.as_millis()).unwrap_or(0);
            self.state.player.jump(position);
        } else if self.control(Control::Seek(position)) {
            self.state.player.jump(position);
        } else {
            self.seek_locally(position);
        }
    }

    /// L'interface montre déjà le résultat ; un refus lui fait tout relire.
    fn change_contents<F>(&self, change: impl FnOnce(Arc<Api>) -> F)
    where
        F: Future<Output = Result<(), Error>> + Send + 'static,
    {
        let change = change(Arc::clone(&self.api));
        self.spawn(async move { Ok(change.await.err().map(|error| Input::Contents(Some(Failure::from(error).to_string())))) });
    }

    /// Faux si aucun lecteur n'est prêt.
    fn with_device<F>(&mut self, work: impl FnOnce(Arc<Api>, String) -> F) -> bool
    where
        F: Future<Output = Result<Option<Input>, Error>> + Send + 'static,
    {
        match self.target() {
            Some(device) => {
                self.spawn(work(Arc::clone(&self.api), device));
                true
            }
            None => {
                self.notify("Le lecteur n'est pas encore prêt.");
                false
            }
        }
    }

    /// Sans les fichiers de l'ordinateur, que Spotify refuse de cette façon. `None` s'il ne reste rien.
    fn shareable_only(&mut self, tracks: Arc<[Track]>) -> Option<Arc<[Track]>> {
        if !tracks.iter().any(Track::is_local) {
            return Some(tracks);
        }
        let rest: Arc<[Track]> = tracks.iter().filter(|track| !track.is_local()).cloned().collect();
        self.notify("Spotify ne laisse ranger les fichiers d'un ordinateur dans une playlist que depuis sa propre appli.");
        (!rest.is_empty()).then_some(rest)
    }

    /// Passe le titre en cours si l'utilisateur ne veut plus l'entendre.
    fn skip_hidden(&mut self) {
        if self.here() && !self.idle() && self.state.player.track.as_ref().is_some_and(|track| self.hides(track)) {
            let _ = self.inputs.send(Input::Command(Command::Next));
        }
    }

    /// Une session privée commence : ce qui était annoncé s'efface.
    fn hush(&mut self) {
        self.listening = None;
        if self.announced.take().is_some() {
            self.link.send(ClientMessage::SetActivity { track: None, playing: false });
        }
    }

    fn save(&mut self, uri: String, name: String, saved: bool) {
        if is_local(&uri) {
            return self.notify("Spotify ne laisse liker que ses propres titres.");
        }
        // Le cœur répond tout de suite ; il revient en arrière si Spotify refuse.
        let current = self.state.player.is_current(&uri);
        if current {
            self.state.player.saved = Some(saved);
        }
        let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
        self.spawn(async move {
            if let Err(error) = api.set_saved(std::slice::from_ref(&uri), saved).await {
                let _ = inputs.send(Input::NotSaved { uris: vec![uri], saved });
                return Err(error);
            }
            let verb = if saved { "ajouté à" } else { "retiré de" };
            Ok(Some(Input::Library(Some(format!("« {name} » {verb} ta bibliothèque.")))))
        });
    }

    // --- Amis --------------------------------------------------------------

    fn try_say(&mut self, message: ClientMessage) -> bool {
        let sent = self.link.send(message);
        if !sent {
            self.notify(OFFLINE);
        }
        sent
    }

    fn say(&mut self, message: ClientMessage) {
        self.try_say(message);
    }

    fn announce_activity(&mut self) {
        let social = &self.state.social;
        if social.status != Status::Online || !social.sharing || self.state.session.preferences.private {
            return;
        }
        let playing = !self.state.player.paused;
        let Some(track) = self.state.player.track.as_ref().and_then(shareable) else { return };
        let mark = (track.uri.clone(), playing);
        if self.announced.as_ref() != Some(&mark) && self.link.send(ClientMessage::SetActivity { track: Some(track), playing }) {
            self.announced = Some(mark);
        }
    }

    fn reannounce_activity(&mut self) {
        self.announced = None;
        self.activity_due = Some(Instant::now() + ACTIVITY_DELAY);
    }

    fn link_changed(&mut self, status: Status) {
        // Pendant une reconnexion, l'interface garde ce qu'elle montrait.
        if matches!(status, Status::Off | Status::Refused | Status::Outdated) {
            self.state.social = Social { clock_offset: self.state.social.clock_offset, ..Social::default() };
        }
        self.state.social.status = status;
    }

    fn open_reading(&mut self) {
        let Some(friend) = self.reading.clone() else { return };
        if !self.state.social.threads.contains_key(&friend) {
            self.load_history(friend.clone(), None);
        }
        let social = &mut self.state.social;
        if let Some(conversation) = social.conversations.get(&friend).filter(|conversation| conversation.unread > 0) {
            let up_to = conversation.last.id;
            self.link.send(ClientMessage::MarkRead { friend, up_to });
        }
    }

    fn load_history(&mut self, friend: String, before: Option<i64>) {
        if self.link.send(ClientMessage::History { friend: friend.clone(), before }) {
            Arc::make_mut(self.state.social.threads.entry(friend).or_default()).loading = true;
        }
    }

    fn load_older(&mut self, friend: String) {
        let before = match self.state.social.threads.get(&friend) {
            Some(thread) if thread.more && !thread.loading => thread.messages.first().map(|message| message.id),
            _ => return,
        };
        self.load_history(friend, before);
    }

    fn social(&mut self, message: ServerMessage) {
        let social = &mut self.state.social;
        match message {
            ServerMessage::Ready { me, friend_code, sharing, friends, incoming, outgoing, conversations, jam, now } => {
                let conversations: HashMap<_, _> =
                    conversations.into_iter().map(|c| (c.friend, Conversation { last: c.last, unread: c.unread })).collect();
                let offset = i64::try_from(now).unwrap_or(0) - i64::try_from(crate::social::now_ms()).unwrap_or(0);
                *social = Social {
                    status: Status::Online,
                    me: Some(me),
                    friend_code,
                    sharing,
                    friends,
                    incoming,
                    outgoing,
                    conversations,
                    threads: HashMap::new(),
                    jam: social.jam.take(),
                    detached: social.detached,
                    clock_offset: offset,
                };
                self.jam_changed(jam);
                self.open_reading();
                self.reannounce_activity();
            }
            ServerMessage::Settings { friend_code, sharing } => {
                let resumed = sharing && !social.sharing;
                social.friend_code = friend_code;
                social.sharing = sharing;
                if resumed {
                    self.reannounce_activity();
                }
            }
            ServerMessage::Friends { friends, incoming, outgoing } => {
                let asking: Vec<_> =
                    incoming.iter().filter(|person| !social.incoming.contains(person)).map(|person| person.name.clone()).collect();
                social.friends = friends;
                social.incoming = incoming;
                social.outgoing = outgoing;
                // Une amitié rompue emporte sa conversation.
                let known: HashSet<_> = social.friends.iter().map(|friend| friend.profile.id.as_str()).collect();
                social.conversations.retain(|friend, _| known.contains(friend.as_str()));
                social.threads.retain(|friend, _| known.contains(friend.as_str()));
                for name in asking {
                    self.notify(format!("{name} veut t'ajouter en ami."));
                }
            }
            ServerMessage::FriendUpdate { friend } => {
                if let Some(known) = social.friends.iter_mut().find(|known| known.profile.id == friend.profile.id) {
                    *known = friend;
                }
            }
            ServerMessage::Message { message } => self.message(message),
            ServerMessage::Read { friend, up_to } => {
                if let Some(conversation) = social.conversations.get_mut(&friend).filter(|conversation| conversation.last.id <= up_to) {
                    conversation.unread = 0;
                }
            }
            ServerMessage::History { friend, messages, more } => {
                let thread = Arc::make_mut(social.threads.entry(friend).or_default());
                thread.merge(messages);
                thread.more = more;
                thread.loading = false;
            }
            ServerMessage::Jam { jam } => self.jam_changed(jam),
            // La liaison a déjà oublié le serveur : il ne reste qu'à le montrer.
            ServerMessage::Deleted => {
                *social = Social::default();
                self.read_session();
                self.link.restart();
            }
            ServerMessage::Error { code } => self.notify(texts::social(code)),
            ServerMessage::Pong { .. } => {}
        }
    }

    fn message(&mut self, message: unisson_protocol::Message) {
        let social = &mut self.state.social;
        let mine = message.from == social.my_id();
        let friend = if mine { message.to.clone() } else { message.from.clone() };
        let text = preview(&message.body);
        if let Some(thread) = social.threads.get_mut(&friend) {
            Arc::make_mut(thread).merge([message.clone()]);
        }
        let unread = if mine { 0 } else { social.conversations.get(&friend).map_or(0, |known| known.unread) + 1 };
        social.conversations.insert(friend.clone(), Conversation { last: message, unread });
        if self.reading.as_ref() == Some(&friend) {
            self.open_reading();
        } else if !mine {
            let name = self.state.social.name_of(&friend).to_owned();
            self.notify_from(format!("{name} : {text}"), Some(friend));
        }
    }

    fn jam_changed(&mut self, jam: Option<JamState>) {
        let before = self.state.social.jam.take();
        let was_host = before.as_ref().is_some_and(|before| before.host == self.state.social.my_id());
        self.state.social.jam = jam.map(Arc::new);
        let Some(jam) = self.state.social.jam.clone() else {
            self.state.social.detached = false;
            return;
        };
        self.leave_remote();
        if self.resume.take().is_some() {
            // Rien ne joue vraiment : le jam doit lancer son titre lui-même.
            self.state.player.track = None;
        }
        let Some(before) = before.filter(|before| before.code == jam.code) else {
            self.state.social.detached = false;
            self.follower = Follower::default();
            self.follow_jam();
            return;
        };
        for member in jam.members.iter().filter(|member| !before.members.contains(member)) {
            self.notify(format!("{} a rejoint le jam.", member.name));
        }
        if !was_host && self.state.social.is_host() {
            self.notify("Tu es maintenant hôte du jam.");
        }
        if jam.playback != before.playback {
            self.follower.interrupt();
            self.follow_jam();
        }
    }
}

impl Drop for Conductor {
    fn drop(&mut self) {
        self.finish_listening();
        self.keep_place();
    }
}

#[cfg(test)]
mod tests {
    use super::steps;

    #[test]
    fn deplace_plusieurs_titres_d_une_playlist() {
        for from in [vec![2], vec![0, 1], vec![1, 5], vec![0, 3, 6], vec![4, 5, 6]] {
            for before in 0..=7 {
                let mut list: Vec<usize> = (0..7).collect();
                for (from, before) in steps(&from, before) {
                    // Même règle que Spotify : `before` se compte avant de retirer l'élément.
                    let moved = list.remove(from);
                    list.insert(if before > from { before - 1 } else { before }, moved);
                }
                let mut wanted: Vec<usize> = (0..before).filter(|item| !from.contains(item)).collect();
                wanted.extend(&from);
                wanted.extend((before..7).filter(|item| !from.contains(item)));
                assert_eq!(list, wanted, "{from:?} avant {before}");
            }
        }
    }
}
