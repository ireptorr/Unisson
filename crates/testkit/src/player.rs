//! Prend la place de la page du lecteur : mêmes échanges, sans son.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use unisson_core::Core;

use crate::Spotify;

/// Délai entre l'ordre donné à Spotify et le son.
const LOADING: Duration = Duration::from_millis(150);

struct Playing {
    tracks: Vec<Value>,
    /// Liste d'où viennent les titres, quand ils n'ont pas été donnés un par un.
    context: Option<String>,
    index: usize,
    position: Duration,
    at: Instant,
    paused: bool,
}

impl Playing {
    fn track(&self) -> &Value {
        &self.tracks[self.index]
    }

    fn length(&self) -> Duration {
        Duration::from_millis(self.track()["duration_ms"].as_u64().unwrap())
    }

    fn position(&self) -> Duration {
        let elapsed = if self.paused { Duration::ZERO } else { self.at.elapsed() };
        (self.position + elapsed).min(self.length())
    }

    fn event(&self) -> Value {
        json!({ "event": "state", "state": {
            "paused": self.paused, "position": self.position().as_millis(), "duration": self.length().as_millis(), "shuffle": false, "repeat_mode": 0,
            "context": self.context.as_ref().map(|uri| json!({ "uri": uri })),
            "track_window": { "current_track": self.track(), "next_tracks": self.tracks[self.index + 1..].iter().take(2).collect::<Vec<_>>() },
        } })
    }
}

/// Un fichier de l'ordinateur, que joue la page elle-même.
struct FilePlaying {
    uri: String,
    /// Change à chaque fichier lancé : une fin prévue pour le précédent ne compte plus.
    turn: u64,
    position: Duration,
    at: Instant,
    paused: bool,
}

impl FilePlaying {
    /// Son adresse finit par sa durée, en secondes.
    fn length(&self) -> Duration {
        Duration::from_secs(self.uri.rsplit(':').next().unwrap().parse().unwrap())
    }

    fn position(&self) -> Duration {
        let elapsed = if self.paused { Duration::ZERO } else { self.at.elapsed() };
        (self.position + elapsed).min(self.length())
    }

    fn event(&self, ended: bool) -> Value {
        json!({ "event": "file", "uri": self.uri, "paused": self.paused, "position": self.position().as_millis(),
            "duration": self.length().as_millis(), "ended": ended })
    }
}

#[derive(Default)]
struct Shared {
    file: Mutex<Option<FilePlaying>>,
    /// Derniers réglages du son reçus.
    tuning: Mutex<Value>,
    /// Voix du DJ demandées, dans l'ordre.
    voices: Mutex<Vec<String>>,
    playing: Mutex<Option<Playing>>,
    page: Mutex<Option<mpsc::UnboundedSender<Value>>>,
}

impl Shared {
    fn tell(&self, event: Value) {
        if let Some(page) = &*self.page.lock().unwrap() {
            let _ = page.send(event);
        }
    }

    fn change(&self, change: impl FnOnce(&mut Playing)) {
        let event = {
            let mut playing = self.playing.lock().unwrap();
            let Some(playing) = playing.as_mut() else { return };
            playing.position = playing.position();
            playing.at = Instant::now();
            change(playing);
            playing.event()
        };
        self.tell(event);
    }

    /// Vrai si un fichier joue : l'ordre était pour lui.
    fn change_file(self: &Arc<Self>, change: impl FnOnce(&mut FilePlaying)) -> bool {
        let mut file = self.file.lock().unwrap();
        let Some(playing) = file.as_mut() else { return false };
        playing.position = playing.position();
        playing.at = Instant::now();
        playing.turn += 1;
        change(playing);
        let (event, left, turn) = (playing.event(false), playing.length() - playing.position, playing.turn);
        if !playing.paused {
            let shared = Arc::clone(self);
            tokio::spawn(async move {
                tokio::time::sleep(left).await;
                let mut file = shared.file.lock().unwrap();
                if let Some(playing) = file.as_mut().filter(|playing| playing.turn == turn) {
                    (playing.position, playing.paused) = (playing.length(), true);
                    let event = playing.event(true);
                    drop(file);
                    shared.tell(event);
                }
            });
        }
        drop(file);
        self.tell(event);
        true
    }

    fn step(&self, by: isize) {
        self.change(|playing| {
            playing.index = playing.index.saturating_add_signed(by).min(playing.tracks.len() - 1);
            playing.position = Duration::ZERO;
            playing.paused = false;
        });
    }
}

pub type Players = Arc<Mutex<HashMap<String, FakePlayer>>>;

#[derive(Clone)]
pub struct FakePlayer(Arc<Shared>);

