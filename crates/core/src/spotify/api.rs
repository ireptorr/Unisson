//! Appels à l'API Web. Chaque méthode rend un modèle réduit ; ni l'interface
//! ni le reste du cœur ne voient les réponses brutes.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use base64::Engine as _;
use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::cache::{self, Cache};
use super::model::{
    Album, Card, Device, Episode, Group, Home, Kind, Me, Page, Period, Playback, Playlist, PlaylistEdit, Search, Show, Track, raw,
};
use super::pause::{self, Pauses};
use super::{Auth, Error, Result};
use crate::files::Files;

const MINUTE: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(60 * 60);
const DAY: Duration = Duration::from_secs(24 * 60 * 60);
/// Les écoutes récentes. Lancer un titre ici les fait relire sans attendre.
const RECENT: Duration = Duration::from_secs(5 * 60);
/// Ce que l'utilisateur change ici se relit aussitôt ; ce délai ne joue que pour ce qui change ailleurs.
const LIBRARY: Duration = Duration::from_secs(30 * 60);
/// Un album ou un titre ne change presque jamais.
const CATALOG: Duration = Duration::from_secs(3 * 24 * 60 * 60);
/// Spotify recalcule les habitudes une fois par jour environ.
const HABITS: Duration = Duration::from_secs(12 * 60 * 60);
const FOUND: Duration = DAY;
/// Une sortie peut attendre un jour ; la liste coûte une requête par artiste.
const RELEASES: Duration = DAY;
const PAGE: u32 = 50;
/// Maximum accordé à la recherche et aux albums d'un artiste depuis 2026.
const SHORT_PAGE: u32 = 10;
const SEARCH_END: u32 = 1000;
const SEARCH_CHARS: usize = 250;
const LIBRARY_BATCH: usize = 40;
const PLAYLIST_BATCH: usize = 100;
/// Un refus plus court que cela est attendu, un plus long est rendu à l'interface.
const PATIENCE: u64 = 3;
const DEFAULT_WAIT: u64 = 30;
/// Ce que dit Spotify quand c'est un quota qui est épuisé, et pas une rafale.
const QUOTA: &str = "QUOTA_EXCEEDED";
/// Le quota de développement est serré : pas de rafale.
const PARALLEL: usize = 4;
/// Artistes suivis lus au plus, par pages de cinquante.
const FOLLOWED_PAGES: usize = 6;
/// Podcasts dont on regarde les derniers épisodes, et combien pour chacun : une requête chacun.
const PODCASTS: usize = 6;
const FRESH: &str = "5";
/// Au-delà, un épisode n'est plus une nouveauté.
const FRESH_DAYS: i64 = 21;
/// Titres lus d'un coup.
const SEVERAL: usize = 50;
/// Artistes dont on regarde les sorties récentes : une requête chacun.
const RELEASE_ARTISTS: usize = 24;

/// Adresse des titres likés dans Unisson. Celle que Spotify attend porte le nom du compte.
pub const LIKED: &str = "spotify:collection:tracks";

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Play {
    /// Playlist, album ou artiste à dérouler.
    pub context: Option<String>,
    /// Sans contexte, ou si Spotify refuse de le dérouler.
    pub uris: Vec<String>,
    /// Titre du contexte par lequel commencer.
    pub start: Option<String>,
    pub position_ms: u64,
    /// Mélange la suite une fois la lecture lancée.
    pub shuffled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepeatMode {
    Off,
    Context,
    Track,
}

impl RepeatMode {
    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::Context,
            Self::Context => Self::Track,
            Self::Track => Self::Off,
        }
    }

    fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Context => "context",
            Self::Track => "track",
        }
    }
}

pub struct Api {
    http: reqwest::Client,
    auth: Arc<Auth>,
    base: String,
    cache: Cache,
    pauses: Pauses,
    /// Demandes parties depuis le lancement, par groupe : le journal les donne quand Spotify en refuse une.
    sent: Mutex<BTreeMap<&'static str, u32>>,
    /// Une même lecture demandée de plusieurs endroits à la fois ne part qu'une fois.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    slots: Semaphore,
    /// Les fichiers de cet ordinateur, que des playlists peuvent contenir.
    files: Arc<Files>,
}

type Query<'a> = &'a [(&'a str, &'a str)];

