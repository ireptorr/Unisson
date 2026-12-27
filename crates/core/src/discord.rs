//! Le titre en cours sur le profil Discord, comme le fait Discord avec l'appli Spotify.
//!
//! L'application Discord de l'ordinateur écoute sur un canal local. On ne s'y connecte que s'il y a
//! quelque chose à montrer, et elle efface tout d'elle-même quand Unisson se ferme.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::sync::{mpsc, watch};
use tokio::time::Instant;

use crate::social::now_ms;
use crate::spotify::model::Track;
use crate::state::State;

/// L'application « Unisson » déclarée chez Discord. Ce numéro est public : Discord le montre avec chaque activité.
const APPLICATION: &str = "1586757479499304972";
const NAME: &str = "Unisson";
/// Discord tient un canal par exemplaire ouvert, du premier au dixième.
const PIPES: u8 = 10;

const HANDSHAKE: u32 = 0;
const FRAME: u32 = 1;
const CLOSE: u32 = 2;
const PING: u32 = 3;
const PONG: u32 = 4;
const MAX_FRAME: u32 = 1024 * 1024;

/// « Écoute », et non « Joue à ».
const LISTENING: u8 = 2;
/// La liste des membres montre le titre plutôt que le nom de l'application.
const SHOW_DETAILS: u8 = 2;
const MIN_TEXT: usize = 2;
const MAX_TEXT: usize = 128;
const MAX_URL: usize = 256;

const ANSWER: Duration = Duration::from_secs(10);
/// Discord fermé ou pas encore lancé : on repasse sans insister.
const RETRY: Duration = Duration::from_secs(15);
/// Le temps qu'un changement de titre se stabilise.
const SETTLE: Duration = Duration::from_millis(600);
/// Entre deux titres, le lecteur se croit parfois en pause un instant.
const SETTLE_SILENCE: Duration = Duration::from_millis(1500);
/// Discord ignore au-delà de cinq annonces en vingt secondes.
const GAP: Duration = Duration::from_secs(4);
/// Un écart plus petit vient des arrondis, pas d'un déplacement dans le titre.
const DRIFT_MS: u64 = 2000;

#[derive(Debug, Clone, PartialEq, Eq)]
struct Activity {
    track: Track,
    start_ms: u64,
    end_ms: u64,
}

impl Activity {
    /// Ce que Discord doit montrer. `None` en pause, sans titre, ou si l'utilisateur ne veut pas.
    fn of(state: &State) -> Option<Self> {
        let player = &state.player;
        let track =
            player.track.as_ref().filter(|_| state.session.preferences.discord && !state.session.preferences.private && !player.paused)?;
        let now = std::time::Instant::now();
        let millis = |time: Duration| u64::try_from(time.as_millis()).unwrap_or(u64::MAX);
        let start_ms = now_ms().saturating_sub(millis(player.position_at(now).div_f32(player.speed())));
        let end_ms = start_ms.saturating_add(millis(player.duration.div_f32(player.speed())));
        Some(Self { track: track.clone(), start_ms, end_ms })
    }

    fn same(&self, other: &Self) -> bool {
        self.track.uri == other.track.uri
            && self.start_ms.abs_diff(other.start_ms) <= DRIFT_MS
            && self.end_ms.abs_diff(other.end_ms) <= DRIFT_MS
    }

    fn payload(&self) -> Value {
        let track = &self.track;
        let mut activity = json!({
            "name": NAME,
            "type": LISTENING,
            "status_display_type": SHOW_DETAILS,
            "instance": false,
        });
        let mut put = |key: &str, value: Option<Value>| {
            if let Some(value) = value {
                activity[key] = value;
            }
        };
        put("details", text(&track.name));
        put("state", text(&track.artist_names()));
        if self.end_ms > self.start_ms {
            put("timestamps", Some(json!({ "start": self.start_ms / 1000, "end": self.end_ms / 1000 })));
        }
        if let Some(image) = track.image.as_deref().and_then(address) {
            let mut assets = json!({ "large_image": image });
            if let Some(album) = track.album.as_ref().and_then(|album| text(&album.name)) {
                assets["large_text"] = album;
            }
            put("assets", Some(assets));
        }
        if let Some(link) = web(&track.uri) {
            put("details_url", Some(json!(link)));
            put("buttons", Some(json!([{ "label": "Écouter sur Spotify", "url": link }])));
        }
        if !track.is_episode()
            && let Some(id) = track.artists.first().and_then(|artist| artist.id.as_deref())
        {
            put("state_url", web(&format!("spotify:artist:{id}")).map(Value::from));
        }
        activity
    }
}

