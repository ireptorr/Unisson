//! Ce que l'API officielle ne donne pas : l'accueil composé pour l'utilisateur, les radios, les
//! artistes proches, la présentation d'un artiste, les crédits d'un titre et les tendances.
//!
//! Deux sources, toujours en lecture :
//!
//! - *dedans* : les pages de l'application de Spotify, par la connexion des Jams, seulement quand
//!   l'utilisateur l'a acceptée. Les demandes viennent de psst (MIT, Jan Pochyla) et de spotifast
//!   (MIT, Carmine Paolino). Leur forme peut changer sans prévenir : rien n'y est tenu pour acquis ;
//! - *dehors* : MusicBrainz, ListenBrainz et Wikipédia, des bases ouvertes. On ne leur dit que le nom
//!   ou l'adresse publique de ce que l'on cherche. Leurs noms se retrouvent ensuite sur Spotify.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::time::Instant;

use crate::spotify::model::{Card, Kind, Named, Track};
use crate::spotify::{Api, Error, Result, plain};
use crate::spotify_jam::{Door, Operation};

const HOME: Operation = Operation {
    name: "homeSection",
    hashes: &[
        "eb3fba2d388cf4fc4d696b1757a58584e9538a3b515ea742e9cc9465807340be",
        "b15801631eddd11480e2ffff75f2e7e68678c3f2fa4e9893829ee6b7dff1ff0b",
    ],
};
const ARTIST: Operation = Operation {
    name: "queryArtistOverview",
    hashes: &[
        "4bc52527bb77a5f8bbb9afe491e9aa725698d29ab73bff58d49169ee29800167",
        "eafb1620d783ece118e72fbfede2b0064483e029d3c1aafafa1c2de0e25a89e7",
    ],
};
const RELATED: Operation =
    Operation { name: "queryArtistRelated", hashes: &["3d031d6cb22a2aa7c8d203d49b49df731f58b1e2799cc38d9876d58771aa66f3"] };
const ALBUM: Operation = Operation {
    name: "getAlbum",
    hashes: &[
        "b9bfabef66ed756e5e13f68a942deb60bd4125ec1f1be8cc42769dc0259b4b10",
        "0b6ce3511e1b02e4a40fa95440f992acbe85080eb308af9194322d708fc1914f",
    ],
};

/// Rangées de l'accueil de Spotify que l'on sait montrer.
const SECTIONS: [(&str, &str); 5] = [
    ("0JQ5DAUnp4wcj0bCb3wh3S", "Conçu pour toi"),
    ("0JQ5DAnM3wGh0gz1MXnu89", "Tes mixes préférés"),
    ("0JQ5DAnM3wGh0gz1MXnu3R", "Radios pour toi"),
    ("0JQ5DAnM3wGh0gz1MXnu3n", "Le meilleur de tes artistes"),
    ("0JQ5DAnM3wGh0gz1MXnu3P", "Podcasts à découvrir"),
];
/// Le DJ parlant de Spotify ne se lit pas comme une playlist.
pub(crate) const TALKING_DJ: &str = "spotify:playlist:37i9dQZF1EYkqdzj48dyYq";

const SHORT: Duration = Duration::from_secs(15 * 60);
const LONG: Duration = Duration::from_secs(12 * 60 * 60);
/// Une réponse où il manque quelque chose se redemande bien plus tôt.
const PARTIAL: Duration = Duration::from_secs(5 * 60);
const TIMEOUT: Duration = Duration::from_secs(12);
/// MusicBrainz n'accepte qu'une demande par seconde.
const PACE: Duration = Duration::from_millis(1100);
/// Artistes proches cherchés sur Spotify : une requête chacun.
const NEAR: usize = 8;
/// Titres d'une radio.
const RADIO: usize = 50;
/// Titres des tendances : une recherche chacun.
pub const TRENDS: usize = 20;
/// Titres lus au plus dans une liste composée par Spotify.
const CONTENTS: usize = 200;
const REMEMBERED: usize = 200;

/// Une rangée de cartes, avec son titre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Section {
    pub title: String,
    pub cards: Vec<Card>,
}

/// Ce que l'on sait d'un artiste en plus de sa carte. Chaque partie peut manquer.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ArtistMore {
    pub about: String,
    /// D'où vient le texte.
    pub source: &'static str,
    pub listeners: Option<u64>,
    pub followers: Option<u64>,
    /// Grande photo en largeur.
    pub banner: Option<String>,
    /// Ses titres les plus écoutés, avec leur nombre d'écoutes.
    pub popular: Vec<(Track, u64)>,
    pub related: Vec<Card>,
    /// Villes où il est le plus écouté.
    pub cities: Vec<(String, u64)>,
    /// Ce que l'artiste a choisi de mettre en avant.
    pub pick: Option<ArtistPick>,
    /// Les playlists de l'artiste.
    pub playlists: Vec<Card>,
    /// Playlists où il se trouve et où on le découvre.
    pub featured: Vec<Card>,
    pub discovered: Vec<Card>,
    pub merch: Vec<Merch>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtistPick {
    pub comment: String,
    pub card: Card,
}

