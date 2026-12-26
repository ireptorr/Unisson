//! Le vrai serveur, un faux Spotify et de vraies connexions WebSocket.
//!
//! Avec `UNISSON_TEST_SERVER=127.0.0.1:8787`, les mêmes tests visent un serveur
//! déjà lancé, comme celui de Cloudflare : voir `crates/worker/README.md`.
#![allow(clippy::unwrap_used)]

use std::sync::Once;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::Json;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use futures_util::{SinkExt, StreamExt};
use tokio::net::{TcpListener, TcpStream};
use tokio_tungstenite::tungstenite::Message as Frame;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};
use unisson_protocol::*;
use unisson_server::{Config, serve};

struct Server {
    address: String,
    /// Distingue les comptes de chaque test quand ils partagent un serveur.
    test: String,
}

struct Client {
    socket: WebSocketStream<MaybeTlsStream<TcpStream>>,
    id: String,
    code: String,
}

async fn local() -> (TcpListener, String) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap().to_string();
    (listener, address)
}

/// Port du faux Spotify quand le serveur testé est lancé à part.
const SPOTIFY_PORT: u16 = 8799;

/// Le jeton « tok-lea » appartient au compte « lea » ; les autres sont refusés.
async fn me(headers: HeaderMap) -> Result<Json<serde_json::Value>, StatusCode> {
    let name = headers["authorization"].to_str().unwrap().strip_prefix("Bearer tok-").ok_or(StatusCode::UNAUTHORIZED)?;
    Ok(Json(serde_json::json!({ "id": name, "display_name": name, "images": [] })))
}

fn spotify(listener: TcpListener) -> impl Future<Output = std::io::Result<()>> {
    axum::serve(listener, axum::Router::new().route("/v1/me", get(me))).into_future()
}

async fn start(jam_grace: Duration) -> Server {
    static TESTS: AtomicU32 = AtomicU32::new(0);
    let started = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis();
    let test = format!("{started}-{}", TESTS.fetch_add(1, Ordering::Relaxed));
    if let Ok(address) = std::env::var("UNISSON_TEST_SERVER") {
        // Un seul faux Spotify pour tous les tests, sur son propre fil : chaque test a son exécuteur.
        static SPOTIFY: Once = Once::new();
        SPOTIFY.call_once(|| {
            let listener = std::net::TcpListener::bind(("127.0.0.1", SPOTIFY_PORT)).unwrap();
            listener.set_nonblocking(true).unwrap();
            std::thread::spawn(|| {
                let runtime = tokio::runtime::Runtime::new().unwrap();
                runtime.block_on(async { spotify(TcpListener::from_std(listener).unwrap()).await }).unwrap();
            });
        });
        return Server { address, test };
    }
    let (listener, spotify_address) = local().await;
    tokio::spawn(spotify(listener));
    let (listener, address) = local().await;
    let config = Config { database: ":memory:".into(), spotify_api: format!("http://{spotify_address}"), jam_grace };
    tokio::spawn(serve(listener, config, std::future::pending()));
    Server { address, test }
}

impl Server {
    async fn login(&self, token: &str) -> reqwest::Response {
        let request = LoginRequest { protocol: PROTOCOL_VERSION, spotify_token: token.into() };
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .post(format!("http://{}{LOGIN_PATH}", self.address))
            .json(&request)
            .send()
            .await
            .unwrap()
    }

    async fn session(&self, name: &str) -> String {
        self.login(&format!("tok-{name}-{}", self.test)).await.json::<LoginResponse>().await.unwrap().session
    }

    async fn open(&self, session: &str) -> (Client, ServerMessage) {
        let mut request = format!("ws://{}{SOCKET_PATH}", self.address).into_client_request().unwrap();
        request.headers_mut().insert("authorization", format!("Bearer {session}").parse().unwrap());
        let (socket, _) = tokio_tungstenite::connect_async(request).await.unwrap();
        let mut client = Client { socket, id: String::new(), code: String::new() };
        let ready = client.next().await;
        let ServerMessage::Ready { me, friend_code, .. } = &ready else { panic!("{ready:?}") };
        (client.id, client.code) = (me.id.clone(), friend_code.clone());
        (client, ready)
    }

    async fn client(&self, name: &str) -> Client {
        self.open(&self.session(name).await).await.0
    }

