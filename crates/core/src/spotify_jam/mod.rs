//! Les vrais Jams de Spotify, ceux de son application.
//!
//! Spotify n'ouvre pas cette fonction aux autres applications : tout passe par ses adresses
//! internes, qui peuvent changer sans prévenir et dont l'usage peut coûter un compte. Rien ici
//! ne part donc sans l'accord explicite de l'utilisateur. Seule la participation passe par là :
//! le son reste celui du lecteur officiel.
//!
//! Les routes viennent de Starless (MIT, Bairon Villar) et de spotify-group-session.

mod chats;
mod door;
mod friends;
mod link;
pub mod wire;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use futures_util::{FutureExt, StreamExt};
use librespot_core::SessionConfig;
use serde::Deserialize;
use tokio::sync::{mpsc, oneshot};
use tokio::time::{Instant, sleep_until};

use crate::conductor::Input;
use crate::local::JAM_LOGIN_PATH;
use crate::secrets::Secrets;
use crate::spotify::{Auth, Error, Result};
use crate::texts::Failure;
pub use chats::{Chat, ChatAsk, ChatBody, ChatMessage, ChatTarget, Chats, OpenChat, Request, preview as chat_preview};
pub use door::{Door, Operation};
pub use friends::{Friends, SpotifyFriend, SpotifyProfile};
pub use link::code as invitation_code;

/// Assez pour voir arriver quelqu'un, sans harceler Spotify.
const REFRESH: Duration = Duration::from_secs(12);
const REFRESH_FRIENDS: Duration = Duration::from_secs(60);
/// Au-delà, le panneau ne sert plus et chaque nom coûte une demande.
const MOST_FRIENDS: usize = 50;
/// Noms demandés en même temps.
const TOGETHER: usize = 8;
/// Noms de titres gardés en mémoire.
const MOST_SONGS: usize = 500;
const PROFILE_PLAYLISTS: u32 = 50;
const PROFILE_ARTISTS: u32 = 10;
const SCOPES: &str = "streaming user-read-private user-read-playback-state user-modify-playback-state user-read-currently-playing";

/// Ce que l'interface montre des Jams de Spotify.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpotifyJam {
    pub step: Step,
    /// Page de connexion en cours, à recopier si le navigateur ne s'ouvre pas.
    pub login_page: Option<String>,
    pub room: Option<Room>,
    /// Amis suivis sur Spotify et leur dernière écoute.
    pub friends: Friends,
    /// Conversations de la messagerie de Spotify.
    pub chats: Chats,
    pub chat: Option<OpenChat>,
}