/// Un article de la boutique de l'artiste, vendu hors de Spotify.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Merch {
    pub name: String,
    pub price: String,
    pub url: String,
    pub image: Option<String>,
}

/// « Interprétation », et ceux qui l'ont faite.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Credit {
    pub role: String,
    pub people: Vec<Named>,
}

struct Kept<T>(Mutex<HashMap<String, (Instant, T)>>);

impl<T> Default for Kept<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Kept<T> {
    fn get(&self, key: &str) -> Option<T> {
        let kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        kept.get(key).filter(|(until, _)| *until > Instant::now()).map(|(_, value)| value.clone())
    }

    fn put(&self, key: &str, value: &T, lifetime: Duration) {
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        if kept.len() >= REMEMBERED {
            kept.clear();
        }
        kept.insert(key.to_owned(), (Instant::now() + lifetime, value.clone()));
    }

    fn clear(&self) {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).clear();
    }
}

/// Adresses des bases ouvertes.
#[derive(Debug, Clone)]
pub struct OpenData {
    pub musicbrainz: String,
    pub listenbrainz: String,
    pub wikidata: String,
    pub wikipedia: String,
}

pub struct Discover {
    api: Arc<Api>,
    http: reqwest::Client,
    door: Door,
    open: OpenData,
    inside: AtomicBool,
    outside: AtomicBool,
    pace: tokio::sync::Mutex<Option<Instant>>,
    homes: Kept<Vec<Section>>,
    artists: Kept<ArtistMore>,
    near: Kept<Vec<String>>,
    /// Identifiants MusicBrainz, aussi quand il n'y en a pas : chaque demande coûte une seconde.
    mbids: Kept<Option<String>>,
    trends: Kept<Vec<Track>>,
    cards: Kept<Vec<Card>>,
}

impl Discover {
    pub fn new(api: Arc<Api>, http: reqwest::Client, door: Door, open: OpenData) -> Self {
        Self {
            api,
            http,
            door,
            open,
            inside: AtomicBool::new(false),
            outside: AtomicBool::new(false),
            pace: tokio::sync::Mutex::default(),
            homes: Kept::default(),
            artists: Kept::default(),
            near: Kept::default(),
            mbids: Kept::default(),
            trends: Kept::default(),
            cards: Kept::default(),
        }
    }

    /// Ce que l'utilisateur permet : lire les pages de Spotify, et interroger les bases ouvertes.
    /// Rend vrai si cela change quelque chose.
    pub fn allow(&self, inside: bool, outside: bool) -> bool {
        let before = (self.inside.swap(inside, Ordering::Relaxed), self.outside.swap(outside, Ordering::Relaxed));
        let changed = before != (inside, outside);
        if changed {
            // Une réponse gardée pourrait venir d'une source que l'on vient de fermer.
            self.artists.clear();
        }
        changed
    }

    pub fn allow_outside(&self, outside: bool) -> bool {
        self.allow(self.inside(), outside)
    }

    /// Au changement de compte, rien de l'ancien ne doit rester.
    pub fn forget_everything(&self) {
        self.homes.clear();
        self.artists.clear();
    }

    /// Une page de l'application de Spotify, si l'utilisateur en a permis la lecture.
    pub(crate) async fn page(&self, operation: Operation, variables: Value) -> Result<Value> {
        self.door()?.page(operation, variables).await
    }

    pub(crate) fn door(&self) -> Result<Door> {
        if self.inside() { Ok(self.door.clone()) } else { Err(Error::LoggedOut) }
    }

    pub(crate) fn http(&self) -> &reqwest::Client {
        &self.http
    }

    pub(crate) fn api(&self) -> &Api {
        &self.api
    }

    pub(crate) fn inside(&self) -> bool {
        self.inside.load(Ordering::Relaxed)
    }

    fn outside(&self) -> bool {
        self.outside.load(Ordering::Relaxed)
    }

    // --- Accueil -------------------------------------------------------------