    async fn friends(&self) -> (Client, Client) {
        let (mut lea, mut tom) = (self.client("lea").await, self.client("tom").await);
        lea.send(ClientMessage::AddFriend { code: tom.code.clone() }).await;
        tom.wait(|message| matches!(message, ServerMessage::Friends { incoming, .. } if incoming.len() == 1)).await;
        tom.send(ClientMessage::AcceptFriend { user: lea.id.clone() }).await;
        for client in [&mut lea, &mut tom] {
            client
                .wait(|message| matches!(message, ServerMessage::Friends { friends, .. } if friends.len() == 1 && friends[0].online))
                .await;
        }
        (lea, tom)
    }
}

impl Client {
    async fn send(&mut self, message: ClientMessage) {
        self.socket.send(Frame::text(serde_json::to_string(&message).unwrap())).await.unwrap();
    }

    async fn next(&mut self) -> ServerMessage {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(5), self.socket.next()).await.expect("aucun message").unwrap().unwrap();
            if let Frame::Text(text) = frame {
                return serde_json::from_str(&text).unwrap();
            }
        }
    }

    async fn wait(&mut self, wanted: impl Fn(&ServerMessage) -> bool) -> ServerMessage {
        loop {
            let message = self.next().await;
            if wanted(&message) {
                return message;
            }
        }
    }

    async fn error(&mut self) -> ErrorCode {
        let ServerMessage::Error { code } = self.wait(|message| matches!(message, ServerMessage::Error { .. })).await else {
            unreachable!()
        };
        code
    }

    async fn jam(&mut self) -> Option<JamState> {
        let ServerMessage::Jam { jam } = self.wait(|message| matches!(message, ServerMessage::Jam { .. })).await else { unreachable!() };
        jam
    }
}

fn track(letter: char, duration_ms: u64) -> Track {
    Track {
        uri: format!("spotify:track:{}", String::from(letter).repeat(22)),
        name: letter.into(),
        artists: "x".into(),
        image: None,
        duration_ms,
    }
}

const GRACE: Duration = Duration::from_secs(60);

#[tokio::test]
async fn seul_un_vrai_compte_spotify_ouvre_une_session() {
    let server = start(GRACE).await;
    assert_eq!(server.login("faux").await.status(), 401);
    let request = format!("ws://{}{SOCKET_PATH}", server.address);
    assert!(tokio_tungstenite::connect_async(request).await.is_err(), "sans session, pas de connexion");
}

#[tokio::test]
async fn l_activite_arrive_aux_amis_et_respecte_la_vie_privee() {
    let server = start(GRACE).await;
    let (mut lea, mut tom) = server.friends().await;
    lea.send(ClientMessage::SetActivity { track: Some(track('a', 60_000)), playing: true }).await;
    let is_playing = |message: &ServerMessage| matches!(message, ServerMessage::FriendUpdate { friend } if friend.activity.as_ref().is_some_and(|a| a.playing && a.track.name == "a"));
    tom.wait(is_playing).await;

    lea.send(ClientMessage::SetSharing { enabled: false }).await;
    tom.wait(|message| matches!(message, ServerMessage::FriendUpdate { friend } if friend.activity.is_none())).await;
    lea.send(ClientMessage::SetActivity { track: Some(track('b', 60_000)), playing: true }).await;
    lea.send(ClientMessage::SetSharing { enabled: true }).await;
    let ServerMessage::FriendUpdate { friend } = tom.next().await else { panic!() };
    assert_eq!(friend.activity, None, "rien de ce qui a été écouté en privé ne ressort");

    lea.send(ClientMessage::SetActivity { track: Some(track('a', 60_000)), playing: true }).await;
    tom.wait(is_playing).await;
    drop(lea);
    tom.wait(|message| matches!(message, ServerMessage::FriendUpdate { friend } if !friend.online && friend.activity.as_ref().is_some_and(|a| !a.playing))).await;
}