/// Discord refuse toute l'activité si un seul texte est trop court ou trop long.
fn text(text: &str) -> Option<Value> {
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let mut kept = String::new();
    let mut length = 0;
    for letter in text.chars() {
        length += letter.len_utf16();
        if length > MAX_TEXT {
            break;
        }
        kept.push(letter);
    }
    // Un titre d'une lettre est complété par un caractère invisible.
    while kept.encode_utf16().count() < MIN_TEXT {
        kept.push('\u{200b}');
    }
    Some(kept.into())
}

fn address(url: &str) -> Option<&str> {
    (url.starts_with("https://") && url.len() <= MAX_URL).then_some(url)
}

/// Page web d'un titre, d'un épisode ou d'un artiste. Un fichier de l'ordinateur n'en a pas.
fn web(uri: &str) -> Option<String> {
    let (kind, id) = uri.strip_prefix("spotify:")?.split_once(':')?;
    let known = matches!(kind, "track" | "episode" | "artist") && !id.is_empty() && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
    known.then(|| format!("https://open.spotify.com/{kind}/{id}"))
}

/// Les endroits où Discord peut écouter sur cet ordinateur.
pub fn pipes() -> Vec<PathBuf> {
    let folders: Vec<PathBuf> = if cfg!(windows) {
        vec![r"\\.\pipe".into()]
    } else {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
        let flatpak = runtime.as_ref().map(|folder| folder.join("app/com.discordapp.Discord"));
        let temporary = Some(std::env::temp_dir());
        [runtime, flatpak, temporary].into_iter().flatten().collect()
    };
    folders.iter().flat_map(|folder| (0..PIPES).map(move |pipe| folder.join(format!("discord-ipc-{pipe}")))).collect()
}

trait Pipe: AsyncRead + AsyncWrite + Send + Unpin {}
impl<T: AsyncRead + AsyncWrite + Send + Unpin> Pipe for T {}

#[cfg(windows)]
async fn connect(path: &Path) -> io::Result<Box<dyn Pipe>> {
    Ok(Box::new(tokio::net::windows::named_pipe::ClientOptions::new().open(path)?))
}

#[cfg(unix)]
async fn connect(path: &Path) -> io::Result<Box<dyn Pipe>> {
    Ok(Box::new(tokio::net::UnixStream::connect(path).await?))
}

async fn write(pipe: &mut (impl AsyncWrite + Unpin), kind: u32, body: &[u8]) -> io::Result<()> {
    let length = u32::try_from(body.len()).map_err(io::Error::other)?;
    let mut frame = Vec::with_capacity(8 + body.len());
    frame.extend(kind.to_le_bytes());
    frame.extend(length.to_le_bytes());
    frame.extend(body);
    pipe.write_all(&frame).await?;
    pipe.flush().await
}

async fn read(pipe: &mut (impl AsyncRead + Unpin)) -> io::Result<(u32, Vec<u8>)> {
    let kind = pipe.read_u32_le().await?;
    let length = pipe.read_u32_le().await?;
    if length > MAX_FRAME {
        return Err(io::Error::other("réponse de Discord démesurée"));
    }
    let mut body = vec![0; length as usize];
    pipe.read_exact(&mut body).await?;
    Ok((kind, body))
}

/// Le premier Discord qui répond.
async fn open(pipes: &[PathBuf]) -> Option<Box<dyn Pipe>> {
    for path in pipes {
        let Ok(mut pipe) = connect(path).await else { continue };
        let greeting = json!({ "v": 1, "client_id": APPLICATION }).to_string();
        let greeted = tokio::time::timeout(ANSWER, async {
            write(&mut pipe, HANDSHAKE, greeting.as_bytes()).await?;
            read(&mut pipe).await
        });
        match greeted.await {
            Ok(Ok((FRAME, _))) => return Some(pipe),
            Ok(Ok((_, body))) => tracing::warn!(answer = %String::from_utf8_lossy(&body), "Discord refuse la connexion"),
            Ok(Err(error)) => tracing::debug!(%error, "Discord a raccroché"),
            Err(_) => tracing::debug!("Discord ne répond pas"),
        }
    }
    None
}

/// Tient le profil Discord à jour tant que l'application vit.
pub async fn run(pipes: Vec<PathBuf>, mut state: watch::Receiver<Arc<State>>) {
    while state.wait_for(|state| Activity::of(state).is_some()).await.is_ok() {
        if let Some(pipe) = open(&pipes).await {
            let (mut reader, mut writer) = tokio::io::split(pipe);
            let (pongs, mut asked) = mpsc::unbounded_channel();
            let ended = tokio::select! {
                ended = listen(&mut reader, pongs) => ended,
                ended = show(&mut writer, &mut asked, &mut state) => ended,
            };
            if let Err(error) = ended {
                tracing::debug!(%error, "Discord s'est fermé");
            }
        }
        tokio::time::sleep(RETRY).await;
    }
}