    /// Les rangées que Spotify compose pour ce compte. Vide sans la connexion des Jams.
    pub async fn home(&self) -> Result<Vec<Section>> {
        if !self.inside() {
            return Ok(Vec::new());
        }
        if let Some(home) = self.homes.get("accueil") {
            return Ok(home);
        }
        let (country, token) = self.door.clone().place().await?;
        let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "Europe/Paris".to_owned());
        let mut sections = Vec::new();
        let mut last = None;
        let rows = SECTIONS.map(|(id, _)| {
            let variables = json!({
                "uri": format!("spotify:section:{id}"), "country": country, "timeZone": zone, "sp_t": token,
                "sectionItemsLimit": 20, "sectionItemsOffset": 0, "homeEndUserIntegration": "INTEGRATION_WEB_PLAYER",
                "includeHomeChapterVideoCards": false, "includeEpisodeContentRatingsV2": false,
            });
            let mut door = self.door.clone();
            async move { door.page(HOME, variables).await }
        });
        // Toutes ensemble : l'accueil s'affiche cinq fois plus tôt.
        for ((_, title), read) in SECTIONS.into_iter().zip(futures_util::future::join_all(rows).await) {
            match read {
                Ok(page) => {
                    let cards = section_cards(&page);
                    if !cards.is_empty() {
                        sections.push(Section { title: title.to_owned(), cards });
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, title, "rangée de l'accueil non lue");
                    last = Some(error);
                }
            }
        }
        tracing::info!(count = sections.len(), "accueil de Spotify lu");
        match last {
            Some(error) if sections.is_empty() => Err(error),
            missing => {
                self.homes.put("accueil", &sections, if missing.is_some() { PARTIAL } else { SHORT });
                Ok(sections)
            }
        }
    }

    // --- Artiste -------------------------------------------------------------

    pub async fn artist(&self, id: &str) -> Result<ArtistMore> {
        if let Some(more) = self.artists.get(id) {
            return Ok(more);
        }
        let mut more = ArtistMore::default();
        let mut whole = true;
        if self.inside() {
            match self.artist_inside(id).await {
                Ok(found) => more = found,
                Err(error) => {
                    whole = false;
                    tracing::warn!(%error, "page d'artiste de Spotify non lue");
                }
            }
        }
        if self.outside() {
            if more.related.is_empty() {
                match self.near_cards(id).await {
                    Ok((cards, all)) => {
                        whole &= all;
                        more.related = cards;
                    }
                    Err(_) => whole = false,
                }
            }
            if more.about.is_empty() {
                match self.about(id).await {
                    Ok(Some(about)) => {
                        more.about = about;
                        more.source = "Wikipédia";
                    }
                    Ok(None) => {}
                    Err(error) => whole &= matches!(error, Error::NotFound),
                }
            }
        }
        self.artists.put(id, &more, if whole { LONG } else { PARTIAL });
        Ok(more)
    }

    async fn artist_inside(&self, id: &str) -> Result<ArtistMore> {
        let mut door = self.door.clone();
        let uri = format!("spotify:artist:{id}");
        let page = door
            .page(
                ARTIST,
                json!({ "uri": uri, "locale": "", "includePrerelease": true, "preReleaseV2": false, "includeMusicVideoPreviews": false }),
            )
            .await?;
        let artist = page.pointer("/data/artistUnion").ok_or(Error::Unexpected(200))?;
        let counts = plays(artist.pointer("/discography/topTracks").unwrap_or(&Value::Null));
        let ids: Vec<String> = counts.iter().filter_map(|(uri, _)| Some(uri.strip_prefix("spotify:track:")?.to_owned())).collect();
        let tracks = if ids.is_empty() { Vec::new() } else { self.api.tracks(&ids).await.unwrap_or_default() };
        let count: HashMap<&str, u64> = counts.iter().map(|(uri, count)| (uri.as_str(), *count)).collect();
        let mut related = artist_cards(artist.pointer("/relatedContent/relatedArtists/items"));
        if related.is_empty()
            && let Ok(page) = door.page(RELATED, json!({ "uri": uri })).await
        {
            related = artist_cards(page.pointer("/data/artistUnion/relatedContent/relatedArtists/items"));
        }
        let banner = ["/headerImage/data/sources", "/visuals/headerImage/sources"].iter().find_map(|path| largest(artist.pointer(path)?));
        Ok(ArtistMore {
            about: artist.pointer("/profile/biography/text").and_then(Value::as_str).map(plain).unwrap_or_default(),
            source: "Spotify",
            listeners: artist.pointer("/stats/monthlyListeners").and_then(number),
            followers: artist.pointer("/stats/followers").and_then(number),
            banner,
            popular: tracks
                .into_iter()
                .map(|track| (count.get(track.uri.as_str()).copied().unwrap_or(0), track))
                .map(|(n, t)| (t, n))
                .collect(),
            related,
            cities: list(artist.pointer("/stats/topCities/items"))
                .filter_map(|city| Some((city.get("city")?.as_str()?.to_owned(), number(city.get("numberOfListeners")?)?)))
                .collect(),
            pick: pick(artist.pointer("/profile/pinnedItem")),
            playlists: data_cards(artist.pointer("/profile/playlistsV2/items")),
            featured: data_cards(artist.pointer("/relatedContent/featuringV2/items")),
            discovered: data_cards(artist.pointer("/relatedContent/discoveredOnV2/items")),
            merch: list(artist.pointer("/goods/merch/items")).filter_map(merch).collect(),
        })
    }

    /// Nombre d'écoutes de chaque titre d'un album. Vide sans la connexion des Jams.
    pub async fn album_plays(&self, id: &str) -> Result<HashMap<String, u64>> {
        if !self.inside() {
            return Ok(HashMap::new());
        }
        let variables = json!({ "uri": format!("spotify:album:{id}"), "locale": "", "offset": 0, "limit": 300 });
        let page = self.door.clone().page(ALBUM, variables).await?;
        Ok(plays(page.pointer("/data/albumUnion/tracksV2").unwrap_or(&Value::Null)).into_iter().collect())
    }

    /// Noms des artistes que les mêmes gens écoutent.
    async fn near(&self, id: &str) -> Result<Vec<String>> {
        if let Some(near) = self.near.get(id) {
            return Ok(near);
        }
        #[derive(Deserialize)]
        struct Recording {
            #[serde(default)]
            similar_artist_mbid: String,
            #[serde(default)]
            similar_artist_name: String,
        }
        let Some(mbid) = self.mbid(id).await? else { return Ok(Vec::new()) };
        let url = format!(
            "{}/1/lb-radio/artist/{mbid}?mode=easy&max_similar_artists=16&max_recordings_per_artist=1&pop_begin=0&pop_end=100",
            self.open.listenbrainz
        );
        let found: HashMap<String, Vec<Recording>> = self.ask(&url).await?;
        let mut seen = HashSet::new();
        let mut names: Vec<String> = found
            .into_values()
            .flatten()
            .filter(|recording| recording.similar_artist_mbid != mbid && !recording.similar_artist_name.is_empty())
            .map(|recording| recording.similar_artist_name)
            .filter(|name| seen.insert(name.to_lowercase()))
            .collect();
        // Rendu sans ordre : le même doit revenir à chaque fois.
        names.sort_by_key(|name| name.to_lowercase());
        crate::random::shuffle(&mut names);
        self.near.put(id, &names, LONG);
        Ok(names)
    }

    async fn near_cards(&self, id: &str) -> Result<(Vec<Card>, bool)> {
        let names = self.near(id).await?;
        Ok(self.find_artists(&names, NEAR).await)
    }

    /// Les artistes de ces noms, sur Spotify, et si tous ont pu être cherchés.
    async fn find_artists(&self, names: &[String], most: usize) -> (Vec<Card>, bool) {
        let mut cards = Vec::new();
        let mut whole = true;
        for name in names.iter().take(most) {
            match self.api.search_cards(name, Kind::Artist, 0).await {
                Ok(page) => {
                    let wanted = name.to_lowercase();
                    cards.extend(page.items.into_iter().find(|card| card.name.to_lowercase() == wanted));
                }
                Err(Error::RateLimited(_)) => {
                    whole = false;
                    break;
                }
                Err(_) => whole = false,
            }
        }
        (cards, whole)
    }

    // --- Radio ---------------------------------------------------------------

    /// Des titres qui vont avec celui-ci, cet album, cet artiste ou cette playlist.
    /// `artist` sert de repli quand Spotify ne compose pas la radio lui-même.
    pub async fn radio(&self, uri: &str, artist: Option<&Named>) -> Result<Vec<Track>> {
        if self.inside() {
            let station = format!("spotify:station:{}", uri.trim_start_matches("spotify:"));
            match self.first_contents(&station, RADIO).await {
                Ok(tracks) if !tracks.is_empty() => return Ok(tracks),
                Ok(_) => {}
                Err(error) => tracing::warn!(%error, "radio de Spotify non lue"),
            }
        }
        let Some(artist) = self.singer(uri, artist).await else { return Ok(Vec::new()) };
        let mut names = vec![artist.name.clone()];
        if self.outside()
            && let Some(id) = &artist.id
        {
            names.extend(self.near(id).await.unwrap_or_default().into_iter().take(6));
        }
        let mut lists = Vec::new();
        for name in &names {
            match self.api.search_tracks(&format!("artist:\"{}\"", name.replace('"', "")), 0).await {
                Ok(page) => {
                    let wanted = name.to_lowercase();
                    let mut tracks = page.items;
                    tracks.retain(|track| track.playable && track.artists.iter().any(|artist| artist.name.to_lowercase() == wanted));
                    crate::random::shuffle(&mut tracks);
                    lists.push(tracks.into_iter());
                }
                Err(Error::RateLimited(seconds)) if lists.is_empty() => return Err(Error::RateLimited(seconds)),
                Err(_) => break,
            }
        }
        // Un titre de chacun à tour de rôle : jamais deux fois le même artiste de suite.
        let mut tracks = Vec::new();
        let mut seen = HashSet::from([uri.to_owned()]);
        loop {
            let round: Vec<Track> = lists.iter_mut().filter_map(Iterator::next).collect();
            if round.is_empty() || tracks.len() >= RADIO {
                return Ok(tracks);
            }
            tracks.extend(round.into_iter().filter(|track| seen.insert(track.uri.clone())));
        }
    }

    /// L'artiste d'où part une radio : celui que l'on connaît déjà, sinon celui de l'album, ou le plus présent de la playlist.
    async fn singer(&self, uri: &str, known: Option<&Named>) -> Option<Named> {
        if let Some(known) = known.filter(|known| known.id.is_some()) {
            return Some(known.clone());
        }
        let mut parts = uri.split(':').skip(1);
        let (kind, id) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
        let found = match kind {
            "track" => self.api.track(id).await.ok()?.artists.into_iter().next(),
            "album" => self.api.album(id).await.ok()?.artists.into_iter().next(),
            "playlist" => most_present(&self.api.playlist_tracks(id, 0).await.ok()?.items),
            _ => None,
        };
        found.or_else(|| known.cloned())
    }

    /// Titres d'une liste que l'API officielle refuse de montrer, comme les mixes de Spotify.
    pub async fn contents(&self, uri: &str) -> Result<Vec<Track>> {
        self.first_contents(uri, CONTENTS).await
    }

    /// Les premiers seulement : chaque titre compte dans le quota.
    async fn first_contents(&self, uri: &str, most: usize) -> Result<Vec<Track>> {
        if !self.inside() || !uri.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b':') {
            return Err(Error::Forbidden);
        }
        let context: Value = self.door.clone().get(&format!("/context-resolve/v1/{uri}")).await?;
        let mut seen = HashSet::new();
        let ids: Vec<String> = list(context.get("pages"))
            .flat_map(|page| list(page.get("tracks")))
            .filter_map(|track| Some(track.get("uri")?.as_str()?.strip_prefix("spotify:track:")?.to_owned()))
            .filter(|id| seen.insert(id.clone()))
            .take(most)
            .collect();
        self.api.tracks(&ids).await
    }

    // --- Tendances -----------------------------------------------------------

    /// Les titres les plus écoutés de la semaine par ceux qui partagent leurs écoutes sur ListenBrainz.
    /// Chacun coûte une recherche : `most` les limite à ce qui sera montré.
    pub async fn trends(&self, most: usize) -> Result<Vec<Track>> {
        if !self.outside() {
            return Ok(Vec::new());
        }
        if let Some(trends) = self.trends.get(&most.to_string()) {
            return Ok(trends);
        }
        #[derive(Deserialize)]
        struct Row {
            artist_name: String,
            track_name: String,
        }
        #[derive(Deserialize)]
        struct Payload {
            recordings: Vec<Row>,
        }
        #[derive(Deserialize)]
        struct Answer {
            payload: Payload,
        }
        let url = format!("{}/1/stats/sitewide/recordings?range=week&count={most}", self.open.listenbrainz);
        let rows = self.ask::<Answer>(&url).await?.payload.recordings;
        let mut tracks: Vec<Track> = Vec::new();
        let mut whole = true;
        for row in rows {
            let text = format!("{} {}", row.track_name, row.artist_name);
            match self.api.search_tracks(&text, 0).await {
                Ok(page) => {
                    let first = page.items.into_iter().next().filter(|track| tracks.iter().all(|known| known.uri != track.uri));
                    tracks.extend(first);
                }
                Err(Error::RateLimited(_)) if !tracks.is_empty() => {
                    whole = false;
                    break;
                }
                Err(error @ Error::RateLimited(_)) => return Err(error),
                Err(_) => whole = false,
            }
        }
        self.trends.put(&most.to_string(), &tracks, if whole { LONG } else { PARTIAL });
        Ok(tracks)
    }

    /// Les artistes les plus écoutés de la semaine, d'après la même base.
    pub async fn trending_artists(&self) -> Result<Vec<Card>> {
        if !self.outside() {
            return Ok(Vec::new());
        }
        if let Some(cards) = self.cards.get("artistes") {
            return Ok(cards);
        }
        let url = format!("{}/1/stats/sitewide/artists?range=week&count=10", self.open.listenbrainz);
        let answer: Value = self.ask(&url).await?;
        let names: Vec<String> =
            list(answer.pointer("/payload/artists")).filter_map(|artist| Some(artist.get("artist_name")?.as_str()?.to_owned())).collect();
        let (cards, whole) = self.find_artists(&names, 10).await;
        self.cards.put("artistes", &cards, if whole { LONG } else { PARTIAL });
        Ok(cards)
    }

    // --- Crédits -------------------------------------------------------------

    pub async fn credits(&self, track: &Track) -> Result<Vec<Credit>> {
        if self.inside() {
            match self.door.clone().get::<Value>(&format!("/track-credits-view/v0/experimental/{}/credits", track.id())).await {
                Ok(answer) => {
                    let credits = inside_credits(&answer);
                    if !credits.is_empty() {
                        return Ok(credits);
                    }
                }
                Err(error) => tracing::warn!(%error, "crédits de Spotify non lus"),
            }
        }
        if !self.outside() {
            return Ok(Vec::new());
        }
        let Some(isrc) = self.api.isrc(track.id()).await?.filter(|isrc| isrc.bytes().all(|byte| byte.is_ascii_alphanumeric())) else {
            return Ok(Vec::new());
        };
        let found: Value = self.musicbrainz(&format!("/ws/2/recording?query=isrc:{isrc}&limit=1&fmt=json")).await?;
        let Some(recording) = found.pointer("/recordings/0/id").and_then(Value::as_str) else { return Ok(Vec::new()) };
        let path = format!("/ws/2/recording/{recording}?inc=artist-rels+work-rels+work-level-rels&fmt=json");
        Ok(open_credits(&self.musicbrainz(&path).await?))
    }

    // --- Bases ouvertes ------------------------------------------------------

    /// Identifiant MusicBrainz de cet artiste de Spotify.
    async fn mbid(&self, id: &str) -> Result<Option<String>> {
        if let Some(mbid) = self.mbids.get(id) {
            return Ok(mbid);
        }
        let path = format!("/ws/2/url?resource=https://open.spotify.com/artist/{id}&inc=artist-rels&fmt=json");
        let mbid = match self.musicbrainz(&path).await {
            Ok(answer) => list(answer.get("relations")).find_map(|relation| Some(relation.pointer("/artist/id")?.as_str()?.to_owned())),
            Err(Error::NotFound) => None,
            Err(error) => return Err(error),
        };
        self.mbids.put(id, &mbid, LONG);
        Ok(mbid)
    }

    /// Premiers paragraphes de Wikipédia, en français.
    async fn about(&self, id: &str) -> Result<Option<String>> {
        let Some(mbid) = self.mbid(id).await? else { return Ok(None) };
        let artist = self.musicbrainz(&format!("/ws/2/artist/{mbid}?inc=url-rels&fmt=json")).await?;
        let entity = list(artist.get("relations"))
            .filter(|relation| relation.get("type").and_then(Value::as_str) == Some("wikidata"))
            .find_map(|relation| Some(relation.pointer("/url/resource")?.as_str()?.rsplit('/').next()?.to_owned()));
        let Some(entity) = entity else { return Ok(None) };
        let url =
            format!("{}/w/api.php?action=wbgetentities&ids={entity}&props=sitelinks&sitefilter=frwiki&format=json", self.open.wikidata);
        let answer: Value = self.ask(&url).await?;
        let Some(title) = answer.pointer(&format!("/entities/{entity}/sitelinks/frwiki/title")).and_then(Value::as_str) else {
            return Ok(None);
        };
        let mut url = url::Url::parse(&self.open.wikipedia).map_err(|_| Error::NotFound)?;
        url.path_segments_mut().map_err(|()| Error::NotFound)?.extend(["api", "rest_v1", "page", "summary", title]);
        let page: Value = self.ask(url.as_str()).await?;
        Ok(page.get("extract").and_then(Value::as_str).map(str::to_owned))
    }

    async fn musicbrainz(&self, path: &str) -> Result<Value> {
        // Tenu pendant l'attente : les demandes suivantes font la queue derrière.
        let mut last = self.pace.lock().await;
        let url = format!("{}{path}", self.open.musicbrainz);
        for attempt in 0..2 {
            if let Some(last) = *last
                && self.open.musicbrainz.starts_with("https://")
            {
                tokio::time::sleep_until(last + PACE).await;
            }
            let answer = self.ask(&url).await;
            *last = Some(Instant::now());
            match answer {
                Err(Error::Unexpected(503)) if attempt == 0 => {}
                answer => return answer,
            }
        }
        Err(Error::Unexpected(503))
    }

    async fn ask<T: DeserializeOwned>(&self, url: &str) -> Result<T> {
        let response = self.http.get(url).timeout(TIMEOUT).send().await?;
        match response.status().as_u16() {
            200 => Ok(response.json().await?),
            404 => Err(Error::NotFound),
            status => {
                tracing::warn!(status, host = response.url().host_str(), "base ouverte indisponible");
                Err(Error::Unexpected(status))
            }
        }
    }
}

