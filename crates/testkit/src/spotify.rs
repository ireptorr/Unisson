//! Faux Spotify : juste assez de comptes, de catalogue et d'API pour les tests.
//! Le « code » de connexion est le nom du compte, et le jeton en découle.

use std::collections::{HashMap, HashSet};
use std::io::Cursor;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get as on_get, post};
use serde_json::{Map, Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::chats::Chats;
use crate::player::Players;

const NAMES: [&str; 12] = [
    "Nuit blanche",
    "Le quai",
    "Verre et sel",
    "Marée haute",
    "Fenêtre ouverte",
    "Avant la pluie",
    "Tout au bord",
    "Lampadaires",
    "Retour par la côte",
    "Ce qu'il reste du mois d'août",
    "Papier froissé",
    "Deux rues plus loin",
];
const ARTISTS: [&str; 7] = ["Lise Aubin", "Halo Sud", "Marius K", "Les Grandes Marées", "Oda", "Tempête Calme", "Noor"];
const ALBUMS: [&str; 6] = ["Rives", "Heure bleue", "Plein sud", "L'étage du dessus", "Cartes postales", "Bruit blanc"];
/// Le deuxième titre est court, pour vérifier l'enchaînement d'un jam.
pub const SHORT_MS: u64 = 4_000;
const LIKED: usize = 137;
const SHOWS: [(&str, &str); 4] = [
    ("Face B", "Radio du port"),
    ("Le bruit des autres", "Oda Lemaire"),
    ("Tard le soir", "Marius K"),
    ("Une ville, un son", "Atelier Nord"),
];
const BOOKS: [(&str, &str); 2] = [("L'été des phares", "Jeanne Morvan"), ("Petite histoire du silence", "Paul Aubry")];
const EPISODES: [&str; 5] =
    ["Le studio sous la gare", "Ce que garde la bande", "Une voix au téléphone", "Le dernier disquaire", "Prendre le large"];
const PLAYLISTS: [&str; 7] =
    ["Route de nuit", "Pour cuisiner", "Matins lents", "Été en boucle", "Concentration", "À faire écouter à Tom", "Vieux disques"];
const PLAYLIST_TRACKS: usize = 24;
/// Début d'une empreinte que ce Spotify ne connaît plus : celle de la fiche d'un concert.
const STALE: &str = "21afefc1";
/// Liste que Spotify montre, mais refuse de lancer depuis une autre application.
pub const LOCKED: &str = "spotify:playlist:p000000000000000000099";
/// Identifiant d'une enceinte connectée au même compte.
pub const SPEAKER: &str = "salon";

fn id(kind: char, number: usize) -> String {
    format!("{kind}{number:0>21}")
}

/// Adresse du titre numéro `number`. Elle commence par 7 au plus : au-delà, un vrai identifiant déborde.
pub fn uri(number: usize) -> String {
    format!("spotify:track:{}", id('7', number))
}

struct Catalog(String);

impl Catalog {
    fn picture(&self, number: usize) -> Value {
        json!([{ "url": format!("{}/image/{}", self.0, number % 24), "width": 640 }])
    }

    fn artist(&self, number: usize) -> Value {
        let number = number % ARTISTS.len();
        json!({ "id": id('r', number), "uri": format!("spotify:artist:{}", id('r', number)), "name": ARTISTS[number], "images": self.picture(number + 5), "type": "artist" })
    }

    fn album(&self, number: usize) -> Value {
        let number = number % ALBUMS.len();
        json!({
            "id": id('a', number), "uri": format!("spotify:album:{}", id('a', number)), "name": ALBUMS[number], "images": self.picture(number),
            "artists": [self.artist(number)], "release_date": format!("202{}-03-0{}", number % 7, number + 1),
            "album_type": if number % 3 == 2 { "single" } else { "album" }, "label": "Disques du quai", "copyrights": [{ "text": "2025 Disques du quai" }],
        })
    }

    fn track(&self, number: usize) -> Value {
        let mut artists = vec![self.artist(number)];
        if number % 5 == 2 {
            artists.push(self.artist(number + 3));
        }
        json!({
            "type": "track", "id": id('7', number), "uri": uri(number), "name": NAMES[number % NAMES.len()], "artists": artists, "album": self.album(number),
            "duration_ms": if number == 1 { SHORT_MS } else { 170_000 + number as u64 * 7_300 % 120_000 }, "is_playable": true, "explicit": number % 6 == 3, "disc_number": 1,
        })
    }

    fn show(&self, kind: char, number: usize) -> Value {
        let (place, list) = if kind == 'b' { ("audiobook", &BOOKS[..]) } else { ("show", &SHOWS[..]) };
        let (name, by) = list[number % list.len()];
        json!({
            "type": place, "id": id(kind, number), "uri": format!("spotify:show:{}", id(kind, number)), "name": name, "publisher": by,
            "authors": if kind == 'b' { json!([{ "name": by }]) } else { json!([]) }, "images": self.picture(number + 14),
            "description": "Chaque semaine, une chanson et l'histoire de ceux qui l'ont faite, racontée à deux voix depuis un petit studio au bord de l'eau.",
            "total_episodes": 30,
        })
    }

    fn episode(&self, number: usize) -> Value {
        json!({
            "type": "episode", "id": id('e', number), "uri": format!("spotify:episode:{}", id('e', number)),
            "name": format!("{}. {}", 30 - number % 30, EPISODES[number % EPISODES.len()]), "duration_ms": 1_500_000 + number as u64 * 211_000 % 1_900_000,
            "description": "On ouvre les archives, on rappelle ceux qui étaient là, et on écoute ce que le disque n'a jamais dit.",
            "release_date": format!("2026-{:02}-14", 12 - number % 12), "images": self.picture(number + 14), "is_playable": true,
            "resume_point": { "fully_played": number == 1, "resume_position_ms": if number == 2 { 640_000 } else { 0 } }, "show": self.show('s', 0),
            // Le lecteur, lui, range le podcast à la place de l'album.
            "album": { "name": SHOWS[0].0, "uri": format!("spotify:show:{}", id('s', 0)), "images": self.picture(number + 14) },
        })
    }

    /// Titre ou épisode, d'après son adresse.
    fn item(&self, uri: &str) -> Value {
        let id = uri.rsplit(':').next().unwrap_or_default();
        let number = id.get(1..).and_then(|number| number.parse().ok()).unwrap_or(0);
        if uri.contains(":episode:") { self.episode(number) } else { self.track(number) }
    }

    fn tracks(&self, numbers: impl IntoIterator<Item = usize>) -> Vec<Value> {
        numbers.into_iter().map(|number| self.track(number)).collect()
    }

    fn playlist(&self, number: usize, name: &str, owner: &str) -> Value {
        json!({
            "id": id('p', number), "uri": format!("spotify:playlist:{}", id('p', number)), "name": name, "images": self.picture(number + 9),
            "owner": { "id": owner, "display_name": owner }, "collaborative": false, "public": number.is_multiple_of(2),
            "description": if number == 0 { "Pour rouler sans parler." } else { "" },
        })
    }

    fn playlists(&self, me: &str, changed: &Changed) -> Vec<Value> {
        let mut playlists: Vec<Value> = PLAYLISTS
            .iter()
            .enumerate()
            .map(|(number, name)| self.playlist(number, changed.names.get(&number).map_or(*name, String::as_str), me))
            .collect();
        // Spotify laisse des trous à la place des playlists retirées.
        playlists.insert(1, Value::Null);
        playlists.push(self.playlist(LABEL, "Sélection du label", "label"));
        if let Some(name) = changed.names.get(&CREATED) {
            playlists.insert(0, self.playlist(CREATED, name, me));
        }
        playlists
    }
}

/// Playlist d'un autre, en lecture seule.
const LABEL: usize = 7;
const CREATED: usize = 20;

/// Ce que les tests ont modifié depuis le début. Commun à tous les comptes.
#[derive(Default)]
struct Changed {
    names: HashMap<usize, String>,
    lists: HashMap<usize, Vec<String>>,
    saved: HashSet<String>,
    /// Titres likés au départ, qui ne le sont plus.
    unliked: HashSet<String>,
}

impl Changed {
    fn list(&mut self, playlist: usize) -> &mut Vec<String> {
        self.lists.entry(playlist).or_insert_with(|| if playlist == CREATED { Vec::new() } else { (0..PLAYLIST_TRACKS).map(uri).collect() })
    }
}

/// L'enceinte du salon, quand c'est elle qui joue.
struct Speaker {
    item: Value,
    playing: bool,
    volume: u32,
}

fn paging(items: Vec<Value>) -> Value {
    json!({ "total": items.len(), "items": items, "next": null })
}

/// Découpe comme l'API : `offset`, `limit`, et l'adresse de la suite.
fn slice(items: Vec<Value>, query: &HashMap<String, String>) -> Value {
    let number = |name: &str, default: usize| query.get(name).and_then(|value| value.parse().ok()).unwrap_or(default);
    let (offset, limit) = (number("offset", 0), number("limit", 50));
    let total = items.len();
    let page: Vec<Value> = items.into_iter().skip(offset).take(limit).collect();
    json!({ "total": total, "items": page, "next": (offset + limit < total).then_some("suite") })
}

struct Shared {
    catalog: Catalog,
    players: Players,
    calls: Mutex<Vec<String>>,
    /// Les gens du seul Jam de ce faux Spotify, l'hôte en tête. Vide : pas de Jam.
    jam: Mutex<Vec<String>>,
    changed: Mutex<Changed>,
    speakers: Mutex<HashMap<String, Speaker>>,
    chats: Chats,
    /// Comptes qui ont retiré leur accès à l'application.
    revoked: Mutex<HashSet<String>>,
    /// Début des adresses dont le quota est épuisé, et l'attente demandée.
    exhausted: Mutex<Option<(String, u64)>>,
    /// L'invitation au Blend de Tom a été acceptée.
    blended: AtomicBool,
    /// Le nom donné au Blend de Tom.
    blend_name: Mutex<Option<String>>,
    /// Concerts marqués « Ça m'intéresse ».
    concerts: Mutex<HashSet<String>>,
}

/// Invitation de Tom à mélanger ses goûts avec les siens.
pub const BLEND_LINK: &str = "https://open.spotify.com/blend/taste-match/invitationdetom?si=x";

/// Lien d'invitation de ce Jam.
pub const JAM_LINK: &str = "https://open.spotify.com/socialsession/JamDeTest1234?si=x";
/// Celui que Spotify donne pour inviter.
pub const JAM_SHORT_LINK: &str = "https://spotify.link/JamCourt";

#[derive(Clone)]
pub struct Spotify {
    pub url: String,
    pub(crate) players: Players,
    shared: Arc<Shared>,
}

impl Spotify {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let players = Players::default();
        let shared = Arc::new(Shared {
            catalog: Catalog(url.clone()),
            players: Arc::clone(&players),
            calls: Mutex::default(),
            jam: Mutex::default(),
            changed: Mutex::default(),
            speakers: Mutex::default(),
            chats: Chats::default(),
            revoked: Mutex::default(),
            exhausted: Mutex::default(),
            blended: AtomicBool::default(),
            blend_name: Mutex::default(),
            concerts: Mutex::default(),
        });
        let router = Router::new()
            .route("/api/token", post(token))
            .route("/api/get", on_get(lyrics))
            .route("/image/{number}", on_get(image))
            .route("/social-connect/v2/sessions/{*path}", axum::routing::any(jam))
            .route("/url-dispenser/v1/generate-url", post(|| async { Json(json!({ "shareable_url": JAM_SHORT_LINK })) }))
            .route("/listening-activity/v1/feed", post(listening))
            .route("/speechless/v1/{*path}", post(speechless))
            .route("/user-profile-view/v3/profile/{id}", on_get(profile))
            .route("/metadata/4/track/{gid}", on_get(metadata))
            .route("/presence-view/v1/buddylist", on_get(|| async { Json(json!({ "friends": [] })) }))
            .route("/pathfinder/v2/query", post(pages))
            .route("/context-resolve/v1/{uri}", on_get(context))
            .route("/track-credits-view/v0/experimental/{id}/credits", on_get(credits))
            .route("/ws/2/{*path}", on_get(musicbrainz))
            .route("/1/{*path}", on_get(listenbrainz))
            .route(
                "/w/api.php",
                on_get(|| async { Json(json!({ "entities": { "Q1": { "sitelinks": { "frwiki": { "title": "Lise Aubin" } } } } })) }),
            )
            .route(
                "/api/rest_v1/page/summary/{title}",
                on_get(|Path(title): Path<String>| async move { Json(json!({ "extract": format!("{title} {ABOUT}") })) }),
            )
            .route("/playlist/v2/user/{user}/rootlist", on_get(rootlist))
            .route("/playlist/v2/playlist/{id}/changes", post(rename_blend))
            .route("/playlist-permission/v1/playlist/{id}/permission/member/user/{user}", axum::routing::delete(leave_blend))
            .route("/blend-invitation/{*path}", axum::routing::any(blend))
            .route("/lexicon-session-provider/context-resolve/v2/session", on_get(dj))
            .route("/lexicon-session-provider/context-resolve/v2/session/{turn}", on_get(dj_set))
            .route("/client-tts/v1/fulfill", post(speech))
            .route("/canvas.mp4", on_get(|| async { "une vidéo" }))
            .route("/v1/{*path}", axum::routing::any(api))
            .with_state(Arc::clone(&shared));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { url, players, shared }
    }

    /// Quelqu'un lance un Jam depuis l'application de Spotify.
    pub fn start_jam(&self, host: &str) {
        *self.shared.jam.lock().unwrap() = vec![host.to_owned()];
    }

    /// La messagerie, vue par ceux qui n'ont que l'application de Spotify.
    pub fn chats(&self) -> &Chats {
        &self.shared.chats
    }

    /// Ce compte retire à l'application l'accès qu'il lui avait donné.
    pub fn revoke(&self, name: &str) {
        self.shared.revoked.lock().unwrap().insert(name.to_owned());
    }

    /// Refuse les adresses qui commencent ainsi, comme un quota épuisé, pendant ce nombre de secondes annoncé.
    pub fn exhaust(&self, prefix: &str, seconds: u64) {
        *self.shared.exhausted.lock().unwrap() = Some((prefix.to_owned(), seconds));
    }

    pub fn end_jam(&self) {
        self.shared.jam.lock().unwrap().clear();
    }

    /// Appels reçus, sous la forme « compte MÉTHODE chemin ».
    pub fn calls(&self) -> Vec<String> {
        self.shared.calls.lock().unwrap().clone()
    }

    /// Adresses contenues dans la playlist numéro `number`, dans l'ordre.
    pub fn playlist(&self, number: usize) -> Vec<String> {
        self.shared.changed.lock().unwrap().list(number).clone()
    }

    /// Si l'enceinte joue pour ce compte. `None` quand elle n'est pas choisie.
    pub fn speaker(&self, name: &str) -> Option<bool> {
        self.shared.speakers.lock().unwrap().get(name).map(|speaker| speaker.playing)
    }
}

