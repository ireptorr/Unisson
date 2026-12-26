//! Appels à l'API Web. Chaque méthode rend un modèle réduit ; ni l'interface
//! ni le reste du cœur ne voient les réponses brutes.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use reqwest::Method;
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::sync::Semaphore;

use super::cache::Cache;
use super::model::{Album, Artist, Card, Home, Page, Playlist, Search, Track, raw};
use super::{Auth, Error, Result};

const MINUTE: Duration = Duration::from_secs(60);
const LIBRARY: Duration = Duration::from_secs(5 * 60);
const CATALOG: Duration = Duration::from_secs(60 * 60);
const PAGE: u32 = 50;
/// Maximum accordé à la recherche et aux albums d'un artiste depuis 2026.
const SHORT_PAGE: u32 = 10;
const LIBRARY_BATCH: usize = 40;
const PLAYLIST_BATCH: usize = 100;
/// Un refus plus court que cela est attendu, un plus long est rendu à l'interface.
const PATIENCE: u64 = 3;
const DEFAULT_WAIT: u64 = 30;
/// Le quota de développement est serré : pas de rafale.
const PARALLEL: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Play {
    /// Playlist, album ou artiste à dérouler.
    pub context: Option<String>,
    pub uris: Vec<String>,
    /// Titre par lequel commencer.
    pub start: Option<String>,
    pub position_ms: u64,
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
    blocked_until: Mutex<Option<Instant>>,
    slots: Semaphore,
}

type Query<'a> = &'a [(&'a str, &'a str)];

fn is_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 64 && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
}

fn checked(id: &str) -> Result<&str> {
    if is_id(id) { Ok(id) } else { Err(Error::NotFound) }
}

impl Api {
    pub fn new(http: reqwest::Client, auth: Arc<Auth>, base: String) -> Self {
        Self { http, auth, base, cache: Cache::default(), blocked_until: Mutex::new(None), slots: Semaphore::new(PARALLEL) }
    }

    /// Au changement de compte, rien de l'ancien ne doit rester.
    pub fn forget_everything(&self) {
        self.cache.clear();
        *self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    fn blocked(&self) -> Option<u64> {
        let until = (*self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner))?;
        until.checked_duration_since(Instant::now()).map(|left| left.as_secs() + 1)
    }