// --- Lecture des réponses ----------------------------------------------------

/// L'artiste principal du plus grand nombre de ces titres.
fn most_present(tracks: &[Track]) -> Option<Named> {
    let mut counts: HashMap<&str, (usize, &Named)> = HashMap::new();
    for artist in tracks.iter().filter_map(|track| track.artists.first()).filter(|artist| artist.id.is_some()) {
        counts.entry(&artist.name).or_insert((0, artist)).0 += 1;
    }
    // À égalité, toujours le même.
    counts.into_values().max_by(|a, b| a.0.cmp(&b.0).then_with(|| b.1.name.cmp(&a.1.name))).map(|(_, artist)| artist.clone())
}

pub(crate) fn list(value: Option<&Value>) -> impl Iterator<Item = &Value> {
    value.and_then(Value::as_array).into_iter().flatten()
}

/// Spotify écrit ses grands nombres comme du texte.
pub(crate) fn number(value: &Value) -> Option<u64> {
    value.as_u64().or_else(|| value.as_str()?.parse().ok())
}

pub(crate) fn largest(sources: &Value) -> Option<String> {
    let width = |source: &Value| source.get("width").or_else(|| source.get("maxWidth")).and_then(number).unwrap_or(0);
    let best = list(Some(sources)).max_by_key(|source| width(source))?;
    image_url(best)
}