/// Les adresses internes des Jams, telles que Starless les décrit.
async fn jam(State(shared): State<Arc<Shared>>, method: Method, Path(path): Path<String>, uri: Uri, headers: HeaderMap) -> Response {
    let Some(name) = headers.get("authorization").and_then(|value| value.to_str().ok()?.strip_prefix("Bearer token-")) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    shared.calls.lock().unwrap().push(format!("{name} {method} {uri}"));
    let mut members = shared.jam.lock().unwrap();
    match (method, path.as_str()) {
        (Method::POST, "join/JamDeTest1234") if !members.is_empty() => {
            if !members.iter().any(|member| member == name) {
                members.push(name.to_owned());
            }
        }
        (Method::POST, path) if path.starts_with("jam-1/commands/from/") => {
            return Json(json!({ "status": "RECOVERED" })).into_response();
        }
        (Method::POST, "jam-1/leave") => {
            members.retain(|member| member != name);
            return StatusCode::OK.into_response();
        }
        (Method::GET, "current_or_new") if members.is_empty() && uri.query().is_some_and(|query| query.contains("activate=true")) => {
            members.push(name.to_owned());
        }
        (Method::GET, "current_or_new") if members.iter().any(|member| member == name) => {}
        _ => return StatusCode::NOT_FOUND.into_response(),
    }
    let people: Vec<Value> = members.iter().map(|name| json!({ "id": name, "username": name, "display_name": name })).collect();
    Json(json!({
        "session_id": "jam-1", "join_session_token": "JamDeTest1234", "active": true,
        "is_session_owner": members[0] == name, "session_members": people, "maxMemberCount": 32,
    }))
    .into_response()
}

