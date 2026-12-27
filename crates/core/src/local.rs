//! Serveur local : la page du lecteur, sa WebSocket et le retour de connexion de Spotify.
//!
//! N'importe quel site ouvert dans un navigateur peut viser `127.0.0.1`. Trois
//! barrières : l'hôte demandé (contre le DNS rebinding), l'origine de la page,
//! et une clé tirée à chaque lancement que seule notre vue web reçoit.

use std::sync::Arc;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, Request, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::StreamExt;
use serde::Deserialize;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

use crate::conductor::Input;
use crate::files::Files;
use crate::player::{PageEvent, PageOrder};
use crate::spotify::{Auth, Error};

pub const FOCUS_PATH: &str = "/focus";
/// Un site ne peut pas poser cet en-tête sans notre accord.
pub const FOCUS_HEADER: &str = "x-unisson";
/// Seul chemin de retour que Spotify accepte pour la connexion des Jams.
pub const JAM_LOGIN_PATH: &str = "/login";
const ORDERS: usize = 64;

struct Local {
    auth: Arc<Auth>,
    jam_auth: Arc<Auth>,
    files: Arc<Files>,
    inputs: mpsc::UnboundedSender<Input>,
    origin: String,
    key: String,
    policy: HeaderValue,
}

impl Local {
    fn tell(&self, input: Input) {
        // Le chef d'orchestre ne s'arrête qu'avec toute l'application.
        let _ = self.inputs.send(input);
    }
}

fn content_policy(origin: &str) -> String {
    let socket = origin.replacen("http", "ws", 1);
    [
        "default-src 'none'",
        // Le traitement du son, en WebAssembly dans un fil audio, sert aussi aux fichiers de l'ordinateur.
        "script-src 'self' 'wasm-unsafe-eval' blob: https://sdk.scdn.co",
        "frame-src https://sdk.scdn.co",
        "style-src 'unsafe-inline'",
        "img-src https: data:",
        "media-src 'self' https: blob:",
        &format!("connect-src {socket} https://*.spotify.com wss://*.spotify.com https://*.scdn.co"),
        "base-uri 'none'",
        "form-action 'none'",
        "frame-ancestors 'none'",
    ]
    .join("; ")
}