fn image_url(source: &Value) -> Option<String> {
    source.get("url")?.as_str().filter(|url| url.starts_with("https://") || url.starts_with("http://127.0.0.1:")).map(str::to_owned)
}

/// Une image d'environ 300 points, sinon la première.
pub(crate) fn image(sources: Option<&Value>) -> Option<String> {
    let width = |source: &&Value| source.get("width").and_then(number).unwrap_or(0);
    let fitting = list(sources).filter(|source| width(source) >= 300).min_by_key(width);
    image_url(fitting.or_else(|| list(sources).next())?)
}

fn card(uri: &str, name: &str, detail: String, image: Option<String>) -> Option<Card> {
    let mut parts = uri.strip_prefix("spotify:")?.split(':');
    let (kind, id) = (parts.next()?, parts.next()?);
    let kind = match kind {
        "playlist" => Kind::Playlist,
        "album" => Kind::Album,
        "artist" => Kind::Artist,
        "show" => Kind::Show,
        _ => return None,
    };
    if !id.bytes().all(|byte| byte.is_ascii_alphanumeric()) || uri == TALKING_DJ {
        return None;
    }
    Some(Card { kind, id: id.to_owned(), uri: uri.to_owned(), name: name.to_owned(), detail, image, date: String::new() })
}

fn section_cards(page: &Value) -> Vec<Card> {
    let mut seen = HashSet::new();
    let items = list(page.pointer("/data/homeSections/sections")).flat_map(|section| list(section.pointer("/sectionItems/items")));
    items.filter_map(|item| data_card(item.pointer("/content/data")?)).filter(|card| seen.insert(card.uri.clone())).collect()
}

