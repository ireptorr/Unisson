//! Ce que l'interface reçoit, et les formes brutes de l'API dont on le tire.
//!
//! En 2026 Spotify a renommé une partie des champs des playlists (`tracks`
//! devient `items`, `track` devient `item`) sans basculer toutes les applications en
//! même temps : les deux noms sont acceptés ici, et nulle part ailleurs.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub id: Option<String>,
    pub name: String,
}

pub fn is_local(uri: &str) -> bool {
    uri.starts_with("spotify:local:")
}

/// Un titre, ou un épisode : l'émission tient alors la place de l'artiste et de l'album.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Track {
    pub uri: String,
    pub name: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub image: Option<String>,
    pub duration_ms: u64,
    pub playable: bool,
    pub explicit: bool,
    /// Date ISO d'ajout à la liste, ou d'écoute dans l'historique.
    pub added: Option<String>,
    pub disc: u32,
}

impl Track {
    pub fn is_episode(&self) -> bool {
        self.uri.starts_with("spotify:episode:") || self.uri.starts_with("spotify:chapter:")
    }

    /// Un fichier d'un ordinateur : Spotify n'en connaît que le nom.
    pub fn is_local(&self) -> bool {
        is_local(&self.uri)
    }

    pub fn artist_names(&self) -> String {
        raw::join(&self.artists)
    }

    /// Identifiant de Spotify, sans le début de l'adresse.
    pub fn id(&self) -> &str {
        self.uri.rsplit(':').next().unwrap_or_default()
    }
}

/// Une carte : playlist, album, artiste, podcast ou livre audio.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub kind: Kind,
    pub id: String,
    pub uri: String,
    pub name: String,
    pub detail: String,
    pub image: Option<String>,
    /// Date ISO de sortie, vide quand elle n'a pas de sens.
    pub date: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Playlist,
    Album,
    Artist,
    Show,
    Book,
}

impl Kind {
    /// Nom dans une adresse Spotify.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playlist => "playlist",
            Self::Album => "album",
            Self::Artist => "artist",
            Self::Show => "show",
            Self::Book => "audiobook",
        }
    }
}

/// Période sur laquelle Spotify calcule les plus écoutés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Period {
    Month,
    HalfYear,
    Year,
}

impl Period {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Month => "short_term",
            Self::HalfYear => "medium_term",
            Self::Year => "long_term",
        }
    }
}

/// Partie de la discographie d'un artiste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Albums,
    Singles,
    AppearsOn,
    Compilations,
}

impl Group {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Albums => "album",
            Self::Singles => "single",
            Self::AppearsOn => "appears_on",
            Self::Compilations => "compilation",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Position de la page suivante, `None` à la fin.
    pub next: Option<u32>,
    pub total: u32,
}

/// Le compte connecté.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Me {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Home {
    pub recent: Vec<Track>,
    /// Albums des derniers titres écoutés.
    pub recent_albums: Vec<Card>,
    pub top_tracks: Vec<Track>,
    pub top_artists: Vec<Card>,
}

#[derive(Debug, Clone)]
pub struct Playlist {
    pub card: Card,
    pub description: String,
    pub public: bool,
    pub collaborative: bool,
    /// Créée par l'utilisateur : lui seul peut en changer le nom ou l'image.
    pub mine: bool,
    /// Ses titres peuvent être changés, comme propriétaire ou collaborateur.
    pub editable: bool,
}

/// Ce qui change dans une playlist ; `None` laisse tel quel.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PlaylistEdit {
    pub name: Option<String>,
    pub description: Option<String>,
    pub public: Option<bool>,
    pub collaborative: Option<bool>,
}

#[derive(Debug, Clone)]
pub struct Album {
    pub card: Card,
    pub artists: Vec<Named>,
    pub tracks: Vec<Track>,
    /// « Album », « Single », « Compilation ».
    pub kind: &'static str,
    pub label: String,
    pub copyrights: Vec<String>,
}