pub async fn serve(
    listener: TcpListener,
    origin: String,
    key: String,
    auth: Arc<Auth>,
    jam_auth: Arc<Auth>,
    files: Arc<Files>,
    inputs: mpsc::UnboundedSender<Input>,
) {
    let policy = HeaderValue::from_str(&content_policy(&origin)).expect("politique écrite en ASCII");
    let local = Arc::new(Local { auth, jam_auth, files, inputs, origin, key, policy });
    let script = || async { ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8")], include_str!("../page/player.js")) };
    let router = Router::new()
        .route("/player", get(|| async { Html(include_str!("../page/player.html")) }))
        .route("/player.js", get(script))
        .route("/player-socket", get(player_socket))
        .route("/file", get(file))
        .route("/callback", get(callback))
        .route(JAM_LOGIN_PATH, get(jam_callback))
        .route(FOCUS_PATH, post(focus))
        .layer(middleware::from_fn_with_state(Arc::clone(&local), guard))
        .with_state(local);
    if let Err(error) = axum::serve(listener, router).await {
        tracing::error!(%error, "serveur local arrêté");
    }
}

async fn guard(State(local): State<Arc<Local>>, request: Request, next: Next) -> Response {
    let host = request.headers().get(header::HOST).and_then(|host| host.to_str().ok());
    if host != local.origin.strip_prefix("http://") {
        return StatusCode::MISDIRECTED_REQUEST.into_response();
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CONTENT_SECURITY_POLICY, local.policy.clone());
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-cache"));
    response
}

async fn focus(State(local): State<Arc<Local>>, headers: HeaderMap) -> StatusCode {
    if !headers.contains_key(FOCUS_HEADER) {
        return StatusCode::FORBIDDEN;
    }
    local.tell(Input::Focus);
    StatusCode::NO_CONTENT
}

#[derive(Deserialize)]
struct Callback {
    code: Option<String>,
    state: Option<String>,
}

async fn callback(State(local): State<Arc<Local>>, Query(callback): Query<Callback>) -> Response {
    finish_login(&local, &local.auth, callback, Input::LoggedIn).await
}

async fn jam_callback(State(local): State<Arc<Local>>, Query(callback): Query<Callback>) -> Response {
    finish_login(&local, &local.jam_auth, callback, Input::SpotifyJamLoggedIn).await
}

async fn finish_login(local: &Local, auth: &Auth, callback: Callback, done: Input) -> Response {
    let outcome = match (callback.code, callback.state) {
        (Some(code), Some(state)) => auth.finish(&code, &state).await,
        _ => Err(Error::Forbidden),
    };
    let (status, message) = match outcome {
        Ok(()) => {
            local.tell(done);
            local.tell(Input::Focus);
            (StatusCode::OK, "Compte connecté. Tu peux fermer cet onglet et revenir dans Unisson.")
        }
        Err(error) => {
            tracing::warn!(%error, "connexion refusée");
            (StatusCode::BAD_REQUEST, "La connexion n'a pas abouti. Relance-la depuis Unisson.")
        }
    };
    let page = format!(
        "<!doctype html><html lang=\"fr\"><meta charset=\"utf-8\"><title>Unisson</title>\
         <body style=\"display:grid;place-items:center;height:90vh;background:#1a151f;color:#f5efe8;font:18px system-ui\"><p>{message}</p></body></html>"
    );
    (status, Html(page)).into_response()
}

#[derive(Deserialize)]
struct Key {
    key: String,
}

#[derive(Deserialize)]
struct Wanted {
    key: String,
    uri: String,
}

/// Un fichier de musique de cet ordinateur, morceau par morceau, pour la page du lecteur seulement.
async fn file(State(local): State<Arc<Local>>, Query(wanted): Query<Wanted>, headers: HeaderMap) -> Response {
    if wanted.key != local.key {
        return StatusCode::FORBIDDEN.into_response();
    }
    let range = headers.get(header::RANGE).and_then(|range| range.to_str().ok()).map(str::to_owned);
    let files = Arc::clone(&local.files);
    let read = tokio::task::spawn_blocking(move || files.read(&wanted.uri, range.as_deref())).await;
    let Some(part) = read.ok().flatten().filter(|part| !part.bytes.is_empty()) else { return StatusCode::NOT_FOUND.into_response() };
    let place = format!("bytes {}-{}/{}", part.from, part.from + part.bytes.len() as u64 - 1, part.size);
    let headers =
        [(header::CONTENT_TYPE, part.kind.to_owned()), (header::ACCEPT_RANGES, "bytes".to_owned()), (header::CONTENT_RANGE, place)];
    (StatusCode::PARTIAL_CONTENT, headers, part.bytes).into_response()
}

async fn player_socket(
    State(local): State<Arc<Local>>,
    Query(given): Query<Key>,
    headers: HeaderMap,
    upgrade: WebSocketUpgrade,
) -> Response {
    let origin = headers.get(header::ORIGIN).and_then(|origin| origin.to_str().ok());
    if origin != Some(&local.origin) || given.key != local.key {
        return StatusCode::FORBIDDEN.into_response();
    }
    upgrade.on_upgrade(move |socket| converse(local, socket))
}

async fn converse(local: Arc<Local>, mut socket: WebSocket) {
    let (orders, mut outbox) = mpsc::channel::<PageOrder>(ORDERS);
    local.tell(Input::PageOpened(orders));
    loop {
        tokio::select! {
            incoming = socket.next() => match incoming {
                Some(Ok(Message::Text(text))) => match serde_json::from_str::<PageEvent>(&text) {
                    Ok(event) => local.tell(Input::Page(event)),
                    Err(error) => tracing::error!(%error, "événement du lecteur illisible"),
                },
                Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                Some(Ok(_)) => {}
            },
            order = outbox.recv() => {
                // Une page plus récente a pris la place.
                let Some(order) = order else { break };
                let Ok(text) = serde_json::to_string(&order) else { continue };
                if socket.send(Message::text(text)).await.is_err() {
                    break;
                }
            }
        }
    }
}
