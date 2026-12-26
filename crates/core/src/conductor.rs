//! Le chef d'orchestre : seul propriétaire de l'état. Tout lui arrive par
//! une file d'[`Input`], traitée dans l'ordre, puis il publie un instantané.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use tokio::time::Instant;
use unisson_protocol::{ClientMessage, JamAction, JamState, MessageBody, ServerMessage};

use crate::Wake;
use crate::jam::{CHECK, Follower, Order, Outside};
use crate::player::{PageEvent, PageOrder, Status as PlayerStatus, loudness};
use crate::settings::{self, Settings};
use crate::social::{Link, Status};
use crate::spotify::model::Track;
use crate::spotify::{Api, Auth, Error, Play, RepeatMode};
use crate::spotify_jam::{Ask, SpotifyJam};
use crate::state::{Conversation, Notice, Social, State, shareable};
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
const PLAYLIST_NAME_CHARS: usize = 100;
const NO_WEBVIEW: &str = "Le lecteur a besoin de Microsoft Edge WebView2. Installe-le depuis le site de Microsoft, puis relance Unisson.";
const DASHBOARD: &str = "https://developer.spotify.com/dashboard";

type Browser = fn(&str) -> std::io::Result<()>;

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
    Enqueue(Track),
    Toggle,
    Next,
    Previous,
    Seek(Duration),
    /// De 0 à 1.
    Volume(f32),
    Shuffle,
    Repeat,

    Save {
        uri: String,
        name: String,
        saved: bool,
    },
    AddToPlaylist {
        playlist: String,
        playlist_name: String,
        track: Track,
    },
    CreatePlaylist {
        name: String,
        track: Track,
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
    /// Accepte ou retire les Jams de Spotify, dont l'accès n'est pas officiel.
    AllowSpotifyJams(bool),
    SpotifyJam(Ask),
    /// Fait jouer ici ce que Spotify joue sur un autre appareil du compte.
    ListenHere,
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
    PlayFailed { uri: Option<String>, error: Error },
    Saved { uri: String, saved: bool },
    Shuffled(bool),
    Repeated(RepeatMode),
    SpotifyJam(SpotifyJam),
    SpotifyJamLoggedIn,
}

pub struct Conductor {
    state: State,
    published: watch::Sender<Arc<State>>,
    auth: Arc<Auth>,
    api: Arc<Api>,
    link: Arc<Link>,
    jams: mpsc::UnboundedSender<(Ask, Option<String>)>,
    settings: Arc<Settings>,
    inputs: mpsc::UnboundedSender<Input>,
    wake: Wake,
    browser: Browser,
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

impl Conductor {
    #[expect(clippy::too_many_arguments, reason = "appelé une seule fois, au démarrage")]
    pub fn new(
        auth: Arc<Auth>,
        api: Arc<Api>,
        link: Arc<Link>,
        jams: mpsc::UnboundedSender<(Ask, Option<String>)>,
        settings: Arc<Settings>,
        inputs: mpsc::UnboundedSender<Input>,
        wake: Wake,
        browser: Browser,
    ) -> Self {
        let mut conductor = Self {
            state: State::default(),
            published: watch::Sender::new(Arc::default()),
            auth,
            api,
            link,
            jams,
            settings,
            inputs,
            wake,
            browser,
            page: None,
            device: None,
            player_missing: false,
            waiting_play: None,
            follower: Follower::default(),
            next_check: Instant::now(),
            reading: None,
            activity_due: None,
            volume_due: None,
            announced: None,
            next_notice: 1,
        };
        if let Some(volume) = conductor.settings.get().volume {
            conductor.state.player.volume = volume.clamp(0.0, 1.0);
        }
        if conductor.settings.get().spotify_jams {
            conductor.ask_spotify(Ask::Open);
        }
        conductor.read_session();
        conductor.publish();
        conductor
    }