/// Un podcast ou un livre audio.
#[derive(Debug, Clone)]
pub struct Show {
    pub card: Card,
    pub about: String,
    pub episodes: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Episode {
    pub track: Track,
    pub about: String,
    pub date: String,
    /// Où l'écoute s'est arrêtée. Zéro pour un épisode jamais commencé.
    pub position_ms: u64,
    pub finished: bool,
}

#[derive(Debug, Clone, Default)]
pub struct Search {
    pub tracks: Vec<Track>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
    pub shows: Vec<Card>,
    pub books: Vec<Card>,
    pub episodes: Vec<Episode>,
}

/// Un appareil où Spotify peut jouer.
#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
    /// « Computer », « Smartphone », « Speaker »…
    pub kind: String,
    pub active: bool,
    /// Refuse toute commande venue de l'API.
    pub restricted: bool,
    /// De 0 à 1, `None` si l'appareil ne se règle pas à distance.
    pub volume: Option<f32>,
}

/// Ce qui joue sur le compte, quel que soit l'appareil.
#[derive(Debug, Clone)]
pub struct Playback {
    pub device: Device,
    pub track: Option<Track>,
    pub context: Option<String>,
    pub playing: bool,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat: crate::spotify::RepeatMode,
}

pub mod raw {
    use super::{Card, Deserialize, Device, Episode, Kind, Named, Playback, Show, Track};
    use crate::spotify::RepeatMode;

    #[derive(Deserialize)]
    pub struct Paging<T> {
        // Spotify glisse des `null` à la place des éléments retirés du catalogue.
        #[serde(default = "Vec::new", deserialize_with = "readable", bound(deserialize = "T: Deserialize<'de>"))]
        pub items: Vec<Option<T>>,
        #[serde(default)]
        pub total: u32,
        pub next: Option<String>,
    }