/// Lit ce que dit Discord, jusqu'à ce qu'il ferme.
async fn listen(pipe: &mut (impl AsyncRead + Unpin), pongs: mpsc::UnboundedSender<Vec<u8>>) -> io::Result<()> {
    loop {
        let (kind, body) = read(pipe).await?;
        match kind {
            PING => {
                let _ = pongs.send(body);
            }
            CLOSE => return Ok(()),
            _ => {
                let answer: Value = serde_json::from_slice(&body).unwrap_or_default();
                if answer["evt"] == "ERROR" {
                    tracing::warn!(error = %answer["data"], "Discord refuse l'activité");
                }
            }
        }
    }
}

async fn show(
    pipe: &mut (impl AsyncWrite + Unpin),
    pings: &mut mpsc::UnboundedReceiver<Vec<u8>>,
    state: &mut watch::Receiver<Arc<State>>,
) -> io::Result<()> {
    let mut shown: Option<Activity> = None;
    let mut free = Instant::now();
    let mut count = 0_u64;
    // Ce qu'il faut changer. Rien pendant qu'un titre se charge : l'ancien laisse la place au nouveau sans trou.
    let change = |state: &State, shown: &Option<Activity>| {
        let wanted = Activity::of(state);
        let same = match (&wanted, shown) {
            (Some(wanted), Some(shown)) => wanted.same(shown),
            (None, None) => true,
            _ => false,
        };
        let loading = state.player.starting && state.player.track.is_some() && state.session.preferences.discord;
        (!same && !loading).then_some(wanted)
    };
    loop {
        let pending = change(&state.borrow_and_update(), &shown);
        if let Some(wanted) = pending {
            let settle = if wanted.is_some() { SETTLE } else { SETTLE_SILENCE };
            tokio::time::sleep_until(free.max(Instant::now() + settle)).await;
            let settled = change(&state.borrow_and_update(), &shown);
            if let Some(wanted) = settled {
                count += 1;
                let activity = wanted.as_ref().map(Activity::payload);
                let order = json!({
                    "cmd": "SET_ACTIVITY",
                    "args": { "pid": std::process::id(), "activity": activity },
                    "nonce": count.to_string(),
                });
                write(pipe, FRAME, order.to_string().as_bytes()).await?;
                shown = wanted;
                free = Instant::now() + GAP;
            }
            continue;
        }
        tokio::select! {
            changed = state.changed() => if changed.is_err() { return Ok(()) },
            Some(body) = pings.recv() => write(pipe, PONG, &body).await?,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::spotify::model::Named;

    fn playing(name: &str) -> State {
        let mut state = State::default();
        state.player.track = Some(Track { uri: "spotify:track:abc".into(), name: name.into(), duration_ms: 200_000, ..Track::default() });
        state.player.paused = false;
        state.player.position = Duration::from_secs(50);
        state.player.duration = Duration::from_secs(200);
        state
    }

    #[test]
    fn respecte_les_bornes_de_discord() {
        assert_eq!(text("  "), None);
        assert_eq!(text("7"), Some("7\u{200b}".into()));
        let long = text(&"🎵".repeat(100)).unwrap();
        assert_eq!(long.as_str().unwrap().encode_utf16().count(), MAX_TEXT);
        assert_eq!(address("http://127.0.0.1/a.png"), None);
    }

    #[test]
    fn un_fichier_local_n_a_pas_de_lien() {
        assert_eq!(web("spotify:local:Lea:Album:Titre:200"), None);
        assert_eq!(web("spotify:track:../me"), None);
        assert_eq!(web("spotify:episode:4aawy").as_deref(), Some("https://open.spotify.com/episode/4aawy"));
        let mut state = playing("Titre");
        state.player.track.as_mut().unwrap().uri = "spotify:local:a:b:c:200".into();
        let payload = Activity::of(&state).unwrap().payload();
        assert!(payload.get("buttons").is_none() && payload.get("details_url").is_none());
    }

    #[test]
    fn decrit_le_titre_en_cours() {
        let mut state = playing("Nuit blanche");
        let track = state.player.track.as_mut().unwrap();
        track.artists = vec![Named { id: Some("art".into()), name: "Lune".into() }, Named { id: None, name: "Léa".into() }];
        track.album = Some(Named { id: None, name: "Minuit".into() });
        track.image = Some("https://i.scdn.co/image/a".into());
        let activity = Activity::of(&state).unwrap();
        assert_eq!(activity.end_ms - activity.start_ms, 200_000);
        let payload = activity.payload();
        assert_eq!((payload["type"].as_u64(), payload["details"].as_str()), (Some(2), Some("Nuit blanche")));
        assert_eq!(payload["state"], "Lune, Léa");
        assert_eq!(payload["state_url"], "https://open.spotify.com/artist/art");
        assert_eq!(payload["assets"], json!({ "large_image": "https://i.scdn.co/image/a", "large_text": "Minuit" }));
        state.session.preferences.discord = false;
        assert_eq!(Activity::of(&state), None);
    }
}
