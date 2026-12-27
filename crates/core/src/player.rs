//! Le lecteur officiel de Spotify, vu du Rust : ce que sa page annonce et ce qu'on lui ordonne.

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::settings::{BANDS, Level, Quality, Sound};
use crate::spotify::model::{Named, Playback, Track, raw};
use crate::spotify::{LIKED, RepeatMode};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    Loading,
    Ready,
    /// Connexion perdue ; le SDK la rétablit de lui-même.
    Lost,
    Failed(&'static str),
}

#[derive(Debug, Clone)]
pub struct Player {
    pub status: Status,
    pub track: Option<Track>,
    /// Adresse demandée, quand Spotify la remplace par un équivalent disponible dans le pays.
    pub asked_uri: Option<String>,
    pub paused: bool,
    /// Position vraie à l'instant `at`.
    pub position: Duration,
    pub at: Instant,
    pub duration: Duration,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub volume: f32,
    /// Lecture demandée, son pas encore sorti.
    pub starting: bool,
    /// Playlist, album ou artiste d'où vient le titre.
    pub context: Option<String>,
    /// Le titre en cours est dans les titres likés ; `None` tant qu'on ne sait pas.
    pub saved: Option<bool>,
    /// Vitesse des podcasts sur cet appareil.
    pub podcast_speed: f32,
    /// Le traitement du son n'a pas pu démarrer sur cet ordinateur.
    pub sound_failed: bool,
}

impl Default for Player {
    fn default() -> Self {
        Self {
            status: Status::Loading,
            track: None,
            asked_uri: None,
            paused: true,
            position: Duration::ZERO,
            at: Instant::now(),
            duration: Duration::ZERO,
            shuffle: false,
            repeat: RepeatMode::Off,
            volume: 0.6,
            starting: false,
            context: None,
            saved: None,
            podcast_speed: 1.0,
            sound_failed: false,
        }
    }
}

impl Player {
    pub fn position_at(&self, now: Instant) -> Duration {
        let elapsed = if self.paused { Duration::ZERO } else { now.saturating_duration_since(self.at) };
        (self.position + elapsed.mul_f32(self.speed())).min(self.duration)
    }

    pub(crate) fn speed(&self) -> f32 {
        if self.track.as_ref().is_some_and(Track::is_episode) { self.podcast_speed } else { 1.0 }
    }

    pub fn is_current(&self, uri: &str) -> bool {
        self.track.as_ref().is_some_and(|track| track.uri == uri) || self.asked_uri.as_deref() == Some(uri)
    }

    /// Fixe la position sans attendre la confirmation du lecteur : le curseur suit le doigt.
    pub fn jump(&mut self, position: Duration) {
        self.position = position.min(self.duration);
        self.at = Instant::now();
    }

    pub fn apply(&mut self, state: Option<SdkState>) {
        let now = Instant::now();
        let Some(state) = state else {
            // Lecture reprise sur un autre appareil, ou lecteur vidé.
            self.position = self.position_at(now);
            self.at = now;
            self.paused = true;
            return;
        };
        let item = state.track_window.current_track;
        self.asked_uri = item.as_ref().and_then(|item| item.linked_from.as_ref()?.uri.clone());
        let track = item.and_then(SdkTrack::track);
        if self.track.as_ref().map(|known| &known.uri) != track.as_ref().map(|track| &track.uri) {
            self.saved = None;
            self.track = track;
        }
        self.context = state.context.and_then(|context| context.uri).map(known_context);
        self.paused = state.paused;
        self.position = millis(state.position);
        self.at = now;
        self.duration = millis(state.duration);
        self.shuffle = state.shuffle;
        self.repeat = match state.repeat_mode {
            1 => RepeatMode::Context,
            2 => RepeatMode::Track,
            _ => RepeatMode::Off,
        };
        self.starting = self.starting && state.paused;
    }

    /// Un fichier de cet ordinateur commence.
    pub fn open_file(&mut self, track: Track, position: Duration) {
        self.asked_uri = None;
        self.saved = None;
        self.duration = Duration::from_millis(track.duration_ms);
        self.track = Some(track);
        self.context = None;
        self.paused = false;
        self.jump(position);
    }

    /// Ce que la page dit du fichier qu'elle joue.
    pub fn file_at(&mut self, paused: bool, position: f64, duration: f64) {
        self.paused = paused;
        self.duration = millis(duration);
        self.jump(millis(position));
        self.starting = self.starting && paused;
    }