    /// Un élément que l'on ne sait pas lire manque ; il n'emporte pas la page entière.
    fn readable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(items: D) -> Result<Vec<Option<T>>, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Element<T> {
            Known(T),
            Other(serde::de::IgnoredAny),
        }
        let items = Option::<Vec<Element<T>>>::deserialize(items)?.unwrap_or_default();
        let read = |item| match item {
            Element::Known(item) => Some(item),
            Element::Other(_) => None,
        };
        Ok(items.into_iter().map(read).collect())
    }

    impl<T> Paging<T> {
        pub fn map<U>(self, offset: u32, convert: impl FnMut(T) -> Option<U>) -> super::Page<U> {
            let read = u32::try_from(self.items.len()).unwrap_or(0);
            let next = self.next.filter(|_| read > 0).map(|_| offset + read);
            super::Page { items: self.items.into_iter().flatten().filter_map(convert).collect(), next, total: self.total }
        }
    }

    #[derive(Debug, Clone, Deserialize)]
    pub struct Image {
        pub url: String,
        #[serde(default)]
        pub width: Option<u32>,
    }

    /// La plus petite image qui reste nette à 300 px, sinon la première.
    pub fn pick(images: Option<Vec<Image>>) -> Option<String> {
        let mut images = images?;
        let best = images
            .iter()
            .enumerate()
            .filter_map(|(index, image)| image.width.filter(|width| *width >= 300).map(|width| (width, index)))
            .min()
            .map_or(0, |(_, index)| index);
        (best < images.len()).then(|| images.swap_remove(best).url)
    }

    /// Pour la grande pochette du titre en cours.
    pub fn largest(images: Option<Vec<Image>>) -> Option<String> {
        images?.into_iter().max_by_key(|image| image.width.unwrap_or(0)).map(|image| image.url)
    }

    #[derive(Clone, Deserialize)]
    pub struct SimpleAlbum {
        pub id: Option<String>,
        pub uri: Option<String>,
        pub name: String,
        pub images: Option<Vec<Image>>,
        #[serde(default)]
        pub artists: Vec<Named>,
        #[serde(default)]
        pub release_date: Option<String>,
        pub album_type: Option<String>,
    }

    pub fn join(artists: &[Named]) -> String {
        artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    impl SimpleAlbum {
        pub fn card(self) -> Option<Card> {
            let year = self.release_date.as_deref().and_then(|date| date.get(..4)).unwrap_or_default();
            let artists = join(&self.artists);
            let detail = [artists.as_str(), year].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            Some(Card {
                kind: Kind::Album,
                id: self.id?,
                uri: self.uri?,
                name: self.name,
                detail,
                image: pick(self.images),
                date: self.release_date.unwrap_or_default(),
            })
        }

        pub fn kind(&self) -> &'static str {
            match self.album_type.as_deref() {
                Some("single") => "Single",
                Some("compilation") => "Compilation",
                _ => "Album",
            }
        }
    }

    /// Un titre, un épisode de podcast ou un chapitre de livre audio.
    #[derive(Deserialize)]
    pub struct Item {
        #[serde(rename = "type")]
        pub kind: Option<String>,
        pub uri: Option<String>,
        pub name: String,
        #[serde(default)]
        pub artists: Vec<Named>,
        pub album: Option<SimpleAlbum>,
        #[serde(default)]
        pub duration_ms: u64,
        #[serde(default)]
        pub is_local: bool,
        pub is_playable: Option<bool>,
        #[serde(default)]
        pub explicit: bool,
        #[serde(default)]
        pub disc_number: u32,
        pub show: Option<SimpleShow>,
        pub images: Option<Vec<Image>>,
        pub description: Option<String>,
        pub release_date: Option<String>,
        pub resume_point: Option<Resume>,
        #[serde(default)]
        pub external_ids: Codes,
    }

    #[derive(Default, Deserialize)]
    pub struct Codes {
        pub isrc: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Several {
        #[serde(default)]
        pub tracks: Vec<serde_json::Value>,
    }

    #[derive(Deserialize)]
    pub struct Resume {
        #[serde(default)]
        pub fully_played: bool,
        #[serde(default)]
        pub resume_position_ms: u64,
    }

    impl Item {
        /// `None` pour un élément sans adresse.
        pub fn track(self) -> Option<Track> {
            let playable = !self.is_local && self.is_playable.unwrap_or(true);
            let (artists, album, image) = match (self.show, self.album) {
                (Some(show), _) => {
                    let named = Named { id: Some(show.id), name: show.name };
                    (vec![named.clone()], Some(named), pick(self.images).or_else(|| pick(show.images)))
                }
                (None, Some(album)) => (self.artists, Some(Named { id: album.id, name: album.name }), pick(album.images)),
                (None, None) => (self.artists, None, pick(self.images)),
            };
            Some(Track {
                playable,
                uri: self.uri?,
                name: self.name,
                artists,
                album,
                image,
                duration_ms: self.duration_ms,
                explicit: self.explicit,
                added: None,
                disc: self.disc_number,
            })
        }

        pub fn episode(mut self) -> Option<Episode> {
            let resume = self.resume_point.take();
            Some(Episode {
                about: self.description.take().unwrap_or_default(),
                date: self.release_date.take().unwrap_or_default(),
                position_ms: resume.as_ref().map_or(0, |resume| resume.resume_position_ms),
                finished: resume.is_some_and(|resume| resume.fully_played),
                track: self.track()?,
            })
        }
    }

    /// Ligne de playlist, de titres likés ou d'historique.
    #[derive(Deserialize)]
    pub struct Row {
        item: Option<Item>,
        track: Option<Item>,
        episode: Option<Item>,
        added_at: Option<String>,
        played_at: Option<String>,
    }

    impl Row {
        pub fn track(self) -> Option<Track> {
            let added = self.added_at.or(self.played_at);
            Some(Track { added, ..self.item.or(self.track)?.track()? })
        }

        pub fn episode(self) -> Option<Episode> {
            self.episode?.episode()
        }

        pub fn album(&self) -> Option<Card> {
            self.item.as_ref().or(self.track.as_ref())?.album.clone()?.card()
        }
    }

    #[derive(Deserialize)]
    pub struct SimpleShow {
        pub id: String,
        pub uri: String,
        pub name: String,
        pub publisher: Option<String>,
        #[serde(default)]
        pub authors: Vec<Author>,
        pub description: Option<String>,
        pub images: Option<Vec<Image>>,
        #[serde(default, alias = "total_chapters")]
        pub total_episodes: u32,
    }

    #[derive(Deserialize)]
    pub struct Author {
        pub name: String,
    }

    impl SimpleShow {
        fn by(&self) -> String {
            let authors: Vec<_> = self.authors.iter().map(|author| author.name.as_str()).collect();
            if authors.is_empty() { self.publisher.clone().unwrap_or_default() } else { authors.join(", ") }
        }

        pub fn card(self, kind: Kind) -> Card {
            let detail = self.by();
            Card { kind, id: self.id, uri: self.uri, name: self.name, detail, image: pick(self.images), date: String::new() }
        }

        pub fn show(mut self, kind: Kind) -> Show {
            Show { about: self.description.take().unwrap_or_default(), episodes: self.total_episodes, card: self.card(kind) }
        }
    }

    #[derive(Deserialize)]
    pub struct ShowRow {
        pub show: SimpleShow,
    }

    #[derive(Deserialize)]
    pub struct RawDevice {
        pub id: Option<String>,
        #[serde(default)]
        pub name: String,
        #[serde(rename = "type", default)]
        pub kind: String,
        #[serde(default)]
        pub is_active: bool,
        #[serde(default)]
        pub is_restricted: bool,
        pub volume_percent: Option<f32>,
        pub supports_volume: Option<bool>,
    }

    impl RawDevice {
        /// `None` pour un appareil que Spotify montre sans permettre de s'y adresser.
        pub fn device(self) -> Option<Device> {
            Some(Device {
                id: self.id?,
                name: self.name,
                kind: self.kind,
                active: self.is_active,
                restricted: self.is_restricted,
                volume: self.volume_percent.filter(|_| self.supports_volume.unwrap_or(true)).map(|percent| percent / 100.0),
            })
        }
    }

    #[derive(Deserialize)]
    pub struct Devices {
        #[serde(default)]
        pub devices: Vec<RawDevice>,
    }

    #[derive(Deserialize)]
    pub struct RawPlayback {
        pub device: Option<RawDevice>,
        pub item: Option<Item>,
        #[serde(default)]
        pub is_playing: bool,
        pub context: Option<Context>,
        pub progress_ms: Option<u64>,
        #[serde(default)]
        pub shuffle_state: bool,
        pub repeat_state: Option<String>,
    }

    #[derive(Deserialize)]
    pub struct Context {
        pub uri: Option<String>,
    }

    impl RawPlayback {
        pub fn playback(self) -> Option<Playback> {
            Some(Playback {
                device: self.device?.device()?,
                track: self.item.and_then(Item::track),
                context: self.context.and_then(|context| context.uri),
                playing: self.is_playing,
                position_ms: self.progress_ms.unwrap_or(0),
                shuffle: self.shuffle_state,
                repeat: match self.repeat_state.as_deref() {
                    Some("context") => RepeatMode::Context,
                    Some("track") => RepeatMode::Track,
                    _ => RepeatMode::Off,
                },
            })
        }
    }

    #[derive(Deserialize)]
    pub struct AlbumRow {
        pub album: SimpleAlbum,
    }

    #[derive(Deserialize)]
    pub struct User {
        pub id: String,
        pub display_name: Option<String>,
        #[serde(default)]
        pub images: Option<Vec<Image>>,
    }

    #[derive(Deserialize)]
    pub struct Playlist {
        pub id: String,
        pub uri: String,
        pub name: String,
        pub images: Option<Vec<Image>>,
        pub owner: Option<User>,
        #[serde(default)]
        pub collaborative: bool,
        pub public: Option<bool>,
        pub description: Option<String>,
    }

    impl Playlist {
        pub fn card(self) -> Card {
            let detail = self.owner.map(|owner| owner.display_name.unwrap_or(owner.id)).unwrap_or_default();
            Card {
                kind: Kind::Playlist,
                id: self.id,
                uri: self.uri,
                name: self.name,
                detail,
                image: pick(self.images),
                date: String::new(),
            }
        }
    }

    #[derive(Deserialize)]
    pub struct Artist {
        pub id: String,
        pub uri: String,
        pub name: String,
        pub images: Option<Vec<Image>>,
    }

    impl Artist {
        pub fn card(self) -> Card {
            Card {
                kind: Kind::Artist,
                id: self.id,
                uri: self.uri,
                name: self.name,
                detail: "Artiste".to_owned(),
                image: pick(self.images),
                date: String::new(),
            }
        }
    }

    #[derive(Deserialize)]
    pub struct Album {
        #[serde(flatten)]
        pub simple: SimpleAlbum,
        pub tracks: Paging<Item>,
        pub label: Option<String>,
        #[serde(default)]
        pub copyrights: Vec<Copyright>,
    }

    #[derive(Deserialize)]
    pub struct Copyright {
        #[serde(default)]
        pub text: String,
    }

    #[derive(Deserialize)]
    pub struct Followed {
        pub artists: Paging<Artist>,
    }

    #[derive(Deserialize)]
    pub struct Search {
        pub tracks: Option<Paging<Item>>,
        pub artists: Option<Paging<Artist>>,
        pub albums: Option<Paging<SimpleAlbum>>,
        pub playlists: Option<Paging<Playlist>>,
        pub shows: Option<Paging<SimpleShow>>,
        pub audiobooks: Option<Paging<SimpleShow>>,
        pub episodes: Option<Paging<Item>>,
    }

    #[derive(Deserialize)]
    pub struct Queue {
        #[serde(default)]
        pub queue: Vec<Option<Item>>,
    }
}

