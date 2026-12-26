//! Le serveur d'amis hébergé chez Cloudflare, sans machine à louer ni à entretenir.
//!
//! Un seul « Durable Object » tient tout : la base SQLite, les connexions et
//! les jams. Les règles sont dans `unisson-social`, les mêmes que sur un ordinateur.
//! Un autre, à part, garde la dernière version de l'application ([`releases`]).
#![cfg(target_arch = "wasm32")]

mod database;
mod releases;

use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use futures_util::{FutureExt, StreamExt, pin_mut, select};
use unisson_protocol::{
    ErrorCode, LOGIN_PATH, LoginRequest, LoginResponse, PROTOCOL_VERSION, SOCKET_PATH, ServerMessage, limits::FRAME_BYTES,
};
use unisson_release::{PACKAGE_PATH, RELEASE_PATH};
use unisson_social::{IdentityError, Store, Verified};
use worker::{
    Delay, DurableObject, Env, Fetch, Headers, Method, Request, RequestInit, RequestRedirect, Response, Result, State, WebSocket,
    WebSocketPair, WebsocketEvent, console_error, durable_object, event, wasm_bindgen, wasm_bindgen_futures::spawn_local,
};

use crate::database::CloudSql;

type Hub = unisson_social::Hub<CloudSql>;

const OBJECT: &str = "SOCIAL";
/// Europe de l'Ouest. L'emplacement est choisi une fois pour toutes, à la première requête.
const REGION: &str = "weur";
const JAM_TICK: Duration = Duration::from_millis(200);
const IDLE_TICK: Duration = Duration::from_secs(10);
/// Temps laissé à un membre déconnecté pour retrouver sa place dans le jam.
const JAM_GRACE: Duration = Duration::from_secs(60);
const SPOTIFY_TIMEOUT: Duration = Duration::from_secs(8);

#[event(fetch)]
async fn fetch(request: Request, env: Env, _context: worker::Context) -> Result<Response> {
    match request.path().as_str() {
        "/health" => Response::ok("ok"),
        LOGIN_PATH | SOCKET_PATH => {
            env.durable_object(OBJECT)?.get_by_name_with_location_hint("main", REGION)?.fetch_with_request(request).await
        }
        RELEASE_PATH | PACKAGE_PATH => {
            env.durable_object(releases::OBJECT)?.get_by_name_with_location_hint("main", REGION)?.fetch_with_request(request).await
        }
        _ => Response::error("introuvable", 404),
    }
}

#[durable_object]
pub struct Social {
    /// `None` si la base n'a pas pu s'ouvrir : chaque requête le dit au lieu de tout arrêter.
    hub: Option<Rc<Hub>>,
    spotify_api: String,
    ticking: Rc<Cell<bool>>,
}

impl DurableObject for Social {
    fn new(state: State, env: Env) -> Self {
        // Remplaçables pour les tests.
        let setting = |name: &str| env.var(name).ok().map(|value| value.to_string());
        let grace = setting("JAM_GRACE_MS").and_then(|text| text.parse().ok()).map_or(JAM_GRACE, Duration::from_millis);
        let hub = Store::open(CloudSql::new(state.storage().sql())).and_then(|store| Hub::new(store, grace));
        Self {
            hub: hub.inspect_err(|error| console_error!("{error}")).ok().map(Rc::new),
            spotify_api: setting("SPOTIFY_API").unwrap_or_else(|| "https://api.spotify.com".to_owned()),
            ticking: Rc::default(),
        }
    }

    async fn fetch(&self, request: Request) -> Result<Response> {
        let Some(hub) = &self.hub else { return refuse(500, ErrorCode::Internal) };
        match (request.method(), request.path().as_str()) {
            (Method::Post, LOGIN_PATH) => self.login(hub, request).await,
            (Method::Get, SOCKET_PATH) => self.socket(hub, &request),
            _ => Response::error("introuvable", 404),
        }
    }
}

fn refuse(status: u16, code: ErrorCode) -> Result<Response> {
    Ok(Response::from_json(&ServerMessage::Error { code })?.with_status(status))
}