fn data_cards(items: Option<&Value>) -> Vec<Card> {
    list(items).filter_map(|item| data_card(item.get("data")?)).collect()
}

/// Une carte telle que les pages de Spotify les décrivent presque toutes.
fn data_card(data: &Value) -> Option<Card> {
    let uri = data.get("uri")?.as_str()?;
    let name = data.get("name").or_else(|| data.pointer("/profile/name"))?.as_str()?;
    let artists = || {
        list(data.pointer("/artists/items")).filter_map(|artist| artist.pointer("/profile/name")?.as_str()).collect::<Vec<_>>().join(", ")
    };
    let (detail, image) = match data.get("__typename").and_then(Value::as_str)? {
        "Playlist" => {
            let about = data.get("description").and_then(Value::as_str).map(plain).filter(|text| !text.is_empty());
            let owner = || data.pointer("/ownerV2/data/name").and_then(Value::as_str).unwrap_or("Spotify").to_owned();
            (about.unwrap_or_else(owner), image(data.pointer("/images/items/0/sources")))
        }
        "Album" => (artists(), image(data.pointer("/coverArt/sources"))),
        "Artist" => ("Artiste".to_owned(), image(data.pointer("/visuals/avatarImage/sources"))),
        "Podcast" => {
            let by = data.pointer("/publisher/name").and_then(Value::as_str).unwrap_or("Podcast");
            (by.to_owned(), image(data.pointer("/coverArt/sources")))
        }
        _ => return None,
    };
    card(uri, name, detail, image)
}