impl FakePlayer {
    pub async fn attach(core: &Core, spotify: &Spotify, name: &str) -> Self {
        let player = Self(Arc::default());
        spotify.players.lock().unwrap().insert(name.to_owned(), player.clone());
        let origin = core.player_page().trim_end_matches("/player").to_owned();
        let address = format!("{}/player-socket?key={}", origin.replacen("http", "ws", 1), core.player_key());
        let shared = Arc::clone(&player.0);
        tokio::spawn(async move {
            // La vraie page se reconnecte et se recharge de la même façon.
            loop {
                converse(&shared, &origin, &address).await;
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        });
        player
    }

    /// Ordre de lecture reçu par Spotify.
    pub fn load(&self, tracks: Vec<Value>, context: Option<String>, index: usize, position: Duration) {
        let shared = Arc::clone(&self.0);
        tokio::spawn(async move {
            tokio::time::sleep(LOADING).await;
            let playing = Playing { tracks, context, index, position, at: Instant::now(), paused: false };
            let event = playing.event();
            *shared.playing.lock().unwrap() = Some(playing);
            shared.tell(event);
        });
    }

    /// Un titre entre dans la file de Spotify.
    pub fn enqueue(&self, track: Value) {
        self.0.change(|playing| playing.tracks.insert(playing.index + 1, track));
    }

    /// La lecture est partie sur un autre appareil : le lecteur se tait.
    pub fn silence(&self) {
        self.0.change(|playing| playing.paused = true);
    }

    /// Titre, position et pause de ce qui sort du lecteur.
    pub fn sound(&self) -> Option<(String, Duration, bool)> {
        if let Some(file) = &*self.0.file.lock().unwrap() {
            return Some((file.uri.clone(), file.position(), file.paused));
        }
        let playing = self.0.playing.lock().unwrap();
        playing.as_ref().map(|playing| (playing.track()["uri"].as_str().unwrap().to_owned(), playing.position(), playing.paused))
    }

    pub fn tuning(&self) -> Value {
        self.0.tuning.lock().unwrap().clone()
    }

    pub fn voices(&self) -> Vec<String> {
        self.0.voices.lock().unwrap().clone()
    }

    /// Le traitement du son n'a pas pu se brancher.
    pub fn sound_failure(&self) {
        self.0.tell(json!({ "event": "sound_failed", "reason": "silence" }));
    }

    /// Touche pause du clavier : le lecteur l'apprend avant l'application.
    pub fn media_key(&self) {
        self.0.change(|playing| playing.paused = !playing.paused);
    }
}

async fn converse(shared: &Arc<Shared>, origin: &str, address: &str) {
    let mut request = address.into_client_request().unwrap();
    request.headers_mut().insert("origin", origin.parse().unwrap());
    let Ok((mut socket, _)) = tokio_tungstenite::connect_async(request).await else { return };
    let (page, mut events) = mpsc::unbounded_channel();
    *shared.page.lock().unwrap() = Some(page);
    loop {
        tokio::select! {
            Some(event) = events.recv() => {
                if socket.send(Message::text(event.to_string())).await.is_err() {
                    return;
                }
            }
            order = socket.next() => {
                let Some(Ok(Message::Text(text))) = order else { return };
                let order: Value = serde_json::from_str(&text).unwrap();
                match order["do"].as_str().unwrap() {
                    "start" => shared.tell(json!({ "event": "token" })),
                    "token" => shared.tell(json!({ "event": "ready", "device": "appareil" })),
                    "pause" | "resume" => {
                        let paused = order["do"] == "pause";
                        if !shared.change_file(|file| file.paused = paused) {
                            shared.change(|playing| playing.paused = paused);
                        }
                    }
                    "seek" => {
                        let position = Duration::from_millis(order["position"].as_u64().unwrap());
                        if !shared.change_file(|file| file.position = position) {
                            shared.change(|playing| playing.position = position);
                        }
                    }
                    "file" => {
                        // La vraie page met Spotify en pause sans le dire.
                        if let Some(playing) = &mut *shared.playing.lock().unwrap() {
                            playing.position = playing.position();
                            playing.paused = true;
                        }
                        let position = Duration::from_millis(order["position"].as_u64().unwrap());
                        let uri = order["uri"].as_str().unwrap().to_owned();
                        let turn = shared.file.lock().unwrap().as_ref().map_or(0, |file| file.turn);
                        *shared.file.lock().unwrap() = Some(FilePlaying { uri, turn, position, at: Instant::now(), paused: false });
                        shared.change_file(|_| {});
                    }
                    "file_stop" => *shared.file.lock().unwrap() = None,
                    "next" => shared.step(1),
                    "previous" => shared.step(-1),
                    "volume" => {}
                    "sound" => *shared.tuning.lock().unwrap() = order["tuning"].clone(),
                    "say" => {
                        let voices = order["voices"].as_array().unwrap().iter().map(|voice| voice.as_str().unwrap().to_owned());
                        shared.voices.lock().unwrap().extend(voices);
                    }
                    // La vraie page décode la vidéo : ici, deux images toutes faites.
                    "canvas" => shared.tell(json!({
                        "event": "frames", "uri": order["uri"], "step": 60, "frames": [crate::spotify::frame(0), crate::spotify::frame(1)],
                    })),
                    "reset" => {
                        *shared.playing.lock().unwrap() = None;
                        return;
                    }
                    other => panic!("ordre inconnu : {other}"),
                }
            }
        }
    }
}