impl Social {
    async fn login(&self, hub: &Hub, mut request: Request) -> Result<Response> {
        let body = request.bytes().await?;
        let Some(login) = (body.len() <= FRAME_BYTES).then(|| serde_json::from_slice::<LoginRequest>(&body).ok()).flatten() else {
            return refuse(400, ErrorCode::Invalid);
        };
        if login.protocol != PROTOCOL_VERSION {
            return refuse(426, ErrorCode::OutdatedClient);
        }
        let verified = match self.verify(&login.spotify_token).await {
            Ok(verified) => verified,
            Err(IdentityError::Refused) => return refuse(401, ErrorCode::Unauthorized),
            Err(IdentityError::Unreachable) => return refuse(502, ErrorCode::SpotifyUnreachable),
        };
        match hub.sign_in(&verified) {
            Ok(session) => Response::from_json(&LoginResponse { session }),
            Err(error) => {
                console_error!("{error}");
                refuse(500, ErrorCode::Internal)
            }
        }
    }

    async fn verify(&self, spotify_token: &str) -> std::result::Result<Verified, IdentityError> {
        let ask = async {
            let headers = Headers::new();
            headers.set("Authorization", &format!("Bearer {spotify_token}"))?;
            let mut options = RequestInit::new();
            options.with_headers(headers).with_redirect(RequestRedirect::Manual);
            let request = Request::new_with_init(&format!("{}/v1/me", self.spotify_api), &options)?;
            let mut response = Fetch::Request(request).send().await?;
            Ok::<_, worker::Error>((response.status_code(), response.bytes().await?))
        };
        let ask = ask.fuse();
        pin_mut!(ask);
        let answer = select! {
            answer = ask => answer,
            () = Delay::from(SPOTIFY_TIMEOUT).fuse() => Err("délai dépassé".into()),
        };
        let (status, body) = answer.map_err(|error| {
            console_error!("Spotify injoignable : {error}");
            IdentityError::Unreachable
        })?;
        Verified::from_spotify(status, &body)
    }

    fn socket(&self, hub: &Rc<Hub>, request: &Request) -> Result<Response> {
        // La session voyage dans un en-tête qu'une page web ne peut pas poser : aucun site tiers ne se connecte ici.
        let header = request.headers().get("Authorization")?;
        let Some(session) = header.as_deref().and_then(|value| value.strip_prefix("Bearer ")) else {
            return refuse(401, ErrorCode::Unauthorized);
        };
        let user = match hub.resume(session) {
            Ok(Some(user)) => user,
            Ok(None) => return refuse(401, ErrorCode::Unauthorized),
            Err(error) => {
                console_error!("{error}");
                return refuse(500, ErrorCode::Internal);
            }
        };
        let pair = WebSocketPair::new()?;
        pair.server.accept()?;
        spawn_local(converse(Rc::clone(hub), user, pair.server));
        self.keep_time(hub);
        Response::from_websocket(pair.client)
    }

    /// Fait avancer les jams tant que quelqu'un est là.
    fn keep_time(&self, hub: &Rc<Hub>) {
        if self.ticking.replace(true) {
            return;
        }
        let (hub, ticking) = (Rc::clone(hub), Rc::clone(&self.ticking));
        spawn_local(async move {
            let mut idle = Duration::ZERO;
            loop {
                Delay::from(JAM_TICK).await;
                idle += JAM_TICK;
                if hub.has_jams() || idle >= IDLE_TICK {
                    idle = Duration::ZERO;
                    hub.tick();
                    if !hub.has_jams() && !hub.has_connections() {
                        break;
                    }
                }
            }
            ticking.set(false);
        });
    }
}

async fn converse(hub: Rc<Hub>, user: String, socket: WebSocket) {
    let events = match socket.events() {
        Ok(events) => events.fuse(),
        Err(error) => return console_error!("{error}"),
    };
    let (id, mut outbox) = match hub.connect(user) {
        Ok(connected) => connected,
        Err(error) => return console_error!("{error}"),
    };
    pin_mut!(events);
    loop {
        select! {
            text = outbox.recv().fuse() => {
                let Some(text) = text else { break };
                if socket.send_with_str(&text).is_err() {
                    break;
                }
            }
            event = events.next() => match event {
                Some(Ok(WebsocketEvent::Message(message))) => {
                    if let Some(text) = message.text() {
                        hub.receive(id, &text);
                    }
                }
                _ => break,
            },
        }
    }
    hub.disconnect(id);
    // Déjà fermée de l'autre côté le plus souvent : l'échec est sans conséquence.
    let _ = socket.close(Some(1000), Some("au revoir"));
}