#[tokio::test]
async fn les_messages_ne_passent_qu_entre_amis() {
    let server = start(GRACE).await;
    let (mut lea, tom) = server.friends().await;
    let mut eve = server.client("eve").await;
    let body = MessageBody::Text { text: "écoute ça".into() };
    eve.send(ClientMessage::SendMessage { to: lea.id.clone(), body: body.clone() }).await;
    assert_eq!(eve.error().await, ErrorCode::NotFriends);
    eve.send(ClientMessage::History { friend: lea.id.clone(), before: None }).await;
    assert_eq!(eve.error().await, ErrorCode::NotFriends);

    // Tom est absent : il retrouve le message, non lu, en revenant.
    drop(tom);
    let to = server.client("tom").await.id;
    lea.send(ClientMessage::SendMessage { to: to.clone(), body: body.clone() }).await;
    let ServerMessage::Message { message } = lea.wait(|m| matches!(m, ServerMessage::Message { .. })).await else { unreachable!() };
    let session = server.session("tom").await;
    let (mut tom, ready) = server.open(&session).await;
    let ServerMessage::Ready { conversations, .. } = ready else { unreachable!() };
    assert_eq!((conversations[0].unread, &conversations[0].last.body), (1, &body));
    tom.send(ClientMessage::MarkRead { friend: lea.id.clone(), up_to: message.id }).await;
    tom.wait(|m| matches!(m, ServerMessage::Read { .. })).await;
    let (_, ready) = server.open(&session).await;
    let ServerMessage::Ready { conversations, .. } = ready else { unreachable!() };
    assert_eq!(conversations[0].unread, 0);
}

#[tokio::test]
async fn un_jam_partage_lecture_et_file() {
    let server = start(GRACE).await;
    let (mut lea, mut tom) = server.friends().await;
    lea.send(ClientMessage::CreateJam { track: Some(track('a', 1_500)), position_ms: 0, paused: false }).await;
    let code = lea.jam().await.unwrap().code;
    tom.send(ClientMessage::JoinJam { code }).await;
    let joined = tom.jam().await.unwrap();
    assert_eq!((joined.members.len(), joined.playback.unwrap().track.name.as_str()), (2, "a"));

    tom.send(ClientMessage::Jam { action: JamAction::Pause }).await;
    assert_eq!(tom.error().await, ErrorCode::HostOnly);
    tom.send(ClientMessage::Jam { action: JamAction::Enqueue { track: track('b', 60_000) } }).await;
    assert_eq!(tom.jam().await.unwrap().queue.len(), 1);

    // Le serveur enchaîne de lui-même à la fin du premier titre.
    let next = tom.jam().await.unwrap();
    assert_eq!((next.playback.unwrap().track.name.as_str(), next.queue.len()), ("b", 0));

    lea.send(ClientMessage::LeaveJam).await;
    assert_eq!(tom.jam().await.unwrap().host, tom.id, "la main passe à qui reste");
}

#[tokio::test]
async fn une_coupure_courte_ne_fait_pas_quitter_le_jam() {
    let server = start(Duration::from_millis(600)).await;
    let session = server.session("lea").await;
    let (mut lea, _) = server.open(&session).await;
    let mut tom = server.client("tom").await;
    lea.send(ClientMessage::CreateJam { track: None, position_ms: 0, paused: true }).await;
    let code = lea.jam().await.unwrap().code;
    tom.send(ClientMessage::JoinJam { code }).await;
    tom.jam().await;

    drop(lea);
    tokio::time::sleep(Duration::from_millis(100)).await;
    let (lea, ready) = server.open(&session).await;
    let ServerMessage::Ready { jam, .. } = ready else { unreachable!() };
    assert_eq!(jam.unwrap().members.len(), 2);

    drop(lea);
    assert_eq!(tom.jam().await.unwrap().members.len(), 1, "passé le délai, la place est rendue");
}

#[tokio::test]
async fn supprimer_son_compte_previent_les_amis_et_ferme_la_session() {
    let server = start(GRACE).await;
    let (mut lea, mut tom) = server.friends().await;
    lea.send(ClientMessage::DeleteAccount).await;
    lea.wait(|message| matches!(message, ServerMessage::Deleted)).await;
    tom.wait(|message| matches!(message, ServerMessage::Friends { friends, .. } if friends.is_empty())).await;
    let ServerMessage::Ready { friends, .. } = server.open(&server.session("lea").await).await.1 else { unreachable!() };
    assert!(friends.is_empty());
}

#[tokio::test]
async fn les_messages_illisibles_et_les_rafales_sont_freines() {
    let server = start(GRACE).await;
    let mut lea = server.client("lea").await;
    lea.socket.send(Frame::text("{\"type\":\"inconnu\"}")).await.unwrap();
    assert_eq!(lea.error().await, ErrorCode::Invalid);
    for at in 0..60 {
        lea.send(ClientMessage::Ping { at }).await;
    }
    assert_eq!(lea.error().await, ErrorCode::TooFast);
}