async fn speechless(State(shared): State<Arc<Shared>>, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let Some(name) = headers.get("authorization").and_then(|value| value.to_str().ok()?.strip_prefix("Bearer token-")) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    match shared.chats.answer(name, uri.path(), &body) {
        Ok(body) => body.into_response(),
        Err(status) => status.into_response(),
    }
}

/// « Activité d'écoute » : des identifiants, et des noms à lire ailleurs. L'ancienne liste reste vide.
async fn listening() -> Json<Value> {
    let listen = |name: &str, number: usize, minutes: u64| {
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        json!({
            "userEntity": { "uri": format!("spotify:user:{name}") },
            "followEntity": { "following": true },
            "trackEntity": { "uri": uri(number) },
            "timestamp": now - minutes * 60,
        })
    };
    Json(json!({ "items": [listen("zoé", 3, 95), listen("malik", 5, 2)] }))
}

async fn profile(Path(id): Path<String>) -> Json<Value> {
    let mut letters = id.chars();
    let name: String = letters.next().unwrap().to_uppercase().chain(letters).collect();
    Json(json!({
        "uri": format!("spotify:user:{id}"), "name": name, "followers_count": 12, "following_count": 8,
        "public_playlists": [{ "uri": format!("spotify:playlist:{}", self::id('p', 1)), "name": PLAYLISTS[1], "owner_name": name }],
        "recently_played_artists": [{ "uri": format!("spotify:artist:{}", self::id('a', 0)), "name": ARTISTS[0] }],
    }))
}

const ABOUT: &str = "écrit ses chansons la nuit, dans une cuisine au-dessus du port. Son premier disque, enregistré en trois jours avec les musiciens du bar d'en bas, l'a menée bien plus loin que prévu.";
const MIXES: [(&str, &str); 6] = [
    ("Découvertes de la semaine", "Trente titres que tu n'as jamais écoutés, choisis pour toi."),
    ("Radar des sorties", "Les nouveautés de ceux que tu suis."),
    ("Mix quotidien 1", "Lise Aubin, Halo Sud, Oda et d'autres"),
    ("Mix quotidien 2", "Marius K, Tempête Calme et d'autres"),
    ("Mix quotidien 3", "Noor, Les Grandes Marées et d'autres"),
    ("En boucle", "Ce que tu ne lâches pas en ce moment."),
];