    pub fn watch(&self) -> watch::Receiver<Arc<State>> {
        self.published.subscribe()
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Input>) {
        self.link.restart();
        loop {
            let deadline = self.deadline();
            tokio::select! {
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
            self.publish();
        }
    }

    fn publish(&self) {
        self.published.send_replace(Arc::new(self.state.clone()));
        (self.wake)();
    }

    fn deadline(&self) -> Option<Instant> {
        let notice = self.state.notices.first().map(|notice| Instant::from_std(notice.at) + NOTICE_LIFE);
        let jam = self.state.social.jam.is_some().then_some(self.next_check);
        let play = self.waiting_play.as_ref().map(|(_, until)| *until);
        [notice, jam, play, self.activity_due, self.volume_due].into_iter().flatten().min()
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
        self.api.forget_everything();
        self.device = None;
        self.waiting_play = None;
        self.announced = None;
        let volume = self.state.player.volume;
        self.state.player = crate::Player { volume, ..Default::default() };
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
            }
            Input::Page(event) => self.page_event(event).await,
            Input::Link(status) => self.link_changed(status),
            Input::Social(message) => self.social(*message),
            Input::Clock(offset) => self.state.social.clock_offset = offset,
            Input::Notice(text) => self.notify(text),
            Input::PlayFailed { uri, error } => {
                self.state.player.starting = false;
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
            Input::Shuffled(on) => self.state.player.shuffle = on,
            Input::Repeated(mode) => self.state.player.repeat = mode,
            Input::SpotifyJam(jam) => {
                if let Some(page) = jam.login_page.as_ref().filter(|page| self.state.spotify_jam.login_page.as_ref() != Some(*page)) {
                    self.open_in_browser(page);
                }
                self.state.spotify_jam = jam;
            }
            Input::SpotifyJamLoggedIn => self.ask_spotify(Ask::Open),
        }
    }

    // --- Lecteur -----------------------------------------------------------

    fn start_player(&mut self) {
        if self.page.is_some() && self.state.session.logged_in {
            self.state.player.status = PlayerStatus::Loading;
            self.order(PageOrder::Start { volume: loudness(self.state.player.volume) });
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
            PageEvent::Failed { reason } => {
                self.device = None;
                self.state.player.status = PlayerStatus::Failed(reason.text());
            }
            PageEvent::State { state } => self.player_changed(state),
        }
    }

