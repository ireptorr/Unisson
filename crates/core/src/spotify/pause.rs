//! Les pauses que Spotify impose. Elles tiennent d'un lancement à l'autre : rouvrir Unisson,
//! ou changer de compte, ne les raccourcit pas.
//!
//! Spotify refuse de deux façons. Trop de demandes en peu de temps : tout s'arrête. Un quota
//! épuisé (`QUOTA_EXCEEDED`) : seules les demandes de cette sorte doivent s'arrêter, et souvent
//! pour des heures. Il ne publie pas ses groupes ; ceux d'ici suivent ses adresses.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const FILE: &str = "pauses.json";
/// La pause qui vaut pour toutes les demandes.
pub const ALL: &str = "tout";

/// Secondes depuis 1970.
pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// Le groupe de demandes dont celle-ci épuise le quota.
pub fn group(path: &str) -> &'static str {
    let mut parts = path.trim_start_matches("/v1/").split('/');
    match (parts.next().unwrap_or_default(), parts.next()) {
        ("me", None) => "compte",
        ("me", Some("player")) => "lecture",
        ("me", Some("top")) => "habitudes",
        ("me", Some(_)) => "bibliothèque",
        ("search", _) => "recherche",
        ("playlists", _) => "playlists",
        ("tracks", _) => "titres",
        ("albums", _) => "albums",
        ("artists", _) => "artistes",
        ("shows" | "episodes" | "audiobooks", _) => "podcasts",
        _ => ALL,
    }
}

pub struct Pauses {
    file: PathBuf,
    /// Fin de chaque pause, en secondes depuis 1970.
    until: Mutex<BTreeMap<String, u64>>,
}

impl Pauses {
    pub fn load(data: &Path) -> Self {
        let file = data.join(FILE);
        let until = std::fs::read(&file).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { file, until: Mutex::new(until) }
    }

    /// Secondes à attendre avant une demande de ce groupe.
    pub fn left(&self, group: &str) -> Option<u64> {
        let until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let end = [ALL, group].into_iter().filter_map(|name| until.get(name)).max()?;
        end.checked_sub(now()).filter(|left| *left > 0)
    }

    /// La plus longue en cours.
    pub fn longest(&self) -> Option<Duration> {
        let end = self.until.lock().unwrap_or_else(PoisonError::into_inner).values().max().copied()?;
        end.checked_sub(now()).filter(|left| *left > 0).map(Duration::from_secs)
    }

    pub fn impose(&self, group: &str, seconds: u64) {
        let mut until = self.until.lock().unwrap_or_else(PoisonError::into_inner);
        let now = now();
        until.retain(|_, end| *end > now);
        // Une seconde de plus : l'heure est arrondie vers le bas.
        let end = now.saturating_add(seconds).saturating_add(1);
        until.entry(group.to_owned()).and_modify(|known| *known = end.max(*known)).or_insert(end);
        let saved = serde_json::to_vec(&*until).map_err(std::io::Error::from).and_then(|bytes| std::fs::write(&self.file, bytes));
        if let Err(error) = saved {
            tracing::warn!(%error, "pause de Spotify non enregistrée");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn une_pause_survit_a_un_redemarrage() {
        let data = std::env::temp_dir().join(format!("unisson-{}", crate::random::secret()));
        std::fs::create_dir_all(&data).unwrap();
        Pauses::load(&data).impose(group("/v1/search"), 81_499);
        let pauses = Pauses::load(&data);
        assert!(pauses.left("recherche").is_some_and(|left| (81_490..=81_500).contains(&left)));
        assert_eq!(pauses.left("lecture"), None);
        pauses.impose(ALL, 100);
        assert!(pauses.left("lecture").is_some());
        assert!(pauses.left("recherche").is_some_and(|left| left > 81_000), "la plus longue l'emporte");
        std::fs::remove_dir_all(data).unwrap();
    }

    #[test]
    fn range_chaque_adresse_dans_son_groupe() {
        for (path, expected) in [
            ("/v1/me", "compte"),
            ("/v1/me/player/play", "lecture"),
            ("/v1/me/library/contains", "bibliothèque"),
            ("/v1/artists/x/albums", "artistes"),
            ("/v1/shows/x/episodes", "podcasts"),
        ] {
            assert_eq!(group(path), expected);
        }
    }
}