#[cfg(test)]
mod tests {
    use super::raw::{Paging, Playlist, Row};

    #[test]
    fn accepte_l_ancienne_et_la_nouvelle_forme_des_playlists() {
        for field in ["track", "item"] {
            let json = format!(
                r#"{{"items":[{{"{field}":{{"type":"track","uri":"spotify:track:a","name":"A","artists":[{{"id":null,"name":"X"}}],"duration_ms":5}}}},null,{{"{field}":null}},{{"{field}":{{"type":"track","uri":"spotify:track:x","name":null}}}},{{"added_at":"2026-01-02","{field}":{{"type":"episode","uri":"spotify:episode:e","name":"E","show":{{"id":"s","uri":"u","name":"S"}}}}}}],"total":4,"next":"suite"}}"#
            );
            let page = serde_json::from_str::<Paging<Row>>(&json).unwrap().map(100, Row::track);
            assert_eq!(page.items.len(), 2);
            assert!(page.items[1].is_episode() && page.items[1].artists[0].id.as_deref() == Some("s"));
            assert_eq!(page.items[1].added.as_deref(), Some("2026-01-02"));
            assert_eq!((page.items[0].name.as_str(), page.next, page.total), ("A", Some(105), 4));
        }
    }

    #[test]
    fn choisit_une_image_ni_floue_ni_enorme() {
        let json = r#"{"id":"p","uri":"u","name":"P","owner":{"id":"moi","display_name":null},
            "images":[{"url":"grande","width":640},{"url":"moyenne","width":300},{"url":"petite","width":64}]}"#;
        let card = serde_json::from_str::<Playlist>(json).unwrap().card();
        assert_eq!((card.image.as_deref(), card.detail.as_str()), (Some("moyenne"), "moi"));
        let json = r#"{"id":"p","uri":"u","name":"P","owner":null,"images":null}"#;
        assert_eq!(serde_json::from_str::<Playlist>(json).unwrap().card().image, None);
    }
}