impl SpotifyJam {
    pub fn unread(&self) -> u32 {
        let Chats::Known(chats) = &self.chats else { return 0 };
        u32::try_from(chats.iter().filter(|chat| chat.unread).count()).unwrap_or(u32::MAX)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    /// L'utilisateur n'a pas accepté cet accès.
    #[default]
    Off,
    LoggedOut,
    Busy,
    Ready,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub id: String,
    /// Lien à envoyer pour inviter quelqu'un.
    pub link: Option<String>,
    pub host: bool,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Reprend la connexion gardée, ou annonce qu'il en faut une.
    Open,
    Login,
    Create,
    /// Lien ou code d'invitation.
    Join(String),
    Leave,
    /// Titres à mettre dans la file du Jam.
    Enqueue(Vec<String>),
    /// Messages privés.
    Chat(ChatAsk),
    /// Accord retiré : la connexion est effacée.
    Forget,
}

/// Réponse de Spotify. Tout est facultatif sauf l'identifiant : ce format n'est garanti par personne.
#[derive(Debug, Deserialize)]
struct RawRoom {
    session_id: String,
    join_session_token: Option<String>,
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    is_session_owner: bool,
    #[serde(default)]
    session_members: Vec<RawMember>,
}

#[derive(Debug, Deserialize)]
struct RawMember {
    id: Option<String>,
    username: Option<String>,
    display_name: Option<String>,
    image_url: Option<String>,
}

impl RawRoom {
    fn room(self) -> Room {
        let members = self.session_members.into_iter().filter_map(|member| {
            let id = member.id.or_else(|| member.username.clone())?;
            let name = member.display_name.or(member.username).unwrap_or_else(|| "Quelqu'un".to_owned());
            Some(Member { id, name, image: member.image_url.filter(|url| url.starts_with("https://")) })
        });
        Room {
            members: members.collect(),
            link: self.join_session_token.as_deref().map(link::invitation),
            host: self.is_session_owner,
            id: self.session_id,
        }
    }
}

/// Connexion au nom de l'application de Spotify : ses adresses internes ne répondent à aucune autre.
pub fn auth(http: reqwest::Client, secrets: Arc<Secrets>, accounts: String, origin: &str) -> Auth {
    let client_id = SessionConfig::default().client_id;
    Auth::for_client(http, secrets, Some(client_id), SCOPES, accounts, format!("{origin}{JAM_LOGIN_PATH}"))
}

/// Quelqu'un à lire, et où rendre son profil.
pub type ProfileAsk = (String, oneshot::Sender<Result<SpotifyProfile>>);

enum Learned {
    Person(Result<friends::Person>, String),
    Song(Result<friends::Song>, String),
}

struct Jams {
    auth: Arc<Auth>,
    http: reqwest::Client,
    door: Door,
    inputs: mpsc::UnboundedSender<Input>,
    shown: SpotifyJam,
    next_refresh: Instant,
    next_friends: Instant,
    /// Code d'invitation et lien court du dernier Jam. Vide quand Spotify n'en a pas donné : on ne redemande pas.
    short: Option<(String, Option<String>)>,
    /// La forme de l'activité d'écoute n'est notée qu'une fois par lancement.
    feed_noted: bool,
    /// Noms déjà lus, par identifiant de personne puis par titre.
    people: HashMap<String, friends::Person>,
    songs: HashMap<String, friends::Song>,
    reading: chats::Reading,
}

/// Lance la tâche des Jams. Elle n'appelle Spotify qu'après une première demande.
/// Chaque demande vient avec l'appareil du lecteur, s'il est prêt.
pub fn start(
    auth: Arc<Auth>,
    http: reqwest::Client,
    door: Door,
    inputs: mpsc::UnboundedSender<Input>,
) -> (mpsc::UnboundedSender<(Ask, Option<String>)>, mpsc::UnboundedSender<ProfileAsk>) {
    let (asks, inbox) = mpsc::unbounded_channel();
    let (profiles, wanted) = mpsc::unbounded_channel();
    let jams = Jams {
        auth,
        http,
        door,
        inputs,
        shown: SpotifyJam::default(),
        next_refresh: Instant::now(),
        next_friends: Instant::now(),
        short: None,
        feed_noted: false,
        people: HashMap::new(),
        songs: HashMap::new(),
        reading: chats::Reading::new(),
    };
    tokio::spawn(jams.run(inbox, wanted));
    (asks, profiles)
}

impl Jams {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<(Ask, Option<String>)>, mut wanted: mpsc::UnboundedReceiver<ProfileAsk>) {
        loop {
            let watching = self.shown.room.is_some();
            let connected = matches!(self.shown.step, Step::Ready | Step::Busy);
            tokio::select! {
                ask = inbox.recv() => {
                    let Some((ask, device)) = ask else { return };
                    if let Err(error) = self.answer(ask, device.as_deref()).await {
                        self.failed(&error);
                    }
                    self.next_refresh = Instant::now() + REFRESH;
                }
                Some((id, reply)) = wanted.recv() => {
                    let read = if connected {
                        self.door.get::<friends::RawProfile>(&friends::person_path(&id, PROFILE_PLAYLISTS, PROFILE_ARTISTS)).await
                    } else {
                        Err(Error::LoggedOut)
                    };
                    // La page a pu être quittée entre-temps.
                    let _ = reply.send(read.map(|raw| raw.profile(&id)));
                }
                () = sleep_until(self.next_refresh), if watching => {
                    self.refresh().await;
                    self.next_refresh = Instant::now() + REFRESH;
                }
                () = sleep_until(self.reading.next_list), if connected => {
                    let read = self.refresh_chats().await;
                    self.lost(read);
                }
                () = sleep_until(self.reading.next_open), if connected && self.shown.chat.is_some() => {
                    let read = self.refresh_open().await;
                    self.lost(read);
                }
                () = sleep_until(self.next_friends), if connected => {
                    self.refresh_friends().await;
                    self.next_friends = Instant::now() + REFRESH_FRIENDS;
                }
            }
        }
    }

