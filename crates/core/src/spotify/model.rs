//! Ce que l'interface reçoit, et les formes brutes de l'API dont on le tire.
//!
//! En 2026 Spotify a renommé une partie des champs des playlists (`tracks`
//! devient `items`, `track` devient `item`) sans basculer toutes les applications en
//! même temps : les deux noms sont acceptés ici, et nulle part ailleurs.

use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Named {
    pub id: Option<String>,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    pub uri: String,
    pub name: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub image: Option<String>,
    pub duration_ms: u64,
    pub playable: bool,
}

impl Track {
    pub fn artist_names(&self) -> String {
        raw::join(&self.artists)
    }
}

/// Une carte : playlist, album ou artiste.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    pub kind: Kind,
    pub id: String,
    pub uri: String,
    pub name: String,
    pub detail: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Playlist,
    Album,
    Artist,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    pub items: Vec<T>,
    /// Position de la page suivante, `None` à la fin.
    pub next: Option<u32>,
    pub total: u32,
}

#[derive(Debug, Clone)]
pub struct Home {
    pub recent: Vec<Track>,
    pub top_tracks: Vec<Track>,
    pub top_artists: Vec<Card>,
}

#[derive(Debug, Clone)]
pub struct Playlist {
    pub card: Card,
    pub owned: bool,
}

#[derive(Debug, Clone)]
pub struct Album {
    pub card: Card,
    pub artists: Vec<Named>,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone)]
pub struct Artist {
    pub card: Card,
    pub albums: Vec<Card>,
}

#[derive(Debug, Clone)]
pub struct Search {
    pub tracks: Vec<Track>,
    pub artists: Vec<Card>,
    pub albums: Vec<Card>,
    pub playlists: Vec<Card>,
}

pub mod raw {
    use super::{Card, Deserialize, Kind, Named, Track};

    #[derive(Deserialize)]
    pub struct Paging<T> {
        // Spotify glisse des `null` à la place des éléments retirés du catalogue.
        #[serde(default = "Vec::new")]
        pub items: Vec<Option<T>>,
        #[serde(default)]
        pub total: u32,
        pub next: Option<String>,
    }

    impl<T> Paging<T> {
        pub fn map<U>(self, offset: u32, convert: impl FnMut(T) -> Option<U>) -> super::Page<U> {
            let read = u32::try_from(self.items.len()).unwrap_or(0);
            let next = self.next.filter(|_| read > 0).map(|_| offset + read);
            super::Page { items: self.items.into_iter().flatten().filter_map(convert).collect(), next, total: self.total }
        }
    }

    #[derive(Debug, Deserialize)]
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

    #[derive(Deserialize)]
    pub struct SimpleAlbum {
        pub id: Option<String>,
        pub uri: Option<String>,
        pub name: String,
        pub images: Option<Vec<Image>>,
        #[serde(default)]
        pub artists: Vec<Named>,
        #[serde(default)]
        pub release_date: Option<String>,
    }

    pub fn join(artists: &[Named]) -> String {
        artists.iter().map(|artist| artist.name.as_str()).collect::<Vec<_>>().join(", ")
    }

    impl SimpleAlbum {
        pub fn card(self) -> Option<Card> {
            let year = self.release_date.as_deref().and_then(|date| date.get(..4)).unwrap_or_default();
            let artists = join(&self.artists);
            let detail = [artists.as_str(), year].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
            Some(Card { kind: Kind::Album, id: self.id?, uri: self.uri?, name: self.name, detail, image: pick(self.images) })
        }
    }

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
    }

    impl Item {
        /// `None` pour un épisode de podcast ou un titre sans adresse.
        pub fn track(self) -> Option<Track> {
            if self.kind.as_deref().is_some_and(|kind| kind != "track") {
                return None;
            }
            let (album, image) = match self.album {
                Some(album) => (Some(Named { id: album.id, name: album.name }), pick(album.images)),
                None => (None, None),
            };
            Some(Track {
                playable: !self.is_local && self.is_playable.unwrap_or(true),
                uri: self.uri?,
                name: self.name,
                artists: self.artists,
                album,
                image,
                duration_ms: self.duration_ms,
            })
        }
    }

    /// Ligne de playlist, de titres likés ou d'historique.
    #[derive(Deserialize)]
    pub struct Row {
        #[serde(alias = "track")]
        pub item: Option<Item>,
    }

    impl Row {
        pub fn track(self) -> Option<Track> {
            self.item?.track()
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
    }

    impl Playlist {
        pub fn card(self) -> Card {
            let detail = self.owner.map(|owner| owner.display_name.unwrap_or(owner.id)).unwrap_or_default();
            Card { kind: Kind::Playlist, id: self.id, uri: self.uri, name: self.name, detail, image: pick(self.images) }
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
            Card { kind: Kind::Artist, id: self.id, uri: self.uri, name: self.name, detail: "Artiste".to_owned(), image: pick(self.images) }
        }
    }

    #[derive(Deserialize)]
    pub struct Album {
        #[serde(flatten)]
        pub simple: SimpleAlbum,
        pub tracks: Paging<Item>,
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
                r#"{{"items":[{{"{field}":{{"type":"track","uri":"spotify:track:a","name":"A","artists":[{{"id":null,"name":"X"}}],"duration_ms":5}}}},null,{{"{field}":null}},{{"{field}":{{"type":"episode","uri":"e","name":"E"}}}}],"total":4,"next":"suite"}}"#
            );
            let page = serde_json::from_str::<Paging<Row>>(&json).unwrap().map(100, Row::track);
            assert_eq!(page.items.len(), 1);
            assert_eq!((page.items[0].name.as_str(), page.next, page.total), ("A", Some(104), 4));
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
