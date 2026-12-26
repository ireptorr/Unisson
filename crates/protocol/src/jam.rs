use serde::{Deserialize, Serialize};

use crate::{Profile, Track};

/// Lecture commune. `position_ms` était vraie à l'instant `at` de l'horloge du
/// serveur ; chacun en déduit la position actuelle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JamPlayback {
    pub track: Track,
    pub position_ms: u64,
    pub paused: bool,
    pub at: u64,
}

impl JamPlayback {
    pub fn position_at(&self, now: u64) -> u64 {
        let elapsed = if self.paused { 0 } else { now.saturating_sub(self.at) };
        self.position_ms.saturating_add(elapsed).min(self.track.duration_ms)
    }

    pub fn is_over(&self, now: u64) -> bool {
        !self.paused && self.position_at(now) >= self.track.duration_ms
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueEntry {
    pub id: u64,
    pub track: Track,
    pub added_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JamState {
    pub code: String,
    pub host: String,
    /// Faux : seul l'hôte lance, met en pause et passe les titres. Tout le
    /// monde peut toujours ajouter à la file.
    pub guests_control: bool,
    pub members: Vec<Profile>,
    pub playback: Option<JamPlayback>,
    pub queue: Vec<QueueEntry>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn la_position_avance_sauf_en_pause() {
        let track = Track { uri: String::new(), name: String::new(), artists: String::new(), image: None, duration_ms: 10_000 };
        let mut playback = JamPlayback { track, position_ms: 2_000, paused: false, at: 1_000 };
        assert_eq!(playback.position_at(4_000), 5_000);
        assert_eq!(playback.position_at(500), 2_000, "une horloge en retard ne recule pas la lecture");
        assert_eq!(playback.position_at(60_000), 10_000);
        assert!(playback.is_over(9_000));
        playback.paused = true;
        assert_eq!(playback.position_at(60_000), 2_000);
        assert!(!playback.is_over(60_000));
    }
}