/// Les pages de l'application de Spotify.
async fn pages(State(shared): State<Arc<Shared>>, headers: HeaderMap, body: Bytes) -> Response {
    // Comme le vrai : un logiciel inconnu est refusé avant même d'être écouté.
    let named = headers.get("user-agent").and_then(|name| name.to_str().ok());
    if named.is_some_and(|name| !name.starts_with("Spotify") && !name.starts_with("Mozilla")) {
        return (StatusCode::FORBIDDEN, "Client/request not allowed").into_response();
    }
    let order: Value = serde_json::from_slice(&body).unwrap();
    if order["extensions"]["persistedQuery"]["sha256Hash"].as_str().unwrap().starts_with(STALE) {
        return (StatusCode::PRECONDITION_FAILED, "Invalid query hash").into_response();
    }
    let catalog = &shared.catalog;
    let sources = |number: usize| json!([{ "url": format!("{}/image/{}", catalog.0, number % 24), "width": 640 }]);
    let artist = |number: usize| {
        json!({
            "uri": format!("spotify:artist:{}", id('r', number % ARTISTS.len())), "profile": { "name": ARTISTS[number % ARTISTS.len()] },
            "visuals": { "avatarImage": { "sources": sources(number + 5) } },
        })
    };
    let variables = &order["variables"];
    let uri = variables["uri"].as_str().unwrap_or_default();
    let place = |id: &str, name: &str| json!({ "geonameId": id, "name": name, "geoHash": format!("u0{id}") });
    let concert = |number: usize| {
        let (venue, city) =
            [("Le Trianon", "Paris"), ("L'Aéronef", "Lille"), ("Le Bikini", "Toulouse"), ("La Belle Électrique", "Grenoble")][number % 4];
        // Des dates toujours à venir, quel que soit le jour des tests.
        let day = time::OffsetDateTime::now_utc().date() + time::Duration::days(3 + 2 * number as i64);
        json!({ "__typename": "ConcertV2ResponseWrapper", "data": {
            "uri": format!("spotify:concert:c{number}"), "title": ARTISTS[number % ARTISTS.len()], "festival": number == 5,
            "startDateIsoString": format!("{day}T{}:30+01:00", 19 + number % 3), "location": { "name": venue, "city": city },
            "artists": { "items": [{ "data": artist(number) }] },
        } })
    };
    Json(match order["operationName"].as_str().unwrap() {
        "homeSection" => {
            let playlist = |number: usize, name: &str, about: &str, image: usize| {
                json!({ "content": { "data": {
                    "__typename": "Playlist", "uri": format!("spotify:playlist:{}", id('p', number)), "name": name, "description": about,
                    "images": { "items": [{ "sources": sources(image) }] },
                } } })
            };
            let items: Vec<Value> = match uri {
                "spotify:section:0JQ5DAUnp4wcj0bCb3wh3S" => {
                    MIXES.iter().enumerate().map(|(number, (name, about))| playlist(30 + number, name, about, number + 2)).collect()
                }
                "spotify:section:0JQ5DAnM3wGh0gz1MXnu3R" => ARTISTS
                    .iter()
                    .enumerate()
                    .map(|(number, name)| playlist(40 + number, &format!("Radio {name}"), "Avec des titres proches", number + 11))
                    .collect(),
                _ => Vec::new(),
            };
            json!({ "data": { "homeSections": { "sections": [{ "sectionItems": { "items": items } }] } } })
        }
        "queryArtistOverview" => {
            let playlist = |number: usize| {
                json!({
                    "__typename": "Playlist", "uri": format!("spotify:playlist:{}", id('p', number)), "name": PLAYLISTS[number],
                    "images": { "items": [{ "sources": sources(number + 5) }] }, "ownerV2": { "data": { "name": "Léa" } },
                })
            };
            let top: Vec<Value> =
                (0..10).map(|n| json!({ "track": { "uri": self::uri(n), "playcount": (48_201_377 / (n + 1)).to_string() } })).collect();
            json!({ "data": { "artistUnion": {
                "profile": { "biography": { "text": format!("Elle {ABOUT}") },
                    "pinnedItem": { "comment": "Mon disque de l'hiver", "itemV2": { "data": playlist(1) } },
                    "playlistsV2": { "items": [{ "data": playlist(3) }] } }, "stats": { "monthlyListeners": 1_284_933, "followers": 402_118,
                    "topCities": { "items": [{ "city": "Marseille", "numberOfListeners": 42_100 }, { "city": "Lyon", "numberOfListeners": 38_020 }] } },
                "headerImage": { "data": { "sources": sources(5) } }, "discography": { "topTracks": { "items": top } },
                "relatedContent": { "relatedArtists": { "items": (1..7).map(artist).collect::<Vec<_>>() },
                    "featuringV2": { "items": [{ "data": playlist(0) }, { "data": playlist(1) }] },
                    "discoveredOnV2": { "items": [{ "data": playlist(2) }] } },
                "goods": { "merch": { "items": [
                    { "nameV2": "T-shirt de la tournée", "price": "25 €", "url": "https://boutique.exemple/1", "image": { "sources": sources(3) } },
                    { "nameV2": "Piège", "price": "0 €", "url": "javascript:alert(1)", "image": { "sources": sources(3) } }] } },
            } } })
        }
        "getAlbum" => {
            let tracks: Vec<Value> =
                (0..9).map(|n| json!({ "track": { "uri": self::uri(n), "playcount": (9_120_044 / (n + 1)).to_string() } })).collect();
            json!({ "data": { "albumUnion": { "tracksV2": { "totalCount": 9, "items": tracks } } } })
        }
        "userLocation" => json!({ "data": { "me": { "profile": { "location": place("2988507", "Paris") } } } }),
        "concertConcepts" => {
            let names = ["chanson", "rap", "électro", "rock", "jazz", "folk", "métal", "soul", "classique", "reggae", "punk", "blues"];
            let items: Vec<Value> = names
                .iter()
                .enumerate()
                .map(|(n, name)| json!({ "weight": 1.0 - n as f64 / 20.0, "data": { "uri": format!("spotify:concept:g{n}"), "name": name } }))
                .collect();
            json!({ "data": { "concertConcepts": { "items": items } } })
        }
        "searchConcertLocations" => json!({ "data": { "concertLocations": { "items": [place("2996944", "Lyon, France")] } } }),
        "concertLocationDetails" => json!({ "data": { "concertLocations": { "items": [place("2996944", "Lyon, France")] } } }),
        "concertCount" => json!({ "data": { "concerts": { "concerts": { "totalCount": 28 } } } }),
        "concertFeed" => {
            let section =
                |numbers: std::ops::Range<usize>| json!([{ "key": "jour", "concerts": numbers.map(concert).collect::<Vec<_>>() }]);
            let sections = if !variables["conceptUris"].is_null() {
                json!([{ "__typename": "AllEvents", "paginationKey": null, "sections": section(2..5) }])
            } else if variables["paginationKey"] == "suite" {
                json!([{ "__typename": "AllEvents", "paginationKey": null, "sections": section(14..28) }])
            } else {
                json!([
                    { "__typename": "ConcertCarousel", "key": "concerts-near-you", "concerts": (0..9).map(concert).collect::<Vec<_>>() },
                    { "__typename": "ConcertCarousel", "key": "recommended-events", "concerts": (3..12).map(concert).collect::<Vec<_>>() },
                    { "__typename": "AllEvents", "paginationKey": "suite", "sections": section(0..14) },
                ])
            };
            json!({ "data": { "liveEventsFeed": { "sections": sections } } })
        }
        "ArtistConcerts" => json!({ "data": { "concerts": { "concerts": { "items": (0..7).map(concert).collect::<Vec<_>>() } } } }),
        "concert" => {
            let number = uri.trim_start_matches("spotify:concert:c").parse().unwrap();
            let mut data = concert(number)["data"].take();
            data["location"]["country"] = json!("France");
            data["location"]["coordinates"] = json!({ "latitude": 48.883, "longitude": 2.343 });
            data["artists"]["items"] = json!([{ "data": artist(number) }, { "data": artist(number + 1) }]);
            data["concepts"] = json!({ "items": [{ "data": { "name": "chanson" } }, { "data": { "name": "folk" } }] });
            data["offers"] = json!({ "items": [
                { "url": "https://billets.exemple.fr/1", "providerName": "Billets du port", "minPrice": 28, "maxPrice": 42, "currency": "EUR" },
                { "url": "https://places.exemple.fr/1", "providerName": "Places en vue", "availability": "SOLD_OUT" },
            ] });
            data["saved"] = json!(shared.concerts.lock().unwrap().contains(uri));
            data["relatedConcerts"] = json!({ "items": (6..12).map(concert).collect::<Vec<_>>() });
            json!({ "data": { "concert": data } })
        }
        "addConcertToLibrary" | "removeConcertFromLibrary" => {
            let concert = variables["concertUri"].as_str().unwrap().to_owned();
            let operation = order["operationName"].as_str().unwrap();
            shared.calls.lock().unwrap().push(format!("{operation} {concert}"));
            if operation.starts_with("add") {
                shared.concerts.lock().unwrap().insert(concert);
            } else {
                shared.concerts.lock().unwrap().remove(&concert);
            }
            json!({ "data": { "concert": { "__typename": "ConcertLibraryResponse" } } })
        }
        "canvas" => {
            // Un titre sur deux a sa vidéo.
            let track = variables["trackUri"].as_str().unwrap();
            let canvas = track.ends_with(['0', '2', '4', '6', '8']).then(|| json!({ "url": format!("{}/canvas.mp4", catalog.0) }));
            json!({ "data": { "trackUnion": { "canvas": canvas } } })
        }
        _ => json!({ "errors": [{ "message": "PersistedQueryNotFound" }] }),
    }).into_response()
}

