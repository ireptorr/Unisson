//! L'état complet que l'interface dessine.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Instant;

use unisson_protocol::{Friend, JamState, Message, Profile, Track as Shared};

use crate::canvas::Canvas;
use crate::dj::Dj;
use crate::plan::Planned;
use crate::player::Player;
use crate::settings::Preferences;
use crate::social::{Status, now_ms};
use crate::spotify::model::{Card, Device, Named, Track};
use crate::spotify_jam::SpotifyJam;

#[derive(Debug, Clone, Default)]
pub struct State {
    pub session: Session,
    pub player: Player,
    pub social: Social,
    pub spotify_jam: SpotifyJam,
    pub notices: Vec<Notice>,
    /// Augmente quand une seconde instance demande la fenêtre.
    pub focus_requests: u64,
    pub devices: Devices,
    pub sleep: Option<Sleep>,
    /// Augmente quand la bibliothèque ou une playlist change : les listes affichées se relisent.
    pub library: u64,
    /// Augmente quand Spotify refuse d'ajouter ou de retirer un élément : ce que l'interface montrait d'avance est faux.
    pub refusals: u64,
    /// Dernière playlist créée vide : l'interface l'ouvre.
    pub created: Option<Card>,
    /// Dernier ajout retenu parce que des titres y étaient déjà.
    pub duplicates: Option<Arc<Duplicates>>,
    /// Augmente quand le contenu d'une playlist n'est plus celui qui est affiché.
    pub contents: u64,
    /// Augmente quand des titres rejoignent la file.
    pub queue: u64,
    /// Titres choisis pour la suite, avant ceux de la liste en cours. Seulement quand la musique joue ici.
    pub plan: Arc<Vec<Planned>>,
    /// Nom de la radio en cours, qui n'a pas d'adresse chez Spotify.
    pub station: Option<String>,
    /// Le DJ de Spotify, quand c'est lui qui choisit.
    pub dj: Option<Dj>,
    /// Vidéo du dernier titre pour lequel l'interface en a demandé une.
    pub canvas: Option<Arc<Canvas>>,
    /// Augmente quand une source de suggestions s'ouvre ou se ferme.
    pub sources: u64,
    /// Augmente quand la liste des fichiers locaux change.
    pub files: u64,
    /// Une lecture des dossiers est en cours.
    pub scanning: bool,
    /// C'est Unisson qui déroule la liste en cours, pas Spotify : sa suite est dans `plan`.
    pub driven: bool,
    /// Lecture aléatoire intelligente : les titres que Spotify a glissés dans la liste.
    pub smart: Option<Arc<HashSet<String>>>,
    /// Augmente à chaque écoute gardée.
    pub listened: u64,
    /// Playlists, albums et artistes lancés, le dernier d'abord.
    pub recent: Arc<Vec<String>>,
}

/// Des titres déjà présents dans la playlist où on les ajoute.
#[derive(Debug, Clone)]
pub struct Duplicates {
    pub playlist: String,
    pub playlist_name: String,
    pub tracks: Arc<[Track]>,
    /// Ceux qui n'y sont pas encore.
    pub new: Arc<[Track]>,
}

#[derive(Debug, Clone, Default)]
pub struct Devices {
    pub list: Vec<Device>,
    pub loading: bool,
    /// Autre appareil qui joue et que l'on commande. `None` quand c'est cet ordinateur.
    pub remote: Option<Device>,
}

/// Arrêt programmé de la lecture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sleep {
    At(Instant),
    EndOfTrack,
}

impl State {
    /// Volume de l'appareil qui joue. `None` s'il ne se règle pas d'ici.
    pub fn volume(&self) -> Option<f32> {
        self.devices.remote.as_ref().map_or(Some(self.player.volume), |device| device.volume)
    }
}