    fn show(&mut self, step: Step, room: Option<Room>) {
        let mut next = SpotifyJam { step, login_page: None, room, ..self.shown.clone() };
        if matches!(step, Step::Off | Step::LoggedOut) {
            // La connexion suivante relira tout de suite les amis et les messages.
            self.next_friends = Instant::now();
            self.reading.reset();
            next = SpotifyJam { step, ..SpotifyJam::default() };
        }
        self.publish(next);
    }

    fn publish(&mut self, next: SpotifyJam) {
        if self.shown != next {
            self.shown = next.clone();
            // Le chef d'orchestre ne s'arrête qu'avec toute l'application.
            let _ = self.inputs.send(Input::SpotifyJam(next));
        }
    }

    fn notify(&self, text: impl Into<String>) {
        let _ = self.inputs.send(Input::Notice(text.into()));
    }

    /// Une lecture de fond qui rate reviendra : seule une connexion perdue se dit.
    fn lost(&mut self, read: Result<()>) {
        match read {
            Err(Error::LoggedOut) => self.failed(&Error::LoggedOut),
            Err(error) => tracing::warn!(%error, "messages Spotify non relus"),
            Ok(()) => {}
        }
    }

    fn failed(&mut self, error: &Error) {
        tracing::warn!(%error, "Jam de Spotify en échec");
        if matches!(error, Error::LoggedOut) {
            self.door.close();
            self.show(Step::LoggedOut, None);
            return self.notify("Reconnecte-toi à Spotify pour ses Jams.");
        }
        let room = self.shown.room.clone();
        self.show(Step::Ready, room);
        self.notify(match error {
            Error::NotFound => "Ce Jam n'existe plus, ou le lien est incomplet.".to_owned(),
            Error::Forbidden | Error::Refused => "Spotify refuse l'accès à ce Jam.".to_owned(),
            Error::Unexpected(_) => "Spotify a refusé cette demande. Ses Jams ont peut-être changé.".to_owned(),
            other => Failure::from(other.clone()).to_string(),
        });
    }

    async fn answer(&mut self, ask: Ask, device: Option<&str>) -> Result<()> {
        match ask {
            Ask::Open => {
                if self.auth.logged_in() {
                    let room = self.shown.room.take();
                    self.show(Step::Ready, room);
                } else {
                    self.show(Step::LoggedOut, None);
                }
            }
            Ask::Login => {
                let page = self.auth.begin()?;
                self.publish(SpotifyJam { step: Step::LoggedOut, login_page: Some(page.into()), ..SpotifyJam::default() });
            }
            Ask::Create => {
                self.show(Step::Busy, None);
                let room: RawRoom = self.door.get(&with_device("/social-connect/v2/sessions/current_or_new?activate=true", device)).await?;
                self.enter(room).await;
            }
            Ask::Join(text) => {
                self.show(Step::Busy, None);
                let token = link::token(&self.http, &text).await?.ok_or(Error::NotFound)?;
                let path = format!("/social-connect/v2/sessions/join/{token}?join_type=deeplinking&playback_control=listen_and_control");
                let room: RawRoom = self.door.post(&with_device(&path, device)).await?;
                self.enter(room).await;
            }
            Ask::Leave => {
                if let Some(room) = self.shown.room.clone() {
                    self.show(Step::Busy, Some(room.clone()));
                    match self.door.send(&with_device(&format!("/social-connect/v2/sessions/{}/leave", room.id), device)).await {
                        // Déjà terminé par son hôte : le résultat voulu est là.
                        Ok(()) | Err(Error::NotFound) => self.show(Step::Ready, None),
                        Err(error) => return Err(error),
                    }
                }
            }
            Ask::Enqueue(uris) => {
                let room = self.shown.room.as_ref().ok_or(Error::NotFound)?;
                let device = device.ok_or(Error::NotFound)?;
                let path = format!("/social-connect/v2/sessions/{}/commands/from/{device}", room.id);
                let count = uris.len();
                for uri in uris {
                    let answer: CommandAnswer = self.door.post_json(&path, &enqueue_command(&uri, device)).await?;
                    if answer.status != COMMAND_DONE {
                        tracing::warn!(status = answer.status, "titre refusé par le Jam");
                        self.notify("Le Jam n'a pas pris ce titre. L'hôte en réserve peut-être le contrôle.");
                        return Ok(());
                    }
                }
                self.notify(if count > 1 { format!("{count} titres ajoutés au Jam.") } else { "Titre ajouté au Jam.".to_owned() });
            }
            Ask::Chat(ask) => self.chat(ask).await?,
            Ask::Forget => {
                if let Some(room) = self.shown.room.take() {
                    // Au mieux : l'accord est retiré quoi que réponde Spotify.
                    let _ = self.door.send(&format!("/social-connect/v2/sessions/{}/leave", room.id)).await;
                }
                self.door.close();
                self.auth.logout().await;
                self.show(Step::Off, None);
            }
        }
        Ok(())
    }