/// Une image de vidéo, en hauteur comme sur un téléphone.
pub fn frame(number: u32) -> String {
    let picture = image::RgbImage::from_fn(180, 320, |x, y| {
        let wave = (x + y * 2 + number * 30) % 90;
        image::Rgb([40 + wave, 60 + y / 4, 120 + x / 3].map(|part| u8::try_from(part.min(255)).unwrap()))
    });
    let mut jpeg = Cursor::new(Vec::new());
    picture.write_to(&mut jpeg, image::ImageFormat::Jpeg).unwrap();
    base64::Engine::encode(&base64::engine::general_purpose::STANDARD, jpeg.into_inner())
}

const BLENDED: usize = 60;

/// Toutes les playlists du compte, dont ses Blends.
async fn rootlist(State(shared): State<Arc<Shared>>, Path(_): Path<String>) -> Json<Value> {
    let blend = |number: usize, name: &str| {
        let picture = json!([{ "targetName": "large", "url": format!("{}/image/{}", shared.catalog.0, number % 24) }]);
        (
            format!("spotify:playlist:{}", id('p', number)),
            json!({
                "attributes": { "name": name, "format": "blend", "pictureSize": picture },
                // Celui d'Oda ne se renomme pas d'ici.
                "capabilities": { "canView": true, "canCancelMembership": true, "canEditMetadata": number == BLENDED },
            }),
        )
    };
    let mut lists = vec![
        (format!("spotify:playlist:{}", id('p', 0)), json!({ "attributes": { "name": PLAYLISTS[0] } })),
        blend(BLENDED + 1, "Oda + Léa"),
        ("spotify:start-group:f1:Soir%C3%A9es+calmes".to_owned(), Value::Null),
        (format!("spotify:playlist:{}", id('p', 1)), json!({ "attributes": { "name": PLAYLISTS[1] } })),
        ("spotify:end-group:f1".to_owned(), Value::Null),
    ];
    if shared.blended.load(Ordering::Relaxed) {
        let name = shared.blend_name.lock().unwrap().clone();
        lists.insert(0, blend(BLENDED, name.as_deref().unwrap_or("Tom + Léa")));
    }
    let (items, about): (Vec<Value>, Vec<Value>) = lists.into_iter().map(|(uri, about)| (json!({ "uri": uri }), about)).unzip();
    Json(json!({ "contents": { "items": items, "metaItems": about } }))
}

async fn rename_blend(State(shared): State<Arc<Shared>>, Path(list): Path<String>, Json(change): Json<Value>) -> Response {
    let operation = &change["deltas"][0]["ops"][0];
    let name = operation["updateListAttributes"]["newAttributes"]["values"]["name"].as_str();
    let (true, "UPDATE_LIST_ATTRIBUTES", Some(name)) = (list == id('p', BLENDED), operation["kind"].as_str().unwrap_or_default(), name)
    else {
        return StatusCode::FORBIDDEN.into_response();
    };
    shared.calls.lock().unwrap().push(format!("renomme {name}"));
    *shared.blend_name.lock().unwrap() = Some(name.to_owned());
    Json(json!({ "revision": "AAAA" })).into_response()
}

async fn leave_blend(State(shared): State<Arc<Shared>>, Path((list, user)): Path<(String, String)>, headers: HeaderMap) -> StatusCode {
    let me = headers["authorization"].to_str().unwrap().trim_start_matches("Bearer token-") == user;
    if !me || list != id('p', BLENDED) || !shared.blended.swap(false, Ordering::Relaxed) {
        return StatusCode::FORBIDDEN;
    }
    shared.calls.lock().unwrap().push(format!("{user} quitte"));
    StatusCode::OK
}