    fn player_changed(&mut self, state: Option<crate::player::SdkState>) {
        let was_paused = self.state.player.paused;
        let before = self.state.player.track.as_ref().map(|track| track.uri.clone());
        self.state.player.apply(state);
        let player = &self.state.player;
        let uri = player.track.as_ref().map(|track| track.uri.clone());
        let pause_changed = player.paused != was_paused;
        if uri != before
            && let Some(uri) = uri.clone()
        {
            let api = Arc::clone(&self.api);
            self.spawn(async move {
                // Un cœur vide vaut mieux qu'une erreur affichée à chaque titre.
                let saved = api.saved(std::slice::from_ref(&uri)).await.ok().and_then(|saved| saved.first().copied());
                Ok(saved.map(|saved| Input::Saved { uri, saved }))
            });
        }
        if uri != before || pause_changed {
            self.activity_due = Some(Instant::now() + ACTIVITY_DELAY);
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

    fn play(&mut self, play: Play) {
        if self.player_missing {
            return self.notify(NO_WEBVIEW);
        }
        self.state.player.starting = true;
        let Some(device) = self.device.clone() else {
            // Un lecteur en échec est relancé par la demande suivante plutôt que laissé mort.
            if matches!(self.state.player.status, PlayerStatus::Failed(_)) {
                self.start_player();
            }
            self.waiting_play = Some((play, Instant::now() + READY_TIMEOUT));
            return;
        };
        let api = Arc::clone(&self.api);
        let uri = play.uris.first().cloned();
        self.spawn(async move {
            let mut result = api.play(&device, play.clone()).await;
            if matches!(result, Err(Error::NotFound)) {
                tokio::time::sleep(DEVICE_RETRY).await;
                result = api.play(&device, play).await;
            }
            Ok(result.err().map(|error| Input::PlayFailed { uri, error }))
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
            Some(Order::Play { uri, position }) => self.play(Play {
                context: None,
                uris: vec![uri],
                start: None,
                position_ms: u64::try_from(position.as_millis()).unwrap_or(0),
            }),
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
        let social = &self.state.social;
        let Some(jam) = &social.jam else {
            let paused = self.state.player.paused;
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
        let Some(device) = self.device.clone() else { return self.notify("Le lecteur n'est pas encore prêt.") };
        let api = Arc::clone(&self.api);
        self.spawn(async move {
            api.enqueue(&device, &track.uri).await?;
            Ok(Some(Input::Notice(format!("« {} » ajouté à la file.", track.name))))
        });
    }

    fn play_all(&mut self, tracks: &[Track], context: Option<String>) {
        if self.state.social.jam.is_none() {
            let uris = tracks.iter().filter(|track| track.playable).take(LIST_BATCH).map(|track| track.uri.clone()).collect();
            return self.play(Play { context, uris, start: None, position_ms: 0 });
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
                if self.change_settings(|values| values.server = server) {
                    self.read_session();
                    self.link.restart();
                }
            }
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
            Command::PlayAll { tracks, context } => self.play_all(&tracks, context),
            Command::Enqueue(track) => self.enqueue(track),
            Command::Toggle => self.toggle(),
            Command::Next => {
                if !self.through_jam(JamAction::Next) {
                    self.order(PageOrder::Next);
                }
            }
            Command::Previous => {
                if !self.through_jam(JamAction::Seek { position_ms: 0 }) {
                    if self.state.player.position_at(std::time::Instant::now()) > RESTART_AFTER {
                        self.seek_locally(Duration::ZERO);
                    } else {
                        self.order(PageOrder::Previous);
                    }
                }
            }
            Command::Seek(position) => {
                let position_ms = u64::try_from(position.as_millis()).unwrap_or(0);
                if !self.through_jam(JamAction::Seek { position_ms }) {
                    self.seek_locally(position);
                }
            }
            Command::Volume(value) => {
                let value = value.clamp(0.0, 1.0);
                self.state.player.volume = value;
                self.order(PageOrder::Volume { volume: loudness(value) });
                self.volume_due = Some(Instant::now() + VOLUME_DELAY);
            }
            Command::Shuffle => {
                let on = !self.state.player.shuffle;
                self.with_device(move |api, device| async move { api.shuffle(&device, on).await.map(|()| Some(Input::Shuffled(on))) });
            }
            Command::Repeat => {
                let mode = self.state.player.repeat.next();
                self.with_device(move |api, device| async move { api.repeat(&device, mode).await.map(|()| Some(Input::Repeated(mode))) });
            }

            Command::Save { uri, name, saved } => self.save(uri, name, saved),
            Command::AddToPlaylist { playlist, playlist_name, track } => {
                let api = Arc::clone(&self.api);
                self.spawn(async move {
                    api.add_to_playlist(&playlist, std::slice::from_ref(&track.uri)).await?;
                    Ok(Some(Input::Notice(format!("« {} » ajouté à « {playlist_name} ».", track.name))))
                });
            }
            Command::CreatePlaylist { name, track } => {
                let name: String = name.trim().chars().take(PLAYLIST_NAME_CHARS).collect();
                let api = Arc::clone(&self.api);
                self.spawn(async move {
                    let playlist = api.create_playlist(&name).await?;
                    api.add_to_playlist(&playlist.id, std::slice::from_ref(&track.uri)).await?;
                    Ok(Some(Input::Notice(format!("« {} » ajouté à « {name} ».", track.name))))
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
            Command::ListenHere => {
                self.with_device(|api, device| async move { api.transfer(&device).await.map(|()| None) });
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
        let play = if context.is_some() {
            Play { context, uris: Vec::new(), start: Some(track.uri.clone()), position_ms: 0 }
        } else {
            let uris = tracks[start..].iter().filter(|track| track.playable).take(LIST_BATCH).map(|track| track.uri.clone()).collect();
            Play { context: None, uris, start: None, position_ms: 0 }
        };
        self.play(play);
    }

    fn with_device<F>(&mut self, work: impl FnOnce(Arc<Api>, String) -> F)
    where
        F: Future<Output = Result<Option<Input>, Error>> + Send + 'static,
    {
        match self.device.clone() {
            Some(device) => self.spawn(work(Arc::clone(&self.api), device)),
            None => self.notify("Le lecteur n'est pas encore prêt."),
        }
    }

    fn save(&mut self, uri: String, name: String, saved: bool) {
        // Le cœur répond tout de suite ; il revient en arrière si Spotify refuse.
        let current = self.state.player.is_current(&uri);
        if current {
            self.state.player.saved = Some(saved);
        }
        let (api, inputs) = (Arc::clone(&self.api), self.inputs.clone());
        self.spawn(async move {
            if let Err(error) = api.set_saved(&uri, saved).await {
                let _ = inputs.send(Input::Saved { uri, saved: !saved });
                return Err(error);
            }
            let verb = if saved { "ajouté à" } else { "retiré de" };
            Ok(Some(Input::Notice(format!("« {name} » {verb} ta bibliothèque."))))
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
        if social.status != Status::Online || !social.sharing {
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