    /// Montre le Jam tout de suite, puis remplace son lien par le lien court de Spotify.
    async fn enter(&mut self, raw: RawRoom) {
        let token = raw.join_session_token.clone();
        let mut room = raw.room();
        let Some(token) = token else { return self.show(Step::Ready, Some(room)) };
        if self.short.as_ref().is_none_or(|(known, _)| *known != token) {
            self.show(Step::Ready, Some(room.clone()));
            let short = match self.door.post_json::<link::Short>(link::SHORTENER, &link::short_request(&token)).await {
                Ok(answer) => answer.link(),
                Err(error) => {
                    // Le lien long mène au même endroit.
                    tracing::warn!(%error, "lien court du Jam indisponible");
                    None
                }
            };
            tracing::info!(found = short.is_some(), "lien court du Jam demandé");
            self.short = Some((token, short));
        }
        if let Some((_, Some(short))) = &self.short {
            room.link = Some(short.clone());
        }
        self.show(Step::Ready, Some(room));
    }

    async fn refresh_friends(&mut self) {
        let read = match self.listening().await {
            // Vide peut aussi vouloir dire que sa forme a changé.
            Ok(friends) if friends.is_empty() => {
                self.door.get::<friends::RawList>(friends::LIST).await.map(friends::RawList::friends).or(Ok(friends))
            }
            Ok(friends) => Ok(friends),
            Err(Error::LoggedOut) => Err(Error::LoggedOut),
            Err(error) => {
                tracing::warn!(%error, "activité d'écoute indisponible, ancienne liste demandée");
                self.door.get::<friends::RawList>(friends::LIST).await.map(friends::RawList::friends)
            }
        };
        let friends = match read {
            Ok(list) => {
                tracing::info!(count = list.len(), "amis Spotify lus");
                Friends::Known(list)
            }
            Err(Error::LoggedOut) => return self.failed(&Error::LoggedOut),
            Err(error) => {
                tracing::warn!(%error, "amis Spotify non lus");
                // Une coupure passagère garde la liste déjà affichée.
                if matches!(self.shown.friends, Friends::Known(_)) {
                    return;
                }
                Friends::Failed
            }
        };
        self.publish(SpotifyJam { friends, ..self.shown.clone() });
    }

    /// « Activité d'écoute » de l'application officielle. Elle ne donne que des identifiants : les noms se lisent ensuite.
    async fn listening(&mut self) -> Result<Vec<SpotifyFriend>> {
        let feed = self.door.post_common(friends::FEED, &serde_json::json!({ "unused": true, "resultLimit": 100 })).await?;
        let listens = friends::listens(&feed);
        if !std::mem::replace(&mut self.feed_noted, true) {
            tracing::info!(count = listens.len(), shape = friends::shape(&feed), "forme de l'activité d'écoute");
        }
        let shown = || listens.iter().take(MOST_FRIENDS);
        self.learn(shown().map(|listen| listen.user.clone()).collect(), shown().map(|listen| listen.track_uri.clone()).collect()).await;
        let mut found = Vec::new();
        for listen in listens.into_iter().take(MOST_FRIENDS) {
            let person = self.person(&listen.user).await;
            let song = self.song(&listen.track_uri).await;
            found.push(SpotifyFriend {
                name: person.name.unwrap_or_else(|| listen.user.clone()),
                image: person.image_url.filter(|url| url.starts_with("https://")),
                id: listen.user,
                at: listen.at,
                track_uri: listen.track_uri,
                artist: song.artists(),
                track: song.name,
            });
        }
        Ok(found)
    }

