use std::sync::Arc;
use std::time::Duration;

use axum::Router;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{DefaultBodyLimit, Json, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use futures_util::{SinkExt, StreamExt};
use unisson_protocol::limits::FRAME_BYTES;
use unisson_protocol::{ErrorCode, LOGIN_PATH, LoginRequest, LoginResponse, PROTOCOL_VERSION, SOCKET_PATH, ServerMessage};

use unisson_social::database::DatabaseError;
use unisson_social::{IdentityError, Sqlite};

use crate::identity::Identity;

type Hub = unisson_social::Hub<Sqlite>;

/// Garde la connexion ouverte à travers les proxys.
const PING_EVERY: Duration = Duration::from_secs(20);
const SEND_TIMEOUT: Duration = Duration::from_secs(10);

struct App {
    hub: Arc<Hub>,
    identity: Identity,
}

pub fn router(hub: Arc<Hub>, identity: Identity) -> Router {
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .route(LOGIN_PATH, post(login))
        .route(SOCKET_PATH, get(socket))
        .layer(DefaultBodyLimit::max(FRAME_BYTES))
        .with_state(Arc::new(App { hub, identity }))
}

fn refuse(status: StatusCode, code: ErrorCode) -> Response {
    (status, Json(ServerMessage::Error { code })).into_response()
}

fn internal(error: &DatabaseError) -> Response {
    tracing::error!(%error, "base inaccessible");
    refuse(StatusCode::INTERNAL_SERVER_ERROR, ErrorCode::Internal)
}

async fn login(State(app): State<Arc<App>>, Json(request): Json<LoginRequest>) -> Response {
    if request.protocol != PROTOCOL_VERSION {
        return refuse(StatusCode::UPGRADE_REQUIRED, ErrorCode::OutdatedClient);
    }
    let verified = match app.identity.verify(&request.spotify_token).await {
        Ok(verified) => verified,
        Err(IdentityError::Refused) => return refuse(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
        Err(IdentityError::Unreachable) => return refuse(StatusCode::BAD_GATEWAY, ErrorCode::SpotifyUnreachable),
    };
    match app.hub.sign_in(&verified) {
        Ok(session) => Json(LoginResponse { session }).into_response(),
        Err(error) => internal(&error),
    }
}

async fn socket(State(app): State<Arc<App>>, headers: HeaderMap, upgrade: WebSocketUpgrade) -> Response {
    // La session voyage dans un en-tête qu'une page web ne peut pas poser : aucun site tiers ne se connecte ici.
    let session = headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok()).and_then(|value| value.strip_prefix("Bearer "));
    let Some(session) = session else { return refuse(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized) };
    match app.hub.resume(session) {
        Ok(Some(user)) => {
            let hub = Arc::clone(&app.hub);
            upgrade.max_message_size(FRAME_BYTES).on_upgrade(move |socket| converse(hub, user, socket))
        }
        Ok(None) => refuse(StatusCode::UNAUTHORIZED, ErrorCode::Unauthorized),
        Err(error) => internal(&error),
    }
}

async fn converse(hub: Arc<Hub>, user: String, socket: WebSocket) {
    let (id, mut outbox) = match hub.connect(user) {
        Ok(connected) => connected,
        Err(error) => {
            tracing::error!(%error, "connexion refusée");
            return;
        }
    };
    let (mut sink, mut stream) = socket.split();
    let mut ping = tokio::time::interval(PING_EVERY);

    loop {
        let outgoing = tokio::select! {
            next = outbox.recv() => match next {
                Some(text) => Message::Text(text.as_ref().into()),
                None => break,
            },
            _ = ping.tick() => Message::Ping(Vec::new().into()),
            incoming = stream.next() => {
                let Some(Ok(incoming)) = incoming else { break };
                match incoming {
                    Message::Text(text) => hub.receive(id, &text),
                    Message::Close(_) => break,
                    _ => {}
                }
                continue;
            }
        };
        if !matches!(tokio::time::timeout(SEND_TIMEOUT, sink.send(outgoing)).await, Ok(Ok(()))) {
            break;
        }
    }
    hub.disconnect(id);
    let _ = tokio::time::timeout(SEND_TIMEOUT, sink.close()).await;
}