fn pick(item: Option<&Value>) -> Option<ArtistPick> {
    let item = item?;
    let card = data_card(item.pointer("/itemV2/data").or_else(|| item.get("item"))?)?;
    Some(ArtistPick { comment: item.get("comment").and_then(Value::as_str).map(plain).unwrap_or_default(), card })
}

/// La boutique est ailleurs : seule une adresse chiffrée s'ouvre dans le navigateur.
fn merch(item: &Value) -> Option<Merch> {
    let words = |name: &str| item.get(name).and_then(Value::as_str).map(plain).unwrap_or_default();
    let url = item.get("url")?.as_str().filter(|url| url.starts_with("https://"))?.to_owned();
    Some(Merch { name: words("nameV2"), price: words("price"), url, image: image(item.pointer("/image/sources")) }).map(|mut merch| {
        if merch.name.is_empty() {
            merch.name = words("name");
        }
        merch
    })
}

fn artist_cards(items: Option<&Value>) -> Vec<Card> {
    list(items)
        .filter_map(|artist| {
            let name = artist.pointer("/profile/name")?.as_str().filter(|name| !name.is_empty())?;
            let picture = image(artist.pointer("/visuals/avatarImage/sources"));
            card(artist.get("uri")?.as_str()?, name, "Artiste".to_owned(), picture)
        })
        .collect()
}

/// Titres d'une page de Spotify et leur nombre d'écoutes, dans l'ordre.
fn plays(page: &Value) -> Vec<(String, u64)> {
    list(page.get("items"))
        .filter_map(|item| {
            let track = item.get("track")?;
            let uri = track.get("uri")?.as_str().filter(|uri| uri.starts_with("spotify:track:"))?;
            Some((uri.to_owned(), track.get("playcount").and_then(number).unwrap_or(0)))
        })
        .collect()
}

/// Les rôles arrivent en anglais des deux côtés.
fn role(name: &str) -> String {
    let french = match name.to_lowercase().as_str() {
        "performers" | "performer" | "vocal" => "Interprétation",
        "writers" | "writer" => "Écriture",
        "composer" => "Composition",
        "lyricist" => "Paroles",
        "producers" | "producer" => "Production",
        "instrument" => "Instruments",
        "arranger" => "Arrangements",
        "mix" | "mixer" => "Mixage",
        "engineer" | "recording" | "sound" => "Prise de son",
        "mastering" => "Mastering",
        "remixer" => "Remix",
        "conductor" => "Direction",
        "publishing" | "phonographic copyright" | "copyright" => return String::new(),
        other => {
            let mut letters = other.chars();
            return letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default();
        }
    };
    french.to_owned()
}