    /// Lit ensemble les noms encore inconnus : un par un, une longue liste ferait attendre tout le reste.
    async fn learn(&mut self, people: HashSet<String>, songs: HashSet<String>) {
        let people = people.into_iter().filter(|id| !self.people.contains_key(id)).map(|id| {
            let mut door = self.door.clone();
            async move { Learned::Person(door.get(&friends::person_path(&id, 0, 0)).await, id) }.boxed()
        });
        let songs = songs.into_iter().filter(|uri| !self.songs.contains_key(uri)).filter_map(|uri| {
            let mut door = self.door.clone();
            let path = friends::song_path(&uri)?;
            Some(async move { Learned::Song(door.get(&path).await, uri) }.boxed())
        });
        let asked: Vec<_> = people.chain(songs).collect();
        if asked.is_empty() {
            return;
        }
        if self.songs.len() >= MOST_SONGS {
            self.songs.clear();
        }
        let mut answers = futures_util::stream::iter(asked).buffer_unordered(TOGETHER);
        while let Some(answer) = answers.next().await {
            match answer {
                Learned::Person(Ok(person), id) => {
                    self.people.insert(id, person);
                }
                Learned::Song(Ok(song), uri) => {
                    self.songs.insert(uri, song);
                }
                // Redemandé au moment de l'afficher.
                Learned::Person(Err(_), _) | Learned::Song(Err(_), _) => {}
            }
        }
    }

    /// Le nom de quelqu'un, demandé une seule fois. Vide si Spotify ne le donne pas.
    async fn person(&mut self, id: &str) -> friends::Person {
        if let Some(person) = self.people.get(id) {
            return person.clone();
        }
        match self.door.get::<friends::Person>(&friends::person_path(id, 0, 0)).await {
            Ok(person) => self.people.entry(id.to_owned()).or_insert(person).clone(),
            Err(error) => {
                tracing::warn!(%error, "nom d'une personne non lu");
                friends::Person::default()
            }
        }
    }

    async fn song(&mut self, uri: &str) -> friends::Song {
        if let Some(song) = self.songs.get(uri) {
            return song.clone();
        }
        let Some(path) = friends::song_path(uri) else { return friends::Song::default() };
        if self.songs.len() >= MOST_SONGS {
            self.songs.clear();
        }
        match self.door.get::<friends::Song>(&path).await {
            Ok(song) => self.songs.entry(uri.to_owned()).or_insert(song).clone(),
            Err(error) => {
                tracing::warn!(%error, "titre partagé non lu");
                friends::Song::default()
            }
        }
    }

    /// Relit le Jam sans jamais en ouvrir un.
    async fn refresh(&mut self) {
        let Some(room) = self.shown.room.clone() else { return };
        match self.door.get::<RawRoom>("/social-connect/v2/sessions/current_or_new?activate=false").await {
            Ok(fresh) if fresh.session_id == room.id && fresh.active != Some(false) => self.enter(fresh).await,
            Ok(_) | Err(Error::NotFound) => {
                self.show(Step::Ready, None);
                self.notify("Le Jam est terminé.");
            }
            Err(Error::LoggedOut) => self.failed(&Error::LoggedOut),
            // Une coupure passagère ne fait pas quitter le Jam.
            Err(error) => tracing::debug!(%error, "Jam de Spotify non relu"),
        }
    }
}

const COMMAND_DONE: &str = "RECOVERED";

#[derive(Debug, Deserialize)]
struct CommandAnswer {
    status: String,
}

fn enqueue_command(uri: &str, device: &str) -> serde_json::Value {
    let now = crate::social::now_ms();
    // Deux demandes de même numéro passeraient pour un seul essai répété.
    let number = || (0..32).map(|_| char::from(b"0123456789abcdef"[crate::random::below(16)])).collect::<String>();
    serde_json::json!({
        "command": {
            "endpoint": "add_to_queue",
            "track": { "uri": uri },
            "options": { "override_restrictions": false, "only_for_local_device": false, "system_initiated": false },
            "logging_params": {
                "command_initiated_time": now, "command_received_time": now, "page_instance_ids": [], "interaction_ids": [],
                "device_identifier": device, "command_id": number(),
            },
        },
        "connection_type": "wlan",
        "intent_id": number(),
    })
}

fn with_device(path: &str, device: Option<&str>) -> String {
    let Some(device) = device else { return path.to_owned() };
    let separator = if path.contains('?') { '&' } else { '?' };
    format!("{path}{separator}local_device_id={device}")
}