#[derive(Clone, Copy)]
enum Body<'a> {
    Empty,
    Json(&'a Value),
    /// Image JPEG, déjà en base 64.
    Jpeg(&'a str),
}

/// Sous quel nom se garde le cœur de cet élément.
fn heart(uri: &str) -> String {
    format!("/v1/me/library/contains&uri={uri}")
}

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn checked(id: &str) -> Result<&str> {
    if is_id(id) { Ok(id) } else { Err(Error::NotFound) }
}

impl Api {
    pub fn new(http: reqwest::Client, auth: Arc<Auth>, base: String, files: Arc<Files>, data: &Path) -> Self {
        Self {
            files,
            http,
            auth,
            base,
            cache: Cache::load(data.join(cache::FILE)),
            pauses: Pauses::load(data),
            sent: Mutex::default(),
            turns: Mutex::default(),
            slots: Semaphore::new(PARALLEL),
        }
    }

    /// Met sur le disque ce que Spotify a répondu.
    pub fn keep(&self) {
        self.cache.save();
    }

    /// Temps qu'il reste avant que Spotify réponde de nouveau à tout.
    pub fn pause(&self) -> Option<Duration> {
        self.pauses.longest()
    }

    /// Au changement de compte, rien de l'ancien ne doit rester. Les pauses, si : elles visent l'application.
    pub fn forget_everything(&self) {
        self.cache.clear();
    }

    async fn send(&self, method: Method, path: &str, query: Query<'_>, body: Body<'_>) -> Result<Vec<u8>> {
        // Une commande de lecture ne fait pas la queue derrière les pages qui chargent.
        let _slot = match method {
            Method::GET => self.slots.acquire().await.ok(),
            _ => None,
        };
        let group = pause::group(path);
        let mut retried = false;
        loop {
            if let Some(seconds) = self.pauses.left(group) {
                return Err(Error::RateLimited(seconds));
            }
            let token = self.auth.token().await?;
            let mut request = self.http.request(method.clone(), format!("{}{path}", self.base)).query(query).bearer_auth(&token);
            request = match body {
                Body::Json(body) => request.json(body),
                Body::Jpeg(base64) => request.header(reqwest::header::CONTENT_TYPE, "image/jpeg").body(base64.to_owned()),
                // Spotify exige une longueur, même nulle, sur les écritures.
                Body::Empty if method != Method::GET => request.header(reqwest::header::CONTENT_LENGTH, 0),
                Body::Empty => request,
            };
            *self.sent.lock().unwrap_or_else(PoisonError::into_inner).entry(group).or_default() += 1;
            let response = request.send().await?;
            let status = response.status().as_u16();
            match status {
                200..=299 => return Ok(response.bytes().await?.into()),
                401 if !retried => {
                    self.auth.reject(&token).await;
                    retried = true;
                }
                401 => return Err(Error::LoggedOut),
                429 => {
                    let header = response.headers().get(reqwest::header::RETRY_AFTER);
                    let wait = header.and_then(|value| value.to_str().ok()?.parse().ok()).unwrap_or(DEFAULT_WAIT);
                    let quota = response.bytes().await.is_ok_and(|body| String::from_utf8_lossy(&body).contains(QUOTA));
                    if retried || quota || wait > PATIENCE {
                        let sent = self.sent.lock().unwrap_or_else(PoisonError::into_inner).clone();
                        tracing::warn!(wait, quota, group, ?sent, "Spotify demande de ralentir");
                        self.pauses.impose(if quota { group } else { pause::ALL }, wait);
                        return Err(Error::RateLimited(wait));
                    }
                    retried = true;
                    tokio::time::sleep(Duration::from_secs(wait)).await;
                }
                403 => return Err(Error::Forbidden),
                404 => return Err(Error::NotFound),
                500..=599 if !retried && method == Method::GET => {
                    retried = true;
                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
                _ => return Err(Error::Unexpected(status)),
            }
        }
    }

    async fn get<T: DeserializeOwned>(&self, path: &str, query: Query<'_>, lifetime: Duration) -> Result<T> {
        let parse = |bytes: &[u8]| {
            serde_json::from_slice(bytes).map_err(|error| {
                tracing::error!(%error, path, "réponse illisible");
                Error::Unexpected(200)
            })
        };
        let key = query.iter().fold(path.to_owned(), |key, (name, value)| format!("{key}&{name}={value}"));
        // Une réponse gardée par une autre version peut ne plus se lire : elle se redemande.
        let known = || self.cache.fresh(&key).and_then(|body| parse(&body).ok());
        if let Some(value) = known() {
            return Ok(value);
        }
        let turn = Arc::clone(self.turns.lock().unwrap_or_else(PoisonError::into_inner).entry(key.clone()).or_default());
        let held = turn.lock().await;
        let answer = match known() {
            Some(value) => Ok(value),
            None => self.ask(path, query, lifetime, &key, parse).await,
        };
        drop(held);
        // La table et nous : personne d'autre n'attend.
        let mut turns = self.turns.lock().unwrap_or_else(PoisonError::into_inner);
        if Arc::strong_count(&turn) == 2 {
            turns.remove(&key);
        }
        answer
    }

    async fn ask<T>(&self, path: &str, query: Query<'_>, lifetime: Duration, key: &str, parse: impl Fn(&[u8]) -> Result<T>) -> Result<T> {
        match self.send(Method::GET, path, query, Body::Empty).await {
            Ok(body) => {
                let value = parse(&body)?;
                if !lifetime.is_zero() {
                    self.cache.put(key.to_owned(), body.into(), lifetime);
                }
                Ok(value)
            }
            Err(error @ (Error::RateLimited(_) | Error::Network(_) | Error::Unexpected(500..=599))) => match self.cache.stale(key) {
                Some(body) => parse(&body),
                None => Err(error),
            },
            Err(error) => Err(error),
        }
    }

    async fn write(&self, method: Method, path: &str, query: Query<'_>, body: Option<Value>) -> Result<()> {
        self.send(method, path, query, body.as_ref().map_or(Body::Empty, Body::Json)).await.map(drop)
    }

    async fn page<R: DeserializeOwned, T>(
        &self,
        path: &str,
        offset: u32,
        lifetime: Duration,
        convert: impl FnMut(R) -> Option<T>,
    ) -> Result<Page<T>> {
        let query = [("limit", &*PAGE.to_string()), ("offset", &*offset.to_string())];
        Ok(self.get::<raw::Paging<R>>(path, &query, lifetime).await?.map(offset, convert))
    }

    pub async fn home(&self) -> Result<Home> {
        let top = [("limit", "20"), ("time_range", Period::Month.as_str())];
        let (history, tracks, artists) = tokio::join!(
            self.recent_rows(),
            self.get::<raw::Paging<raw::Item>>("/v1/me/top/tracks", &top, HABITS),
            self.get::<raw::Paging<raw::Artist>>("/v1/me/top/artists", &top, HABITS),
        );
        let (mut recent, mut recent_albums) = (Vec::new(), Vec::new());
        let (mut seen, mut seen_albums) = (HashSet::new(), HashSet::new());
        // Une rangée manquante vaut mieux qu'un accueil vide.
        if let (Err(error), Err(_), Err(_)) = (&history, &tracks, &artists) {
            return Err(error.clone());
        }
        for row in history.map(|page| page.items).unwrap_or_default().into_iter().flatten() {
            let album = row.album();
            recent.extend(row.track().filter(|track| seen.insert(track.uri.clone())));
            recent_albums.extend(album.filter(|album| seen_albums.insert(album.id.clone())));
        }
        Ok(Home {
            recent,
            recent_albums,
            top_tracks: tracks.map(|page| page.map(0, raw::Item::track).items).unwrap_or_default(),
            top_artists: artists.map(|page| page.map(0, |artist| Some(artist.card())).items).unwrap_or_default(),
        })
    }

    async fn recent_rows(&self) -> Result<raw::Paging<raw::Row>> {
        self.get("/v1/me/player/recently-played", &[("limit", "50")], RECENT).await
    }

    /// Les cinquante dernières écoutes, répétitions comprises.
    pub async fn history(&self) -> Result<Vec<Track>> {
        Ok(self.recent_rows().await?.map(0, raw::Row::track).items)
    }

    pub async fn top_tracks(&self, period: Period) -> Result<Vec<Track>> {
        let query = [("limit", "50"), ("time_range", period.as_str())];
        Ok(self.get::<raw::Paging<raw::Item>>("/v1/me/top/tracks", &query, HABITS).await?.map(0, raw::Item::track).items)
    }

    pub async fn top_artists(&self, period: Period) -> Result<Vec<Card>> {
        let query = [("limit", "50"), ("time_range", period.as_str())];
        let page = self.get::<raw::Paging<raw::Artist>>("/v1/me/top/artists", &query, HABITS).await?;
        Ok(page.map(0, |artist| Some(artist.card())).items)
    }

    pub async fn playlists(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/playlists", offset, LIBRARY, |playlist: raw::Playlist| Some(playlist.card())).await
    }

    /// Les playlists où l'utilisateur peut ajouter des titres.
    pub async fn editable_playlists(&self) -> Result<Vec<Card>> {
        let me = self.me().await?;
        let mut found = Vec::new();
        let mut next = Some(0);
        while let Some(offset) = next {
            let page = self
                .page("/v1/me/playlists", offset, LIBRARY, |playlist: raw::Playlist| {
                    let open = playlist.collaborative || playlist.owner.as_ref().is_some_and(|owner| owner.id == me.id);
                    open.then(|| playlist.card())
                })
                .await?;
            found.extend(page.items);
            next = page.next;
        }
        Ok(found)
    }

    pub async fn liked(&self, offset: u32) -> Result<Page<Track>> {
        self.page("/v1/me/tracks", offset, LIBRARY, raw::Row::track).await
    }

    pub async fn albums(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/albums", offset, LIBRARY, |row: raw::AlbumRow| row.album.card()).await
    }

    pub async fn shows(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/shows", offset, LIBRARY, |row: raw::ShowRow| Some(row.show.card(Kind::Show))).await
    }

    pub async fn books(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/audiobooks", offset, LIBRARY, |book: raw::SimpleShow| Some(book.card(Kind::Book))).await
    }

    pub async fn saved_episodes(&self, offset: u32) -> Result<Page<Episode>> {
        self.page("/v1/me/episodes", offset, LIBRARY, raw::Row::episode).await
    }

    /// Tous les artistes suivis : cette liste avance par curseur, pas par position.
    pub async fn artists(&self) -> Result<Page<Card>> {
        let mut cards: Vec<Card> = Vec::new();
        for _ in 0..FOLLOWED_PAGES {
            let after = cards.last().map(|card| card.id.clone());
            let mut query = vec![("type", "artist"), ("limit", "50")];
            query.extend(after.as_deref().map(|id| ("after", id)));
            let page = self.get::<raw::Followed>("/v1/me/following", &query, LIBRARY).await?.artists.map(0, |artist| Some(artist.card()));
            cards.extend(page.items);
            if page.next.is_none() {
                break;
            }
        }
        let total = u32::try_from(cards.len()).unwrap_or(0);
        Ok(Page { items: cards, next: None, total })
    }

    pub async fn profile(&self) -> Result<Me> {
        let me = self.me().await?;
        Ok(Me { name: me.display_name.unwrap_or_else(|| me.id.clone()), id: me.id, image: raw::pick(me.images) })
    }

    async fn me(&self) -> Result<raw::User> {
        self.get("/v1/me", &[], CATALOG).await
    }

    pub async fn playlist(&self, id: &str) -> Result<Playlist> {
        let path = format!("/v1/playlists/{}", checked(id)?);
        let query = [("fields", "id,uri,name,images,owner(id,display_name),collaborative,public,description")];
        let (me, playlist) = tokio::join!(self.me(), self.get::<raw::Playlist>(&path, &query, LIBRARY));
        let (me, mut playlist) = (me?, playlist?);
        let mine = playlist.owner.as_ref().is_some_and(|owner| owner.id == me.id);
        Ok(Playlist {
            description: plain(&playlist.description.take().unwrap_or_default()),
            public: playlist.public.unwrap_or(false),
            collaborative: playlist.collaborative,
            mine,
            editable: mine || playlist.collaborative,
            card: playlist.card(),
        })
    }

    /// Spotify garde pour lui le contenu de ses propres playlists.
    pub async fn playlist_tracks(&self, id: &str, offset: u32) -> Result<Page<Track>> {
        self.page(&format!("/v1/playlists/{}/items", checked(id)?), offset, LIBRARY, |row: raw::Row| {
            row.track().map(|track| self.files.known(track))
        })
        .await
    }

    pub async fn track(&self, id: &str) -> Result<Track> {
        let item: raw::Item = self.get(&format!("/v1/tracks/{}", checked(id)?), &[], CATALOG).await?;
        item.track().ok_or(Error::NotFound)
    }

    /// Les titres de ces identifiants, dans le même ordre. Ceux que Spotify ne connaît plus manquent.
    pub async fn tracks(&self, ids: &[String]) -> Result<Vec<Track>> {
        let ids: Vec<&str> = ids.iter().map(String::as_str).filter(|id| is_id(id)).collect();
        let key = |id: &str| format!("/v1/tracks/{id}");
        // Spotify compte une unité par titre, pas par demande : seuls les inconnus partent.
        let mut seen = HashSet::new();
        let missing: Vec<&str> = ids.iter().copied().filter(|id| seen.insert(*id) && self.cache.fresh(&key(id)).is_none()).collect();
        for batch in missing.chunks(SEVERAL) {
            match self.get::<raw::Several>("/v1/tracks", &[("ids", &batch.join(","))], Duration::ZERO).await {
                // Un titre remplacé par un autre porte un nouvel identifiant : seul l'ordre fait foi.
                Ok(found) => {
                    for (id, track) in batch.iter().zip(found.tracks).filter(|(_, track)| !track.is_null()) {
                        self.cache.put(key(id), track.to_string().into_bytes().into(), CATALOG);
                    }
                }
                // Mieux vaut les titres déjà connus que rien du tout.
                Err(error) if ids.iter().all(|id| self.cache.stale(&key(id)).is_none()) => return Err(error),
                Err(_) => break,
            }
        }
        let known = |id: &&str| serde_json::from_slice::<raw::Item>(&self.cache.stale(&key(id))?).ok()?.track();
        Ok(ids.iter().filter_map(known).collect())
    }

    /// Numéro international de l'enregistrement.
    pub async fn isrc(&self, id: &str) -> Result<Option<String>> {
        let item: raw::Item = self.get(&format!("/v1/tracks/{}", checked(id)?), &[], CATALOG).await?;
        Ok(item.external_ids.isrc)
    }

    /// Les épisodes commencés, puis les nouveaux, des podcasts suivis le plus récemment.
    pub async fn podcasts(&self) -> Result<Vec<Episode>> {
        let (mut started, mut new) = (Vec::new(), Vec::new());
        let since = (time::OffsetDateTime::now_utc() - time::Duration::days(FRESH_DAYS)).date().to_string();
        for show in self.shows(0).await?.items.into_iter().take(PODCASTS) {
            let path = format!("/v1/shows/{}/episodes", checked(&show.id)?);
            let list = match self.get::<raw::Paging<raw::Item>>(&path, &[("limit", FRESH)], HOUR).await {
                Ok(list) => list.map(0, raw::Item::episode).items,
                Err(Error::RateLimited(_)) if !(started.is_empty() && new.is_empty()) => break,
                Err(Error::NotFound) => continue,
                Err(error) => return Err(error),
            };
            let named = super::model::Named { id: Some(show.id.clone()), name: show.name.clone() };
            let mut first = true;
            for mut episode in list {
                episode.track.artists = vec![named.clone()];
                episode.track.album = Some(named.clone());
                episode.track.image = episode.track.image.or_else(|| show.image.clone());
                let latest = std::mem::replace(&mut first, false);
                if episode.finished {
                    continue;
                }
                if episode.position_ms > 0 {
                    started.push(episode);
                } else if latest && episode.date >= since {
                    new.push(episode);
                }
            }
        }
        new.sort_by(|a, b| b.date.cmp(&a.date));
        started.extend(new);
        Ok(started)
    }

    pub async fn episode(&self, id: &str) -> Result<Track> {
        let item: raw::Item = self.get(&format!("/v1/episodes/{}", checked(id)?), &[], CATALOG).await?;
        item.track().ok_or(Error::NotFound)
    }

    /// Un épisode avec son texte et l'endroit où l'écoute s'est arrêtée.
    pub async fn whole_episode(&self, id: &str) -> Result<Episode> {
        let item: raw::Item = self.get(&format!("/v1/episodes/{}", checked(id)?), &[], MINUTE).await?;
        item.episode().ok_or(Error::NotFound)
    }

    pub async fn album(&self, id: &str) -> Result<Album> {
        let mut album: raw::Album = self.get(&format!("/v1/albums/{}", checked(id)?), &[], CATALOG).await?;
        let mut offset = 0;
        let mut items = Vec::new();
        loop {
            let page = album.tracks.map(offset, raw::Item::track);
            items.extend(page.items);
            let Some(next) = page.next else { break };
            offset = next;
            let query = [("limit", &*PAGE.to_string()), ("offset", &*offset.to_string())];
            album.tracks = self.get(&format!("/v1/albums/{id}/tracks"), &query, CATALOG).await?;
        }
        let artists = album.simple.artists.clone();
        let kind = album.simple.kind();
        let card = album.simple.card().ok_or(Error::NotFound)?;
        for track in &mut items {
            // Les titres d'un album ne répètent ni sa pochette ni son nom.
            track.image.clone_from(&card.image);
            track.album = Some(super::model::Named { id: Some(card.id.clone()), name: card.name.clone() });
        }
        let copyrights = album.copyrights.into_iter().map(|line| line.text).filter(|text| !text.is_empty()).collect();
        Ok(Album { card, artists, tracks: items, kind, label: album.label.unwrap_or_default(), copyrights })
    }

    pub async fn artist(&self, id: &str) -> Result<Card> {
        Ok(self.get::<raw::Artist>(&format!("/v1/artists/{}", checked(id)?), &[], CATALOG).await?.card())
    }

    pub async fn discography(&self, id: &str, group: Group, offset: u32) -> Result<Page<Card>> {
        let path = format!("/v1/artists/{}/albums", checked(id)?);
        let query = [("include_groups", group.as_str()), ("limit", &*SHORT_PAGE.to_string()), ("offset", &*offset.to_string())];
        Ok(self.get::<raw::Paging<raw::SimpleAlbum>>(&path, &query, CATALOG).await?.map(offset, raw::SimpleAlbum::card))
    }

    /// Spotify ne donne plus les titres populaires d'un artiste. Sa recherche les range par
    /// popularité : on garde ceux où il chante vraiment.
    pub async fn popular(&self, id: &str, name: &str) -> Result<Vec<Track>> {
        let text = format!("artist:\"{}\"", name.replace('"', ""));
        let mut tracks = self.search_tracks(&text, 0).await?.items;
        tracks.retain(|track| track.artists.iter().any(|artist| artist.id.as_deref() == Some(id)));
        Ok(tracks)
    }

    /// Dernières sorties des artistes suivis et des plus écoutés, la plus récente d'abord.
    pub async fn releases(&self) -> Result<Vec<Card>> {
        let (followed, top) = tokio::join!(self.artists(), self.top_artists(Period::HalfYear));
        let mut seen = HashSet::new();
        // Les plus écoutés d'abord : la limite coupe ailleurs.
        let artists: Vec<Card> =
            top?.into_iter().chain(followed?.items).filter(|artist| seen.insert(artist.id.clone())).take(RELEASE_ARTISTS).collect();
        let query = [("include_groups", "album,single"), ("limit", "5")];
        let mut found = Vec::new();
        for artist in artists {
            let path = format!("/v1/artists/{}/albums", checked(&artist.id)?);
            match self.get::<raw::Paging<raw::SimpleAlbum>>(&path, &query, RELEASES).await {
                Ok(page) => found.extend(page.map(0, raw::SimpleAlbum::card).items.into_iter().filter(|card| seen.insert(card.id.clone()))),
                // Mieux vaut une liste incomplète que rien du tout.
                Err(Error::RateLimited(_)) if !found.is_empty() => break,
                Err(Error::NotFound) => {}
                Err(error) => return Err(error),
            }
        }
        found.sort_by(|a, b| b.date.cmp(&a.date));
        found.truncate(60);
        Ok(found)
    }

    pub async fn show(&self, id: &str, kind: Kind) -> Result<Show> {
        let place = if kind == Kind::Book { "audiobooks" } else { "shows" };
        let show: raw::SimpleShow = self.get(&format!("/v1/{place}/{}", checked(id)?), &[], CATALOG).await?;
        Ok(show.show(kind))
    }

    /// Épisodes d'un podcast ou chapitres d'un livre audio.
    pub async fn episodes(&self, show: &Card, offset: u32) -> Result<Page<Episode>> {
        let (place, list) = if show.kind == Kind::Book { ("audiobooks", "chapters") } else { ("shows", "episodes") };
        let path = format!("/v1/{place}/{}/{list}", checked(&show.id)?);
        let named = super::model::Named { id: Some(show.id.clone()), name: show.name.clone() };
        // La reprise change à chaque écoute : cette liste ne se garde qu'un instant.
        self.page(&path, offset, MINUTE, |item: raw::Item| {
            let mut episode = item.episode()?;
            episode.track.artists = vec![named.clone()];
            episode.track.album = Some(named.clone());
            episode.track.image = episode.track.image.or_else(|| show.image.clone());
            Some(episode)
        })
        .await
    }

    async fn find(&self, text: &str, kinds: &str, offset: u32) -> Result<raw::Search> {
        let text: String = text.chars().take(SEARCH_CHARS).collect();
        let query = [("q", &*text), ("type", kinds), ("limit", &*SHORT_PAGE.to_string()), ("offset", &*offset.to_string())];
        self.get("/v1/search", &query, FOUND).await
    }

    pub async fn search(&self, text: &str) -> Result<Search> {
        let found = self.find(text, "track,artist,album,playlist,show,episode,audiobook", 0).await?;
        Ok(Search {
            tracks: found.tracks.map(|page| page.map(0, raw::Item::track).items).unwrap_or_default(),
            artists: found.artists.map(|page| page.map(0, |artist| Some(artist.card())).items).unwrap_or_default(),
            albums: found.albums.map(|page| page.map(0, raw::SimpleAlbum::card).items).unwrap_or_default(),
            playlists: found.playlists.map(|page| page.map(0, |playlist| Some(playlist.card())).items).unwrap_or_default(),
            shows: found.shows.map(|page| page.map(0, |show| Some(show.card(Kind::Show))).items).unwrap_or_default(),
            books: found.audiobooks.map(|page| page.map(0, |book| Some(book.card(Kind::Book))).items).unwrap_or_default(),
            episodes: found.episodes.map(|page| page.map(0, raw::Item::episode).items).unwrap_or_default(),
        })
    }

    pub async fn search_tracks(&self, text: &str, offset: u32) -> Result<Page<Track>> {
        let found = self.find(text, "track", offset).await?.tracks.ok_or(Error::NotFound)?;
        Ok(capped(found.map(offset, raw::Item::track)))
    }

    pub async fn search_episodes(&self, text: &str, offset: u32) -> Result<Page<Episode>> {
        let found = self.find(text, "episode", offset).await?.episodes.ok_or(Error::NotFound)?;
        Ok(capped(found.map(offset, raw::Item::episode)))
    }

    pub async fn search_cards(&self, text: &str, kind: Kind, offset: u32) -> Result<Page<Card>> {
        let found = self.find(text, kind.as_str(), offset).await?;
        let page = match kind {
            Kind::Playlist => found.playlists.map(|page| page.map(offset, |playlist| Some(playlist.card()))),
            Kind::Album => found.albums.map(|page| page.map(offset, raw::SimpleAlbum::card)),
            Kind::Artist => found.artists.map(|page| page.map(offset, |artist| Some(artist.card()))),
            Kind::Show => found.shows.map(|page| page.map(offset, |show| Some(show.card(kind)))),
            Kind::Book => found.audiobooks.map(|page| page.map(offset, |book| Some(book.card(kind)))),
        };
        page.map(capped).ok_or(Error::NotFound)
    }

    /// Pour chaque adresse, si elle est dans la bibliothèque.
    pub async fn saved(&self, uris: &[String]) -> Result<Vec<bool>> {
        let missing: Vec<&str> = uris.iter().map(String::as_str).filter(|uri| self.cache.fresh(&heart(uri)).is_none()).collect();
        for batch in missing.chunks(LIBRARY_BATCH) {
            match self.get::<Vec<bool>>("/v1/me/library/contains", &[("uris", &batch.join(","))], Duration::ZERO).await {
                Ok(saved) => batch.iter().zip(saved).for_each(|(uri, saved)| self.keep_heart(uri, saved)),
                Err(error) if missing.iter().any(|uri| self.cache.stale(&heart(uri)).is_none()) => return Err(error),
                Err(_) => break,
            }
        }
        Ok(uris.iter().map(|uri| self.cache.stale(&heart(uri)).as_deref() == Some(b"true".as_slice())).collect())
    }

    fn keep_heart(&self, uri: &str, saved: bool) {
        self.cache.put(heart(uri), if saved { b"true".as_slice() } else { b"false" }.into(), LIBRARY);
    }

    pub async fn set_saved(&self, uris: &[String], saved: bool) -> Result<()> {
        for batch in uris.chunks(LIBRARY_BATCH) {
            let method = if saved { Method::PUT } else { Method::DELETE };
            self.write(method, "/v1/me/library", &[("uris", &batch.join(","))], None).await?;
        }
        for uri in uris {
            self.keep_heart(uri, saved);
            // Seule la liste touchée est à relire. Un livre audio porte l'adresse d'un podcast.
            let lists: &[&str] = match uri.split(':').nth(1).unwrap_or_default() {
                "track" => &["tracks"],
                "album" => &["albums"],
                "artist" | "user" => &["following"],
                "playlist" => &["playlists"],
                "episode" => &["episodes"],
                _ => &["shows", "audiobooks"],
            };
            for list in lists {
                self.cache.forget(&format!("/v1/me/{list}"));
            }
        }
        Ok(())
    }

    pub async fn add_to_playlist(&self, id: &str, uris: &[String]) -> Result<()> {
        let path = format!("/v1/playlists/{}/items", checked(id)?);
        for batch in uris.chunks(PLAYLIST_BATCH) {
            self.write(Method::POST, &path, &[], Some(json!({ "uris": batch }))).await?;
        }
        self.cache.forget(&path);
        Ok(())
    }

    /// Retire toutes les occurrences de ces titres : l'API ne sait pas en viser une seule.
    pub async fn remove_from_playlist(&self, id: &str, uris: &[String]) -> Result<()> {
        let path = format!("/v1/playlists/{}/items", checked(id)?);
        for batch in uris.chunks(PLAYLIST_BATCH) {
            let items: Vec<Value> = batch.iter().map(|uri| json!({ "uri": uri })).collect();
            self.write(Method::DELETE, &path, &[], Some(json!({ "items": items }))).await?;
        }
        self.cache.forget(&path);
        Ok(())
    }

    /// Place l'élément `from` avant celui qui occupe `before`.
    pub async fn move_in_playlist(&self, id: &str, from: usize, before: usize) -> Result<()> {
        let path = format!("/v1/playlists/{}/items", checked(id)?);
        self.write(Method::PUT, &path, &[], Some(json!({ "range_start": from, "insert_before": before, "range_length": 1 }))).await?;
        self.cache.forget(&path);
        Ok(())
    }

    pub async fn edit_playlist(&self, id: &str, edit: PlaylistEdit) -> Result<()> {
        let path = format!("/v1/playlists/{}", checked(id)?);
        let mut body = serde_json::Map::new();
        body.extend(edit.name.map(|name| ("name".to_owned(), name.into())));
        // Spotify refuse une description vide : une espace l'efface.
        body.extend(edit.description.map(|text| ("description".to_owned(), if text.is_empty() { " ".into() } else { text.into() })));
        body.extend(edit.public.map(|public| ("public".to_owned(), public.into())));
        body.extend(edit.collaborative.map(|on| ("collaborative".to_owned(), on.into())));
        self.write(Method::PUT, &path, &[], Some(body.into())).await?;
        self.forget_playlist(&path);
        Ok(())
    }

    /// `jpeg` : 256 Ko au plus une fois en base 64.
    pub async fn set_playlist_cover(&self, id: &str, jpeg: &[u8]) -> Result<()> {
        let path = format!("/v1/playlists/{}", checked(id)?);
        let image = base64::engine::general_purpose::STANDARD.encode(jpeg);
        self.send(Method::PUT, &format!("{path}/images"), &[], Body::Jpeg(&image)).await?;
        self.forget_playlist(&path);
        Ok(())
    }

    fn forget_playlist(&self, path: &str) {
        self.cache.forget(path);
        self.cache.forget("/v1/me/playlists");
    }

    /// La liste a changé sans passer par ici, par un Blend par exemple.
    pub fn forget_playlists(&self) {
        self.cache.forget("/v1/me/playlists");
    }

    pub async fn create_playlist(&self, name: &str) -> Result<Card> {
        let request = json!({ "name": name, "public": false });
        let body = self.send(Method::POST, "/v1/me/playlists", &[], Body::Json(&request)).await?;
        self.cache.forget("/v1/me/playlists");
        serde_json::from_slice::<raw::Playlist>(&body).map(raw::Playlist::card).map_err(|_| Error::Unexpected(201))
    }

    pub async fn play(&self, device: &str, play: &Play) -> Result<()> {
        let mut body = json!({ "position_ms": play.position_ms });
        match play.context.as_deref() {
            Some(LIKED) => body["context_uri"] = format!("spotify:user:{}:collection", self.me().await?.id).into(),
            Some(context) => body["context_uri"] = context.into(),
            None => body["uris"] = json!(play.uris),
        }
        if let Some(start) = &play.start {
            body["offset"] = json!({ "uri": start });
        }
        self.write(Method::PUT, "/v1/me/player/play", &[("device_id", device)], Some(body)).await?;
        self.cache.forget("/v1/me/player/recently-played");
        Ok(())
    }

    pub async fn shuffle(&self, device: &str, on: bool) -> Result<()> {
        self.write(Method::PUT, "/v1/me/player/shuffle", &[("state", if on { "true" } else { "false" }), ("device_id", device)], None).await
    }

    pub async fn repeat(&self, device: &str, mode: RepeatMode) -> Result<()> {
        self.write(Method::PUT, "/v1/me/player/repeat", &[("state", mode.as_str()), ("device_id", device)], None).await
    }

    pub async fn enqueue(&self, device: &str, uri: &str) -> Result<()> {
        self.write(Method::POST, "/v1/me/player/queue", &[("uri", uri), ("device_id", device)], None).await
    }

    pub async fn queue(&self) -> Result<Vec<Track>> {
        let queue: raw::Queue = self.get("/v1/me/player/queue", &[], Duration::ZERO).await?;
        Ok(queue.queue.into_iter().flatten().filter_map(raw::Item::track).collect())
    }

    pub async fn devices(&self) -> Result<Vec<Device>> {
        let found: raw::Devices = self.get("/v1/me/player/devices", &[], Duration::ZERO).await?;
        Ok(found.devices.into_iter().filter_map(raw::RawDevice::device).collect())
    }

    pub async fn transfer(&self, device: &str, play: bool) -> Result<()> {
        self.write(Method::PUT, "/v1/me/player", &[], Some(json!({ "device_ids": [device], "play": play }))).await
    }

    /// `None` si rien n'est actif, nulle part.
    pub async fn playback(&self) -> Result<Option<Playback>> {
        let body = match self.send(Method::GET, "/v1/me/player", &[("additional_types", "track,episode")], Body::Empty).await {
            Ok(body) if body.is_empty() => return Ok(None),
            Ok(body) => body,
            Err(Error::NotFound) => return Ok(None),
            Err(error) => return Err(error),
        };
        serde_json::from_slice::<raw::RawPlayback>(&body).map(raw::RawPlayback::playback).map_err(|_| Error::Unexpected(200))
    }

    /// Commande un autre appareil. Le nôtre obéit directement, sans passer par Spotify.
    pub async fn control(&self, device: &str, control: Control) -> Result<()> {
        let (method, path, extra) = match control {
            Control::Pause => (Method::PUT, "pause", None),
            Control::Resume => (Method::PUT, "play", None),
            Control::Next => (Method::POST, "next", None),
            Control::Previous => (Method::POST, "previous", None),
            Control::Seek(position) => (Method::PUT, "seek", Some(("position_ms", position.as_millis().to_string()))),
            Control::Volume(volume) => (Method::PUT, "volume", Some(("volume_percent", format!("{:.0}", volume * 100.0)))),
        };
        let mut query = vec![("device_id", device)];
        query.extend(extra.as_ref().map(|(name, value)| (*name, value.as_str())));
        self.write(method, &format!("/v1/me/player/{path}"), &query, None).await
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Control {
    Pause,
    Resume,
    Next,
    Previous,
    Seek(Duration),
    /// De 0 à 1.
    Volume(f32),
}

/// La recherche s'arrête au millième résultat, même quand elle en annonce davantage.
fn capped<T>(mut page: Page<T>) -> Page<T> {
    page.next = page.next.filter(|next| next + SHORT_PAGE <= SEARCH_END);
    page
}

/// Un texte prévu pour le web, sans ses balises.
pub fn plain(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('<') {
        let Some((tag, next)) = after.split_once('>') else { break };
        out.push_str(before);
        if tag.starts_with("br") || tag.starts_with("/p") {
            out.push('\n');
        }
        rest = next;
    }
    out.push_str(rest);
    unescape(&out).trim().to_owned()
}

/// Les descriptions de playlists arrivent avec quelques caractères échappés pour le web.
fn unescape(text: &str) -> String {
    [("&#39;", "'"), ("&#x27;", "'"), ("&#x2F;", "/"), ("&quot;", "\""), ("&lt;", "<"), ("&gt;", ">"), ("&amp;", "&")]
        .into_iter()
        .fold(text.to_owned(), |text, (escaped, plain)| text.replace(escaped, plain))
}