/// Réunit les mêmes rôles, sans doublon.
fn gather(found: impl IntoIterator<Item = (String, Named)>) -> Vec<Credit> {
    let mut credits: Vec<Credit> = Vec::new();
    for (role, person) in found {
        if role.is_empty() {
            continue;
        }
        let index = credits.iter().position(|credit| credit.role == role).unwrap_or_else(|| {
            credits.push(Credit { role, people: Vec::new() });
            credits.len() - 1
        });
        if !credits[index].people.iter().any(|known| known.name == person.name) {
            credits[index].people.push(person);
        }
    }
    credits
}

fn inside_credits(answer: &Value) -> Vec<Credit> {
    gather(list(answer.get("roleCredits")).flat_map(|credit| {
        let title = role(credit.get("roleTitle").and_then(Value::as_str).unwrap_or_default());
        list(credit.get("artists")).filter_map(move |artist| {
            let id = artist.get("uri").and_then(Value::as_str).and_then(|uri| uri.strip_prefix("spotify:artist:")).map(str::to_owned);
            Some((title.clone(), Named { id, name: artist.get("name")?.as_str()?.to_owned() }))
        })
    }))
}

fn open_credits(recording: &Value) -> Vec<Credit> {
    let people = |relations: Option<&Value>| {
        list(relations)
            .filter_map(|relation| {
                let name = relation.pointer("/artist/name")?.as_str()?.to_owned();
                Some((role(relation.get("type")?.as_str()?), Named { id: None, name }))
            })
            .collect::<Vec<_>>()
    };
    let works = list(recording.get("relations")).flat_map(|relation| people(relation.pointer("/work/relations"))).collect::<Vec<_>>();
    gather(people(recording.get("relations")).into_iter().chain(works))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_les_rangees_de_l_accueil_sans_se_fier_a_leur_forme() {
        let page = json!({ "data": { "homeSections": { "sections": [{ "sectionItems": { "items": [
            { "content": { "data": { "__typename": "Playlist", "uri": "spotify:playlist:abc", "name": "Mix du matin",
                "description": "Avec <a href=\"x\">Oda</a> &amp; Noor", "images": { "items": [{ "sources": [{ "url": "https://i/1", "width": 300 }] }] } } } },
            { "content": { "data": { "__typename": "Artist", "uri": "spotify:artist:def", "profile": { "name": "Oda" } } } },
            { "content": { "data": { "__typename": "Playlist", "uri": TALKING_DJ, "name": "DJ" } } },
            { "content": { "data": { "__typename": "NotFound" } } },
            { "content": null },
        ] } }] } } });
        let cards = section_cards(&page);
        let read: Vec<_> = cards.iter().map(|card| (card.kind, card.name.as_str(), card.detail.as_str())).collect();
        assert_eq!(read, [(Kind::Playlist, "Mix du matin", "Avec Oda & Noor"), (Kind::Artist, "Oda", "Artiste")]);
        assert_eq!(cards[0].image.as_deref(), Some("https://i/1"));
        assert!(section_cards(&json!({ "data": null })).is_empty());
    }

    #[test]
    fn compte_les_ecoutes_ecrites_en_texte_ou_en_nombre() {
        let page = json!({ "items": [
            { "track": { "uri": "spotify:track:a", "playcount": "10808862" } }, { "track": { "uri": "spotify:track:b", "playcount": 7 } },
            { "track": { "uri": "spotify:episode:c", "playcount": "3" } }, { "uid": "rien" },
        ] });
        assert_eq!(plays(&page), [("spotify:track:a".to_owned(), 10_808_862), ("spotify:track:b".to_owned(), 7)]);
    }

    #[test]
    fn reunit_les_credits_des_deux_sources() {
        let inside = json!({ "roleCredits": [
            { "roleTitle": "Performers", "artists": [{ "uri": "spotify:artist:a", "name": "Oda" }] },
            { "roleTitle": "Writers", "artists": [{ "name": "Noor" }, { "name": "Noor" }] },
        ] });
        let credits = inside_credits(&inside);
        assert_eq!(credits[0], Credit { role: "Interprétation".into(), people: vec![Named { id: Some("a".into()), name: "Oda".into() }] });
        assert_eq!((credits[1].role.as_str(), credits[1].people.len()), ("Écriture", 1));
        let open = json!({ "relations": [
            { "type": "producer", "artist": { "name": "Marius" } }, { "type": "phonographic copyright", "artist": { "name": "Label" } },
            { "type": "performance", "work": { "relations": [{ "type": "composer", "artist": { "name": "Lise" } }] } },
        ] });
        let roles: Vec<_> = open_credits(&open).into_iter().map(|credit| credit.role).collect();
        assert_eq!(roles, ["Production", "Composition"]);
    }
}
