//! Faux Spotify : juste assez de comptes, de catalogue et d'API pour les tests.
//! Le « code » de connexion est le nom du compte, et le jeton en découle.

use std::collections::HashMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::{get as on_get, post};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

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

fn id(kind: char, number: usize) -> String {
    format!("{kind}{number:0>21}")
}

/// Adresse du titre numéro `number`.
pub fn uri(number: usize) -> String {
    format!("spotify:track:{}", id('t', number))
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
            "artists": [self.artist(number)], "release_date": "2025-03-01",
        })
    }

    fn track(&self, number: usize) -> Value {
        let mut artists = vec![self.artist(number)];
        if number % 5 == 2 {
            artists.push(self.artist(number + 3));
        }
        json!({
            "type": "track", "id": id('t', number), "uri": uri(number), "name": NAMES[number % NAMES.len()], "artists": artists, "album": self.album(number),
            "duration_ms": if number == 1 { SHORT_MS } else { 170_000 + number as u64 * 7_300 % 120_000 }, "is_playable": true,
        })
    }

    fn tracks(&self, numbers: impl IntoIterator<Item = usize>) -> Vec<Value> {
        numbers.into_iter().map(|number| self.track(number)).collect()
    }

    fn playlist(&self, number: usize, name: &str, owner: &str) -> Value {
        json!({
            "id": id('p', number), "uri": format!("spotify:playlist:{}", id('p', number)), "name": name, "images": self.picture(number + 9),
            "owner": { "id": owner, "display_name": owner }, "collaborative": false,
        })
    }

    fn playlists(&self, me: &str) -> Vec<Value> {
        let mut playlists: Vec<Value> =
            ["Route de nuit", "Pour cuisiner", "Matins lents", "Été en boucle", "Concentration", "À faire écouter à Tom", "Vieux disques"]
                .iter()
                .enumerate()
                .map(|(number, name)| self.playlist(number, name, me))
                .collect();
        // Spotify laisse des trous à la place des playlists retirées.
        playlists.insert(1, Value::Null);
        playlists.push(self.playlist(7, "Sélection du label", "label"));
        playlists
    }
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
}

/// Lien d'invitation de ce Jam.
pub const JAM_LINK: &str = "https://open.spotify.com/socialsession/JamDeTest1234?si=x";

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
        });
        let router = Router::new()
            .route("/api/token", post(token))
            .route("/api/get", on_get(lyrics))
            .route("/image/{number}", on_get(image))
            .route("/social-connect/v2/sessions/{*path}", axum::routing::any(jam))
            .route("/v1/{*path}", axum::routing::any(api))
            .with_state(Arc::clone(&shared));
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { url, players, shared }
    }

    /// Quelqu'un lance un Jam depuis l'application de Spotify.
    pub fn start_jam(&self, host: &str) {
        *self.shared.jam.lock().unwrap() = vec![host.to_owned()];
    }

    pub fn end_jam(&self) {
        self.shared.jam.lock().unwrap().clear();
    }

    /// Appels reçus, sous la forme « compte MÉTHODE chemin ».
    pub fn calls(&self) -> Vec<String> {
        self.shared.calls.lock().unwrap().clone()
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

async fn token(body: String) -> Json<Value> {
    let field = |name: &str| body.split('&').find_map(|part| part.strip_prefix(&format!("{name}="))).map(str::to_owned);
    let name = field("code").or_else(|| Some(field("refresh_token")?.trim_start_matches("refresh-").to_owned())).unwrap();
    Json(json!({ "access_token": format!("token-{name}"), "expires_in": 3600, "refresh_token": format!("refresh-{name}") }))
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
    let path = uri.path().trim_start_matches("/v1/");
    shared.calls.lock().unwrap().push(format!("{name} {method} {path}"));
    let catalog = &shared.catalog;
    if method != Method::GET {
        if path == "me/player/play" {
            play(&shared, name, &serde_json::from_slice(&body).unwrap());
        }
        if path == "me/playlists" {
            return (StatusCode::CREATED, Json(catalog.playlist(20, "Nouvelle", name))).into_response();
        }
        return StatusCode::NO_CONTENT.into_response();
    }
    let parts: Vec<&str> = path.split('/').collect();
    let number = parts.get(1).and_then(|id| id.get(1..)?.parse::<usize>().ok()).unwrap_or(0);
    let answer = match parts.as_slice() {
        ["me"] => json!({ "id": name, "display_name": name, "images": [] }),
        ["me", "player", "recently-played"] => {
            paging(catalog.tracks([0, 1, 0, 2, 3, 6, 7, 8]).into_iter().map(|track| json!({ "track": track })).collect())
        }
        ["me", "top", "tracks"] => paging(catalog.tracks(4..16)),
        ["me", "top", "artists"] => paging((0..7).map(|number| catalog.artist(number)).collect()),
        ["me", "playlists"] => paging(catalog.playlists(name)),
        ["me", "tracks"] => slice(catalog.tracks(0..LIKED).into_iter().map(|track| json!({ "track": track })).collect(), &query),
        ["me", "albums"] => paging((0..5).map(|number| json!({ "album": catalog.album(number) })).collect()),
        ["me", "following"] => json!({ "artists": paging((0..3).map(|number| catalog.artist(number)).collect()) }),
        ["me", "library", "contains"] => query["uris"].split(',').map(|_| false).collect(),
        ["me", "player", "queue"] => json!({ "queue": catalog.tracks(1..9) }),
        ["playlists", _] if number == 7 => catalog.playlist(7, "Sélection du label", "label"),
        ["playlists", _] => catalog.playlists(name).remove(if number == 0 { 0 } else { number + 1 }),
        ["playlists", _, "items"] => slice(catalog.tracks(0..24).into_iter().map(|track| json!({ "item": track })).collect(), &query),
        ["albums", _] => {
            let mut album = catalog.album(number);
            album["tracks"] = paging(catalog.tracks(0..9));
            album
        }
        ["artists", _] => catalog.artist(number),
        ["artists", _, "albums"] => paging((0..6).map(|number| catalog.album(number)).collect()),
        ["search"] => json!({
            "tracks": paging(catalog.tracks(0..4)), "artists": paging((0..4).map(|number| catalog.artist(number)).collect()),
            "albums": paging((0..4).map(|number| catalog.album(number)).collect()), "playlists": paging(vec![Value::Null]),
        }),
        _ => return StatusCode::NOT_FOUND.into_response(),
    };
    Json(answer).into_response()
}

fn play(shared: &Shared, name: &str, order: &Value) {
    let uris: Vec<&str> = order["uris"].as_array().map(|uris| uris.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
    let number = |uri: &str| uri.rsplit(':').next().and_then(|id| id[1..].parse().ok()).unwrap_or(0);
    let tracks = if uris.is_empty() { shared.catalog.tracks(0..24) } else { shared.catalog.tracks(uris.into_iter().map(number)) };
    let start = order["offset"]["uri"].as_str().and_then(|start| tracks.iter().position(|track| track["uri"] == start)).unwrap_or(0);
    let position = Duration::from_millis(order["position_ms"].as_u64().unwrap_or(0));
    let player = shared.players.lock().unwrap().get(name).cloned();
    if let Some(player) = player {
        player.load(tracks, start, position);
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