async fn blend(State(shared): State<Arc<Shared>>, method: Method, Path(path): Path<String>, headers: HeaderMap) -> Response {
    let name = headers["authorization"].to_str().unwrap().trim_start_matches("Bearer token-").to_owned();
    shared.calls.lock().unwrap().push(format!("{name} {method} blend/{path}"));
    let person =
        |name: &str, number: usize| json!({ "name": name, "username": name, "image_url": format!("{}/image/{number}", shared.catalog.0) });
    let playlist = format!("spotify:playlist:{}", id('p', BLENDED));
    let known = |path: &str, call: &str| path.strip_prefix(call).is_some_and(|id| id.starts_with('p'));
    match (method, path.as_str()) {
        (Method::POST, "v1/generate") => {
            (StatusCode::CREATED, Json(json!({ "invite": "https://open.spotify.com/blend/taste-match/invitationdelea?si=y" })))
                .into_response()
        }
        (Method::GET, "v3/view-invitation/invitationdetom") => {
            let joined = shared.blended.load(Ordering::Relaxed);
            Json(json!({
                "page_type": if joined { "ALREADY_JOINED" } else { "READY_TO_JOIN_EMPTY_BLEND" }, "recipient": person("Tom", 7), "members": [],
                "title": "Tom t'invite dans un Blend", "subtitle": "Une playlist qui mélange vos goûts, mise à jour chaque jour.",
                "playlist_uri": joined.then_some(&playlist),
            }))
            .into_response()
        }
        (Method::PUT, "v2/join/invitationdetom") => {
            shared.blended.store(true, Ordering::Relaxed);
            Json(json!({ "playlist_uri": playlist })).into_response()
        }
        (Method::GET, path) if known(path, "v3/get-invitation/") => Json(json!({
            "title": "Tom + Léa", "invitation_link": "https://open.spotify.com/blend/taste-match/invitationdeplus?si=z",
            "members": [person("Tom", 7), person("Léa", 3)],
        }))
        .into_response(),
        (Method::GET, path) if known(path, "v3/data-stories/") => Json(json!({ "intro_story": {}, "stories": [
            { "story_type": "taste-match", "title": "87 %", "subtitle": "Vos goûts se ressemblent beaucoup.", "body": "", "image": "" },
            { "story_type": "common-artist", "title": "Lise Aubin", "subtitle": "L'artiste qui vous rapproche le plus.", "body": "" },
            { "story_type": "song", "title": "Nuit blanche", "subtitle": "Le titre que vous écoutez tous les deux.", "body": "" },
        ] }))
        .into_response(),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Le DJ arrive : un bonjour, et l'adresse de ses premiers titres.
async fn dj() -> Json<Value> {
    Json(json!({
        "metadata": { "narration.welcome.ssml": "<speak xml:lang=\"fr-FR\">Salut Léa, content de te revoir.</speak>" },
        "pages": [{ "tracks": [], "next_page_url": "hm://lexicon-session-provider/context-resolve/v2/session/1?requestId=a" }],
    }))
}

async fn dj_set(Path(turn): Path<usize>) -> Json<Value> {
    let themes = ["Pour rouler la nuit", "Tes découvertes de l'été", "Doux et lointain"];
    let theme = themes[(turn - 1) % themes.len()];
    let tracks: Vec<Value> = (0..5)
        .map(|place| {
            let mut metadata = json!({ "station_title": "DJ", "station_subtitle": theme });
            if place == 0 {
                let say = |text: &str| json!(format!("<speak>{text} <entity type=\"artist\">{}</entity>.</speak>", ARTISTS[turn * 5 % 7]));
                metadata["narration.intro.ssml"] = say("On continue avec");
                metadata["narration.jump.ssml"] = say("D'accord, on change. Voici");
            }
            json!({ "uri": uri(turn * 5 + place), "metadata": metadata })
        })
        .collect();
    let next = format!("hm://lexicon-session-provider/context-resolve/v2/session/{}?requestId=b", turn + 1);
    Json(json!({ "tracks": tracks, "next_page_url": next }))
}

/// La voix : le texte arrive en protobuf, le son est ailleurs.
async fn speech(State(shared): State<Arc<Shared>>, body: Bytes) -> Response {
    let text = String::from_utf8_lossy(&body);
    let kind = if text.contains("Salut") {
        "bonjour"
    } else if text.contains("change") {
        "autre"
    } else {
        "suite"
    };
    (StatusCode::SEE_OTHER, [(header::LOCATION, format!("{}/voix/{kind}.mp3", shared.catalog.0))]).into_response()
}

/// Radios et mixes : des titres sans rien d'autre que leur adresse.
async fn context(Path(_): Path<String>) -> Json<Value> {
    let tracks: Vec<Value> = (20..50).map(|number| json!({ "uri": uri(number) })).collect();
    Json(json!({ "pages": [{ "tracks": tracks }] }))
}

async fn credits() -> Json<Value> {
    let person = |number: usize| json!({ "uri": format!("spotify:artist:{}", id('r', number)), "name": ARTISTS[number] });
    Json(json!({ "roleCredits": [
        { "roleTitle": "Performers", "artists": [person(0), person(3)] },
        { "roleTitle": "Writers", "artists": [person(0), { "name": "Jeanne Morvan" }] },
        { "roleTitle": "Producers", "artists": [{ "name": "Paul Aubry" }] },
    ] }))
}

async fn musicbrainz(Path(path): Path<String>, Query(query): Query<HashMap<String, String>>) -> Json<Value> {
    Json(match path.split('/').next().unwrap() {
        "url" => json!({ "relations": [{ "artist": { "id": format!("mb-{}", query["resource"].rsplit('/').next().unwrap()) } }] }),
        "artist" => json!({ "relations": [{ "type": "wikidata", "url": { "resource": "https://www.wikidata.org/wiki/Q1" } }] }),
        _ if path == "recording" => json!({ "recordings": [{ "id": "rec-1" }] }),
        _ => json!({ "relations": [{ "type": "producer", "artist": { "name": "Paul Aubry" } }] }),
    })
}

async fn listenbrainz(Path(path): Path<String>) -> Json<Value> {
    let rows = |key: &str, rows: Vec<Value>| Json(json!({ "payload": { key: rows } }));
    match path.as_str() {
        "stats/sitewide/recordings" => {
            rows("recordings", (0..12).map(|n| json!({ "artist_name": ARTISTS[n % ARTISTS.len()], "track_name": NAMES[n] })).collect())
        }
        "stats/sitewide/artists" => rows("artists", ARTISTS.iter().map(|name| json!({ "artist_name": name })).collect()),
        _ => {
            let near = |(number, name): (usize, &&str)| {
                (format!("mb-{number}"), json!([{ "similar_artist_mbid": format!("mb-{number}"), "similar_artist_name": name }]))
            };
            Json(ARTISTS.iter().enumerate().skip(1).map(near).collect::<Map<_, _>>().into())
        }
    }
}

/// Les adresses internes nomment les titres en hexadécimal.
async fn metadata(Path(gid): Path<String>) -> Response {
    let value = |uri: String| {
        uri["spotify:track:".len()..].bytes().fold(0_u128, |sum, byte| {
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'z' => byte - b'a' + 10,
                _ => byte - b'A' + 36,
            };
            sum.wrapping_mul(62).wrapping_add(digit.into())
        })
    };
    match (0..NAMES.len()).find(|&number| format!("{:032x}", value(uri(number))) == gid) {
        Some(number) => Json(json!({ "name": NAMES[number], "artist": [{ "name": ARTISTS[number] }] })).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

async fn token(State(shared): State<Arc<Shared>>, body: String) -> Response {
    let field = |name: &str| body.split('&').find_map(|part| part.strip_prefix(&format!("{name}="))).map(str::to_owned);
    let name = field("code").or_else(|| Some(field("refresh_token")?.trim_start_matches("refresh-").to_owned())).unwrap();
    if shared.revoked.lock().unwrap().contains(&name) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid_grant" }))).into_response();
    }
    Json(json!({ "access_token": format!("token-{name}"), "expires_in": 3600, "refresh_token": format!("refresh-{name}") })).into_response()
}

async fn lyrics() -> Json<Value> {
    let lines = [
        "La ville dort encore",
        "Et nous on marche au bord",
        "De la même chanson",
        "",
        "Tu tiens le refrain",
        "Je garde le tempo",
        "On n'a qu'une seule voix",
        "Pour deux maisons",
        "Et la nuit fait le reste",
    ];
    let text: String = lines.iter().enumerate().map(|(index, line)| format!("[00:{:02}.00] {line}\n", index * 3)).collect();
    Json(json!({ "syncedLyrics": text, "plainLyrics": null }))
}

/// Une pochette unie, avec un disque et un dégradé, différente pour chaque numéro.
async fn image(Path(number): Path<u32>) -> impl IntoResponse {
    const COLORS: [[u32; 3]; 8] =
        [[201, 112, 90], [63, 125, 140], [217, 164, 65], [107, 91, 149], [79, 138, 91], [176, 82, 111], [66, 88, 160], [196, 140, 120]];
    let color = COLORS[number as usize % COLORS.len()];
    let (x0, y0) = (60 + number * 37 % 180, 90 + number * 53 % 130);
    let picture = image::RgbImage::from_fn(300, 300, |x, y| {
        let inside = x.abs_diff(x0).pow(2) + y.abs_diff(y0).pow(2) < (55 + number * 7 % 50).pow(2);
        let light = if inside { 150 } else { 60 + y / 5 };
        image::Rgb(color.map(|part| u8::try_from((part * light / 100).min(255)).unwrap()))
    });
    let mut png = Cursor::new(Vec::new());
    picture.write_to(&mut png, image::ImageFormat::Png).unwrap();
    ([(header::CONTENT_TYPE, "image/png")], png.into_inner())
}

async fn api(
    State(shared): State<Arc<Shared>>,
    method: Method,
    uri: Uri,
    Query(query): Query<HashMap<String, String>>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let Some(name) = headers.get("authorization").and_then(|value| value.to_str().ok()?.strip_prefix("Bearer token-")) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    if shared.revoked.lock().unwrap().contains(name) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let path = uri.path().trim_start_matches("/v1/");
    shared.calls.lock().unwrap().push(format!("{name} {method} {path}"));
    if let Some((_, seconds)) = shared.exhausted.lock().unwrap().as_ref().filter(|(prefix, _)| path.starts_with(prefix)) {
        let reason = json!({ "error": { "status": 429, "message": "Too many requests", "reason": "QUOTA_EXCEEDED" } });
        return (StatusCode::TOO_MANY_REQUESTS, [(header::RETRY_AFTER, seconds.to_string())], Json(reason)).into_response();
    }
    let parts: Vec<&str> = path.split('/').collect();
    let answer = if method == Method::GET {
        read(&shared, name, &parts, &query)
    } else {
        write(&shared, name, &method, &parts, &query, &serde_json::from_slice(&body).unwrap_or(Value::Null))
    };
    match answer {
        Some(Value::Null) => StatusCode::NO_CONTENT.into_response(),
        Some(answer) => Json(answer).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

fn numbered(parts: &[&str]) -> usize {
    parts.get(1).and_then(|id| id.get(1..)?.parse().ok()).unwrap_or(0)
}

fn read(shared: &Shared, name: &str, parts: &[&str], query: &HashMap<String, String>) -> Option<Value> {
    let catalog = &shared.catalog;
    let number = numbered(parts);
    let mut changed = shared.changed.lock().unwrap();
    let row = |item: Value| json!({ "item": item, "added_at": "2026-11-05T10:00:00Z" });
    let page = |items: Vec<Value>| slice(items, query);
    Some(match parts {
        ["me"] => json!({ "id": name, "display_name": name, "images": [] }),
        ["me", "player"] => {
            let speakers = shared.speakers.lock().unwrap();
            let Some(speaker) = speakers.get(name) else { return Some(Value::Null) };
            json!({ "device": device(SPEAKER, true, speaker.volume), "item": speaker.item, "is_playing": speaker.playing, "progress_ms": 30_000 })
        }
        ["me", "player", "devices"] => {
            let speaker = shared.speakers.lock().unwrap().get(name).map(|speaker| speaker.volume);
            json!({ "devices": [device("appareil", speaker.is_none(), 70), device(SPEAKER, speaker.is_some(), speaker.unwrap_or(40))] })
        }
        ["me", "player", "recently-played"] => page(
            catalog
                .tracks([0, 1, 0, 2, 3, 6, 7, 8])
                .into_iter()
                .map(|track| json!({ "track": track, "played_at": "2026-12-26T09:12:00Z" }))
                .collect(),
        ),
        ["me", "top", "tracks"] => page(catalog.tracks(4..16)),
        ["me", "top", "artists"] => page((0..7).map(|number| catalog.artist(number)).collect()),
        ["me", "playlists"] => page(catalog.playlists(name, &changed)),
        ["me", "tracks"] => {
            let liked = (0..LIKED).filter(|number| !changed.unliked.contains(&self::uri(*number)));
            page(catalog.tracks(liked).into_iter().map(|track| json!({ "track": track, "added_at": "2026-10-02T08:00:00Z" })).collect())
        }
        ["me", "albums"] => page((0..5).map(|number| json!({ "album": catalog.album(number) })).collect()),
        ["me", "shows"] => page((0..3).map(|number| json!({ "show": catalog.show('s', number) })).collect()),
        ["me", "audiobooks"] => page(vec![catalog.show('b', 0)]),
        ["me", "episodes"] => page((3..6).map(|number| json!({ "episode": catalog.episode(number) })).collect()),
        ["me", "following"] => json!({ "artists": page((0..3).map(|number| catalog.artist(number)).collect()) }),
        ["me", "library", "contains"] => query["uris"].split(',').map(|uri| changed.saved.contains(uri)).collect(),
        ["me", "player", "queue"] => json!({ "queue": catalog.tracks(1..9) }),
        ["playlists", _] if number == LABEL => catalog.playlist(LABEL, "Sélection du label", "label"),
        ["playlists", _] => {
            catalog.playlist(number, changed.names.get(&number).map_or(PLAYLISTS[number % PLAYLISTS.len()], String::as_str), name)
        }
        ["playlists", _, "items"] => page(changed.list(number).iter().map(|uri| row(catalog.item(uri))).collect()),
        ["tracks"] => json!({ "tracks": query["ids"].split(',').map(|id| catalog.item(id)).collect::<Vec<_>>() }),
        ["tracks", _] => {
            let mut track = catalog.track(number);
            track["external_ids"] = json!({ "isrc": "FRTEST000001" });
            track
        }
        ["episodes", _] => catalog.episode(number),
        ["albums", _] => {
            let mut album = catalog.album(number);
            album["tracks"] = paging(catalog.tracks(0..9));
            album
        }
        ["artists", _] => catalog.artist(number),
        ["artists", _, "albums"] => {
            let groups = &query["include_groups"];
            page(catalog_albums(catalog).into_iter().filter(|album| groups.contains(album["album_type"].as_str().unwrap())).collect())
        }
        ["shows", id] | ["audiobooks", id] => catalog.show(id.chars().next()?, number),
        ["shows", _, "episodes"] | ["audiobooks", _, "chapters"] => page((0..30).map(|number| catalog.episode(number)).collect()),
        ["search"] => {
            let all: [(&str, Vec<Value>); 7] = [
                ("track", catalog.tracks(found(query, &NAMES, 35))),
                ("artist", found(query, &ARTISTS, 7).into_iter().map(|number| catalog.artist(number)).collect()),
                ("album", catalog_albums(catalog)),
                ("playlist", vec![Value::Null, catalog.playlist(LABEL, "Sélection du label", "label")]),
                ("show", (0..4).map(|number| catalog.show('s', number)).collect()),
                ("audiobook", (0..2).map(|number| catalog.show('b', number)).collect()),
                ("episode", (0..12).map(|number| catalog.episode(number)).collect()),
            ];
            let wanted: Vec<&str> = query["type"].split(',').collect();
            all.into_iter()
                .filter(|(kind, _)| wanted.contains(kind))
                .map(|(kind, items)| (format!("{kind}s"), page(items)))
                .collect::<Map<_, _>>()
                .into()
        }
        _ => return None,
    })
}

/// Le catalogue entier, sauf si la recherche nomme exactement une de ses entrées : elle passe devant.
fn found(query: &HashMap<String, String>, names: &[&str], count: usize) -> Vec<usize> {
    let text = &query["q"];
    let best = names.iter().position(|name| text.contains(name)).unwrap_or(0);
    std::iter::once(best).chain((0..count).filter(|number| *number != best)).collect()
}

fn catalog_albums(catalog: &Catalog) -> Vec<Value> {
    (0..ALBUMS.len()).map(|number| catalog.album(number)).collect()
}

fn device(id: &str, active: bool, volume: u32) -> Value {
    let (name, kind) = if id == SPEAKER { ("Enceinte du salon", "Speaker") } else { ("Unisson", "Computer") };
    json!({ "id": id, "name": name, "type": kind, "is_active": active, "is_restricted": false, "volume_percent": volume, "supports_volume": true })
}

fn write(shared: &Shared, name: &str, method: &Method, parts: &[&str], query: &HashMap<String, String>, order: &Value) -> Option<Value> {
    let number = numbered(parts);
    let mut changed = shared.changed.lock().unwrap();
    let mut speakers = shared.speakers.lock().unwrap();
    match (method.as_str(), parts) {
        ("POST", ["me", "playlists"]) => {
            let title = order["name"].as_str().unwrap();
            changed.names.insert(CREATED, title.to_owned());
            return Some(shared.catalog.playlist(CREATED, title, name));
        }
        ("PUT", ["playlists", _]) => {
            changed.names.extend(order["name"].as_str().map(|title| (number, title.to_owned())));
        }
        ("POST", ["playlists", _, "items"]) => {
            let uris = order["uris"].as_array().unwrap().iter().map(|uri| uri.as_str().unwrap().to_owned());
            changed.list(number).extend(uris);
        }
        ("DELETE", ["playlists", _, "items"]) => {
            let gone: Vec<&str> = order["items"].as_array().unwrap().iter().map(|item| item["uri"].as_str().unwrap()).collect();
            changed.list(number).retain(|uri| !gone.contains(&uri.as_str()));
        }
        ("PUT", ["playlists", _, "items"]) => {
            let place = |name: &str| usize::try_from(order[name].as_u64().unwrap()).unwrap();
            let (from, before) = (place("range_start"), place("insert_before"));
            let list = changed.list(number);
            let moved = list.remove(from);
            list.insert(if before > from { before - 1 } else { before }, moved);
        }
        ("PUT", ["me", "library"]) => {
            changed.saved.extend(query["uris"].split(',').map(str::to_owned));
            changed.unliked.retain(|uri| !query["uris"].split(',').any(|back| back == uri));
        }
        ("DELETE", ["me", "library"]) => {
            changed.saved.retain(|uri| !query["uris"].split(',').any(|gone| gone == uri));
            changed.unliked.extend(query["uris"].split(',').map(str::to_owned));
        }
        ("PUT", ["me", "player"]) => {
            if order["device_ids"][0] == SPEAKER {
                let player = shared.players.lock().unwrap().get(name).cloned();
                let current = player.as_ref().and_then(|player| player.sound()).map_or_else(|| uri(0), |(current, ..)| current);
                if let Some(player) = player {
                    player.silence();
                }
                speakers.insert(name.to_owned(), Speaker { item: shared.catalog.item(&current), playing: true, volume: 40 });
            } else if let Some(speaker) = speakers.remove(name)
                && let Some(player) = shared.players.lock().unwrap().get(name)
            {
                player.load(vec![speaker.item], None, 0, Duration::from_secs(30));
            }
        }
        ("PUT" | "POST", ["me", "player", order_name]) if query.get("device_id").is_some_and(|device| device == SPEAKER) => {
            let speaker = speakers.get_mut(name)?;
            match *order_name {
                "pause" => speaker.playing = false,
                "play" => {
                    speaker.playing = true;
                    if let Some(uri) = order["offset"]["uri"].as_str().or_else(|| order["uris"][0].as_str()) {
                        speaker.item = shared.catalog.item(uri);
                    }
                }
                "volume" => speaker.volume = query["volume_percent"].parse().unwrap(),
                _ => {}
            }
        }
        ("POST", ["me", "player", "queue"]) => {
            if let Some(player) = shared.players.lock().unwrap().get(name) {
                player.enqueue(shared.catalog.item(&query["uri"]));
            }
        }
        ("PUT", ["me", "player", "play"]) if order["context_uri"] == LOCKED => return None,
        ("PUT", ["me", "player", "play"]) => {
            speakers.remove(name);
            play(shared, &mut changed, name, order);
        }
        _ => {}
    }
    Some(Value::Null)
}

fn play(shared: &Shared, changed: &mut Changed, name: &str, order: &Value) {
    let uris: Vec<String> = match (order["uris"].as_array(), order["context_uri"].as_str()) {
        (Some(uris), _) => uris.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        (None, Some(context)) if context.contains(":playlist:") => {
            changed.list(context.rsplit(':').next().and_then(|id| id[1..].parse().ok()).unwrap_or(0)).clone()
        }
        (None, Some(context)) if context.contains(":show:") => {
            (0..5).map(|number| format!("spotify:episode:{}", id('e', number))).collect()
        }
        (None, Some(context)) if context.ends_with(":collection") => (0..LIKED).map(uri).collect(),
        _ => (0..PLAYLIST_TRACKS).map(uri).collect(),
    };
    let tracks: Vec<Value> = uris.iter().map(|uri| shared.catalog.item(uri)).collect();
    let start = order["offset"]["uri"].as_str().and_then(|start| tracks.iter().position(|track| track["uri"] == start)).unwrap_or(0);
    let position = Duration::from_millis(order["position_ms"].as_u64().unwrap_or(0));
    let player = shared.players.lock().unwrap().get(name).cloned();
    if let Some(player) = player {
        player.load(tracks, order["context_uri"].as_str().map(str::to_owned), start, position);
    }
}

/// Une requête à la main : le navigateur de l'utilisateur, en plus simple.
pub async fn get(url: &str) -> String {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, path) = rest.split_once('/').unwrap();
    let mut stream = TcpStream::connect(host).await.unwrap();
    stream.write_all(format!("GET /{path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").as_bytes()).await.unwrap();
    let mut answer = String::new();
    stream.read_to_string(&mut answer).await.unwrap();
    answer
}