    /// Ce que joue un autre appareil, tel que Spotify vient de le décrire.
    pub fn follow(&mut self, playback: Playback) {
        self.asked_uri = None;
        if self.track.as_ref().map(|known| &known.uri) != playback.track.as_ref().map(|track| &track.uri) {
            self.saved = None;
        }
        self.duration = Duration::from_millis(playback.track.as_ref().map_or(0, |track| track.duration_ms));
        self.track = playback.track;
        self.context = playback.context.map(known_context);
        self.paused = !playback.playing;
        self.position = Duration::from_millis(playback.position_ms);
        self.at = Instant::now();
        self.shuffle = playback.shuffle;
        self.repeat = playback.repeat;
        self.starting = false;
    }

    /// Temps avant la fin du titre, s'il joue.
    pub fn left(&self, now: Instant) -> Option<Duration> {
        (!self.paused && !self.duration.is_zero()).then(|| self.duration.saturating_sub(self.position_at(now)).div_f32(self.speed()))
    }
}

/// Spotify met le nom du compte dans l'adresse des titres likés.
fn known_context(uri: String) -> String {
    if uri.starts_with("spotify:user:") && uri.ends_with(":collection") { LIKED.to_owned() } else { uri }
}

/// Le SDK rend parfois des positions à virgule, et négatives juste au démarrage.
fn millis(value: f64) -> Duration {
    Duration::try_from_secs_f64(value / 1000.0).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
#[allow(clippy::large_enum_variant)]
pub enum PageEvent {
    Token,
    Ready {
        device: String,
    },
    Lost,
    State {
        state: Option<SdkState>,
    },
    Unplayable,
    /// Où en est le fichier de cet ordinateur que joue la page.
    File {
        uri: String,
        paused: bool,
        position: f64,
        duration: f64,
        ended: bool,
    },
    /// Ce fichier ne se lit pas.
    FileFailed {
        uri: String,
    },
    /// La lecture de Spotify a repris d'elle-même, depuis un autre appareil : le fichier s'est tu.
    FileDropped,
    /// Touche média pressée pendant un fichier.
    Press {
        key: MediaKey,
    },
    SoundFailed {
        reason: String,
    },
    Failed {
        reason: Reason,
    },
    /// Images d'une vidéo, en JPEG et en base64. Vide si ce système ne sait pas la lire.
    Frames {
        uri: String,
        step: u64,
        frames: Vec<String>,
    },
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKey {
    Next,
    Previous,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    Unsupported,
    Refused,
    Premium,
    Download,
}

impl Reason {
    pub fn text(self) -> &'static str {
        match self {
            Self::Unsupported => "Ce système ne sait pas lire les titres protégés de Spotify.",
            Self::Refused => "Spotify refuse la connexion du lecteur. Reconnecte-toi dans les réglages.",
            Self::Premium => "La lecture demande un compte Spotify Premium.",
            Self::Download => "Le lecteur de Spotify n'a pas pu être téléchargé.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "do", rename_all = "snake_case")]
pub enum PageOrder {
    Start {
        volume: f32,
    },
    Token {
        token: String,
    },
    Pause,
    Resume,
    Next,
    Previous,
    Seek {
        position: u64,
    },
    Volume {
        volume: f32,
    },
    Sound {
        tuning: Tuning,
    },
    /// Le DJ parle par-dessus le titre en cours.
    Say {
        voices: Vec<String>,
    },
    /// Découpe cette vidéo, en base64, en images que l'interface sait montrer.
    Canvas {
        uri: String,
        video: String,
    },
    /// Joue un fichier de cet ordinateur ; Spotify se met en pause.
    File {
        uri: String,
        position: u64,
        name: String,
        artist: String,
    },
    /// Le fichier se tait et rend la place à Spotify.
    FileStop,
    Reset,
}

/// Réglages du son, tels que les attend `page/sound.js`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tuning {
    /// En bits par seconde ; 0 laisse le lecteur choisir.
    quality: u32,
    crossfade: u8,
    gapless: bool,
    bands: Option<[f32; BANDS]>,
    mono: bool,
    /// Niveau visé, en LUFS.
    level: Option<f32>,
    speed: f32,
}

impl Tuning {
    /// `together` : on écoute à plusieurs, et prendre de l'avance décalerait tout le monde.
    /// `plain` : le traitement ne marche pas ici, il ne reste que ce que fait le lecteur seul.
    pub fn new(sound: &Sound, together: bool, plain: bool) -> Self {
        let speed = if together { 1.0 } else { sound.podcast_speed.clamp(0.5, 3.5) };
        let quality = match sound.quality {
            Quality::Auto => 0,
            Quality::Normal => 128_000,
            Quality::VeryHigh => 256_000,
        };
        if plain {
            return Self { quality, crossfade: 0, gapless: false, bands: None, mono: false, level: None, speed };
        }
        Self {
            quality,
            crossfade: if together { 0 } else { sound.crossfade.min(12) },
            gapless: sound.gapless && !together,
            bands: sound.equalizer.then_some(sound.gains),
            mono: sound.mono,
            level: sound.normalize.then_some(match sound.level {
                Level::Loud => -11.0,
                Level::Normal => -14.0,
                Level::Quiet => -19.0,
            }),
            speed,
        }
    }

    pub fn speed(&self) -> f32 {
        self.speed
    }

    /// Avance que le lecteur prend sur ce qui s'entend : il finit ses titres d'autant plus tôt.
    pub fn lead(&self) -> Duration {
        if self.crossfade > 0 || self.gapless { Duration::from_secs(u64::from(self.crossfade) + 2) } else { Duration::ZERO }
    }
}

/// L'oreille suit une courbe : au carré, le milieu du curseur sonne à moitié.
pub fn loudness(slider: f32) -> f32 {
    slider.clamp(0.0, 1.0).powi(2)
}

#[derive(Debug, Deserialize)]
pub struct SdkState {
    context: Option<From>,
    track_window: TrackWindow,
    pub paused: bool,
    #[serde(default)]
    position: f64,
    #[serde(default)]
    duration: f64,
    #[serde(default)]
    shuffle: bool,
    #[serde(default)]
    repeat_mode: u8,
}

#[derive(Debug, Deserialize)]
struct TrackWindow {
    current_track: Option<SdkTrack>,
    next_tracks: Option<Vec<serde::de::IgnoredAny>>,
}

#[derive(Debug, Deserialize)]
struct SdkTrack {
    uri: Option<String>,
    name: String,
    #[serde(default)]
    artists: Vec<Linked>,
    album: Option<SdkAlbum>,
    #[serde(default)]
    duration_ms: u64,
    linked_from: Option<From>,
}

#[derive(Debug, Deserialize)]
struct From {
    uri: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Linked {
    name: String,
    uri: Option<String>,
}

#[derive(Debug, Deserialize)]
struct SdkAlbum {
    name: String,
    uri: Option<String>,
    images: Option<Vec<raw::Image>>,
}

fn named(name: String, uri: Option<String>) -> Named {
    Named { id: uri.as_deref().and_then(|uri| uri.rsplit(':').next()).filter(|id| !id.is_empty()).map(str::to_owned), name }
}

impl SdkState {
    /// Rien ne suit ce titre dans la liste en cours. Faux tant que le lecteur ne le dit pas.
    pub fn last(&self) -> bool {
        self.track_window.next_tracks.as_ref().is_some_and(Vec::is_empty)
    }
}

impl SdkTrack {
    fn track(self) -> Option<Track> {
        let (album, image) = match self.album {
            Some(album) => (Some(named(album.name, album.uri)), raw::largest(album.images)),
            None => (None, None),
        };
        let mut artists: Vec<_> = self.artists.into_iter().map(|artist| named(artist.name, artist.uri)).collect();
        if artists.is_empty() {
            // Un épisode n'a pas d'artiste : son podcast tient la place de l'album.
            artists.extend(album.clone());
        }
        Some(Track {
            uri: self.uri?,
            name: self.name,
            artists,
            album,
            image,
            duration_ms: self.duration_ms,
            playable: true,
            ..Track::default()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lit_l_etat_du_lecteur_officiel() {
        let json = r#"{"event":"state","state":{"paused":false,"position":1500.4,"duration":200000,"shuffle":true,"repeat_mode":2,"context":{"uri":null},
            "track_window":{"current_track":{"uri":"spotify:track:b","name":"B","duration_ms":200000,"linked_from":{"uri":"spotify:track:a"},
            "artists":[{"name":"X","uri":"spotify:artist:x1"}],
            "album":{"name":"Al","uri":"spotify:album:y1","images":[{"url":"p","width":64},{"url":"g","width":640}]}},"next_tracks":[]}}}"#;
        let PageEvent::State { state } = serde_json::from_str(json).unwrap() else { panic!() };
        assert!(state.as_ref().unwrap().last());
        let mut player = Player::default();
        player.apply(state);
        let track = player.track.clone().unwrap();
        assert_eq!(
            (track.artists[0].id.as_deref(), track.album.unwrap().id.as_deref(), track.image.as_deref()),
            (Some("x1"), Some("y1"), Some("g"))
        );
        assert!(player.is_current("spotify:track:a") && player.is_current("spotify:track:b") && !player.is_current("spotify:track:c"));
        assert_eq!(player.repeat, RepeatMode::Track);
        assert_eq!(player.position_at(player.at + Duration::from_secs(2)).as_secs(), 3);
        assert_eq!(known_context("spotify:user:lea:collection".into()), LIKED);
        player.apply(None);
        assert!(player.paused);
    }
}