#[derive(Debug, Clone, Default)]
pub struct Session {
    pub logged_in: bool,
    pub client_id: Option<String>,
    pub server: Option<String>,
    pub redirect: String,
    /// Page de connexion en cours, à recopier si le navigateur ne s'ouvre pas.
    pub login_page: Option<String>,
    /// L'exécutable connaît déjà le Client ID et le serveur d'amis.
    pub ready_made: bool,
    /// Compte d'amis supprimé par l'utilisateur.
    pub friends_off: bool,
    /// Il faut se reconnecter une fois pour que tout marche.
    pub outdated: bool,
    pub preferences: Preferences,
}

#[derive(Debug, Clone)]
pub struct Notice {
    pub id: u64,
    pub text: String,
    /// Ami à qui répondre d'un clic.
    pub friend: Option<String>,
    pub at: Instant,
}

#[derive(Debug, Clone, Default)]
pub struct Social {
    pub status: Status,
    pub me: Option<Profile>,
    pub friend_code: String,
    pub sharing: bool,
    pub friends: Vec<Friend>,
    pub incoming: Vec<Profile>,
    pub outgoing: Vec<Profile>,
    pub conversations: HashMap<String, Conversation>,
    pub threads: HashMap<String, Arc<Thread>>,
    pub jam: Option<Arc<JamState>>,
    /// En pause pour soi seul, pendant que le jam continue.
    pub detached: bool,
    pub clock_offset: i64,
}

#[derive(Debug, Clone)]
pub struct Conversation {
    pub last: Message,
    pub unread: u32,
}

#[derive(Debug, Clone, Default)]
pub struct Thread {
    pub messages: Vec<Message>,
    pub more: bool,
    pub loading: bool,
}

impl Thread {
    /// Ajoute sans doublon, dans l'ordre d'envoi.
    pub fn merge(&mut self, added: impl IntoIterator<Item = Message>) {
        self.messages.extend(added);
        self.messages.sort_by_key(|message| message.id);
        self.messages.dedup_by_key(|message| message.id);
    }
}

impl Social {
    pub fn server_now(&self) -> u64 {
        now_ms().saturating_add_signed(self.clock_offset)
    }

    pub fn my_id(&self) -> &str {
        self.me.as_ref().map_or("", |me| &me.id)
    }

    pub fn friend(&self, id: &str) -> Option<&Friend> {
        self.friends.iter().find(|friend| friend.profile.id == id)
    }

    pub fn name_of<'a>(&'a self, id: &str) -> &'a str {
        if id == self.my_id() {
            return "Toi";
        }
        let member = || self.jam.as_ref()?.members.iter().find(|member| member.id == id).map(|member| member.name.as_str());
        self.friend(id).map(|friend| friend.profile.name.as_str()).or_else(member).unwrap_or("Quelqu'un")
    }

    pub fn is_host(&self) -> bool {
        self.jam.as_ref().is_some_and(|jam| jam.host == self.my_id())
    }

    /// Vrai hors jam : on est toujours maître de sa propre lecture.
    pub fn may_control(&self) -> bool {
        self.jam.as_ref().is_none_or(|jam| jam.guests_control || jam.host == self.my_id())
    }

    pub fn unread(&self) -> u32 {
        self.conversations.values().map(|conversation| conversation.unread).sum()
    }
}

/// Forme d'un titre partagé avec des amis, bornée comme le serveur l'exige.
pub fn shareable(track: &Track) -> Option<Shared> {
    let cut = |text: &str| text.chars().take(300).collect::<String>();
    let shared = Shared {
        uri: track.uri.clone(),
        name: cut(&track.name),
        artists: cut(&track.artist_names()),
        image: track.image.clone().filter(|url| url.starts_with("https://")),
        duration_ms: track.duration_ms.max(1000),
    };
    shared.is_valid().then_some(shared)
}

/// L'inverse : un titre reçu d'un ami, sous la forme du reste de l'interface.
pub fn from_shared(track: &Shared) -> Track {
    Track {
        uri: track.uri.clone(),
        name: track.name.clone(),
        artists: vec![Named { id: None, name: track.artists.clone() }],
        album: None,
        image: track.image.clone(),
        duration_ms: track.duration_ms,
        playable: true,
        ..Track::default()
    }
}