    async fn send(&self, method: Method, path: &str, query: Query<'_>, body: Option<&Value>) -> Result<Vec<u8>> {
        // Une commande de lecture ne fait pas la queue derrière les pages qui chargent.
        let _slot = match method {
            Method::GET => self.slots.acquire().await.ok(),
            _ => None,
        };
        let mut retried = false;
        loop {
            if let Some(seconds) = self.blocked() {
                return Err(Error::RateLimited(seconds));
            }
            let token = self.auth.token().await?;
            let mut request = self.http.request(method.clone(), format!("{}{path}", self.base)).query(query).bearer_auth(&token);
            request = match body {
                Some(body) => request.json(body),
                // Spotify exige une longueur, même nulle, sur les écritures.
                None if method != Method::GET => request.header(reqwest::header::CONTENT_LENGTH, 0),
                None => request,
            };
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
                    if retried || wait > PATIENCE {
                        tracing::warn!(wait, "Spotify demande de ralentir");
                        *self.blocked_until.lock().unwrap_or_else(PoisonError::into_inner) =
                            Some(Instant::now() + Duration::from_secs(wait));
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
        if let Some(body) = self.cache.fresh(&key) {
            return parse(&body);
        }
        match self.send(Method::GET, path, query, None).await {
            Ok(body) => {
                let value = parse(&body)?;
                if !lifetime.is_zero() {
                    self.cache.put(key, body.into(), lifetime);
                }
                Ok(value)
            }
            Err(error @ (Error::RateLimited(_) | Error::Network(_) | Error::Unexpected(500..=599))) => match self.cache.stale(&key) {
                Some(body) => parse(&body),
                None => Err(error),
            },
            Err(error) => Err(error),
        }
    }

    async fn write(&self, method: Method, path: &str, query: Query<'_>, body: Option<Value>) -> Result<()> {
        self.send(method, path, query, body.as_ref()).await.map(drop)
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
        let limit = [("limit", "20")];
        let top = [("limit", "20"), ("time_range", "short_term")];
        let (recent, tracks, artists) = tokio::join!(
            self.get::<raw::Paging<raw::Row>>("/v1/me/player/recently-played", &limit, MINUTE),
            self.get::<raw::Paging<raw::Item>>("/v1/me/top/tracks", &top, CATALOG),
            self.get::<raw::Paging<raw::Artist>>("/v1/me/top/artists", &top, CATALOG),
        );
        let mut recent = recent?.map(0, raw::Row::track).items;
        let mut seen = std::collections::HashSet::new();
        recent.retain(|track| seen.insert(track.uri.clone()));
        Ok(Home {
            recent,
            top_tracks: tracks?.map(0, raw::Item::track).items,
            top_artists: artists?.map(0, |artist| Some(artist.card())).items,
        })
    }

    pub async fn playlists(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/playlists", offset, LIBRARY, |playlist: raw::Playlist| Some(playlist.card())).await
    }

    pub async fn liked(&self, offset: u32) -> Result<Page<Track>> {
        self.page("/v1/me/tracks", offset, LIBRARY, raw::Row::track).await
    }

    pub async fn albums(&self, offset: u32) -> Result<Page<Card>> {
        self.page("/v1/me/albums", offset, LIBRARY, |row: raw::AlbumRow| row.album.card()).await
    }

    /// Les cinquante premiers artistes suivis.
    pub async fn artists(&self) -> Result<Page<Card>> {
        let query = [("type", "artist"), ("limit", "50")];
        let mut page = self.get::<raw::Followed>("/v1/me/following", &query, LIBRARY).await?.artists.map(0, |artist| Some(artist.card()));
        page.next = None;
        Ok(page)
    }

    async fn me(&self) -> Result<raw::User> {
        self.get("/v1/me", &[], CATALOG).await
    }

    pub async fn playlist(&self, id: &str) -> Result<Playlist> {
        let path = format!("/v1/playlists/{}", checked(id)?);
        let query = [("fields", "id,uri,name,images,owner(id,display_name),collaborative")];
        let (me, playlist) = tokio::join!(self.me(), self.get::<raw::Playlist>(&path, &query, LIBRARY));
        let (me, playlist) = (me?, playlist?);
        let owned = playlist.collaborative || playlist.owner.as_ref().is_some_and(|owner| owner.id == me.id);
        Ok(Playlist { owned, card: playlist.card() })
    }

    /// Spotify ne donne le contenu que des playlists dont on est propriétaire ou collaborateur.
    pub async fn playlist_tracks(&self, id: &str, offset: u32) -> Result<Page<Track>> {
        self.page(&format!("/v1/playlists/{}/items", checked(id)?), offset, LIBRARY, raw::Row::track).await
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
        let card = album.simple.card().ok_or(Error::NotFound)?;
        for track in &mut items {
            // Les titres d'un album ne répètent ni sa pochette ni son nom.
            track.image.clone_from(&card.image);
            track.album = Some(super::model::Named { id: Some(card.id.clone()), name: card.name.clone() });
        }
        Ok(Album { card, artists, tracks: items })
    }

    pub async fn artist(&self, id: &str) -> Result<Artist> {
        let path = format!("/v1/artists/{}", checked(id)?);
        let albums_path = format!("{path}/albums");
        let limit = SHORT_PAGE.to_string();
        let query = [("include_groups", "album,single"), ("limit", &*limit)];
        let (artist, albums) = tokio::join!(
            self.get::<raw::Artist>(&path, &[], CATALOG),
            self.get::<raw::Paging<raw::SimpleAlbum>>(&albums_path, &query, CATALOG),
        );
        Ok(Artist { card: artist?.card(), albums: albums?.map(0, raw::SimpleAlbum::card).items })
    }

    pub async fn search(&self, text: &str) -> Result<Search> {
        let limit = SHORT_PAGE.to_string();
        let query = [("q", text), ("type", "track,artist,album,playlist"), ("limit", &*limit)];
        let found: raw::Search = self.get("/v1/search", &query, LIBRARY).await?;
        Ok(Search {
            tracks: found.tracks.map(|page| page.map(0, raw::Item::track).items).unwrap_or_default(),
            artists: found.artists.map(|page| page.map(0, |artist| Some(artist.card())).items).unwrap_or_default(),
            albums: found.albums.map(|page| page.map(0, raw::SimpleAlbum::card).items).unwrap_or_default(),
            playlists: found.playlists.map(|page| page.map(0, |playlist| Some(playlist.card())).items).unwrap_or_default(),
        })
    }

    /// Pour chaque adresse, si elle est dans la bibliothèque.
    pub async fn saved(&self, uris: &[String]) -> Result<Vec<bool>> {
        let mut saved = Vec::with_capacity(uris.len());
        for batch in uris.chunks(LIBRARY_BATCH) {
            saved.extend(self.get::<Vec<bool>>("/v1/me/library/contains", &[("uris", &batch.join(","))], MINUTE).await?);
        }
        Ok(saved)
    }

    pub async fn set_saved(&self, uri: &str, saved: bool) -> Result<()> {
        let method = if saved { Method::PUT } else { Method::DELETE };
        self.write(method, "/v1/me/library", &[("uris", uri)], None).await?;
        for prefix in ["/v1/me/library", "/v1/me/tracks", "/v1/me/albums", "/v1/me/following", "/v1/me/playlists"] {
            self.cache.forget(prefix);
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

    pub async fn create_playlist(&self, name: &str) -> Result<Card> {
        let body = self.send(Method::POST, "/v1/me/playlists", &[], Some(&json!({ "name": name, "public": false }))).await?;
        self.cache.forget("/v1/me/playlists");
        serde_json::from_slice::<raw::Playlist>(&body).map(raw::Playlist::card).map_err(|_| Error::Unexpected(201))
    }

    pub async fn play(&self, device: &str, play: Play) -> Result<()> {
        let mut body = json!({ "position_ms": play.position_ms });
        if let Some(context) = play.context {
            body["context_uri"] = context.into();
        } else {
            body["uris"] = play.uris.into();
        }
        if let Some(start) = play.start {
            body["offset"] = json!({ "uri": start });
        }
        self.write(Method::PUT, "/v1/me/player/play", &[("device_id", device)], Some(body)).await?;
        self.cache.forget("/v1/me/player/recently-played");
        Ok(())
    }

    /// Déplace la lecture du compte vers `device`, sans changer ce qui joue.
    pub async fn transfer(&self, device: &str) -> Result<()> {
        self.write(Method::PUT, "/v1/me/player", &[], Some(json!({ "device_ids": [device], "play": true }))).await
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
}
