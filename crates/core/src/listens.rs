//! Ce qui a été écouté ici, gardé sur cet ordinateur : l'API de Spotify n'en montre que cinquante.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use serde::{Deserialize, Serialize};

use crate::spotify::model::{Named, Track};

const FILE: &str = "ecoutes.jsonl";
/// Des années d'écoute. Au-delà, les plus anciennes sont oubliées.
const KEPT: usize = 60_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listen {
    /// Début de l'écoute, en millisecondes depuis 1970.
    pub at: u64,
    /// Temps vraiment écouté.
    pub heard_ms: u64,
    pub uri: String,
    pub name: String,
    pub artists: Vec<Named>,
    pub album: Option<Named>,
    pub image: Option<String>,
    pub duration_ms: u64,
}

impl Listen {
    pub fn new(track: &Track, at: u64, heard_ms: u64) -> Self {
        Self {
            at,
            heard_ms,
            uri: track.uri.clone(),
            name: track.name.clone(),
            artists: track.artists.clone(),
            album: track.album.clone(),
            image: track.image.clone(),
            duration_ms: track.duration_ms,
        }
    }

    pub fn track(&self) -> Track {
        Track {
            uri: self.uri.clone(),
            name: self.name.clone(),
            artists: self.artists.clone(),
            album: self.album.clone(),
            image: self.image.clone(),
            duration_ms: self.duration_ms,
            playable: true,
            ..Track::default()
        }
    }
}

pub struct Listens {
    file: PathBuf,
    list: Mutex<Arc<Vec<Listen>>>,
}

impl Listens {
    pub fn load(dir: &Path) -> Self {
        let file = dir.join(FILE);
        let written = std::fs::read(&file).unwrap_or_default();
        // Ligne par ligne, en octets : une ligne abîmée n'emporte pas les suivantes.
        let mut list: Vec<Listen> = written.split(|byte| *byte == b'\n').filter_map(|line| serde_json::from_slice(line).ok()).collect();
        // Une écriture coupée laisse une ligne sans fin, à laquelle la prochaine écoute se collerait.
        let torn = written.last().is_some_and(|byte| *byte != b'\n');
        if list.len() > KEPT || torn {
            list.drain(..list.len().saturating_sub(KEPT));
            let lines: String = list.iter().filter_map(|listen| Some(serde_json::to_string(listen).ok()? + "\n")).collect();
            if let Err(error) = std::fs::write(&file, lines) {
                tracing::warn!(%error, "historique d'écoute non réécrit");
            }
        }
        Self { file, list: Mutex::new(Arc::new(list)) }
    }

    /// De la plus ancienne à la plus récente.
    pub fn all(&self) -> Arc<Vec<Listen>> {
        Arc::clone(&self.list.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub fn add(&self, listen: Listen) {
        // Une ligne à la fois : une coupure n'abîme que la dernière.
        let written = serde_json::to_string(&listen).map_err(std::io::Error::from).and_then(|line| {
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.file)?;
            writeln!(file, "{line}")
        });
        if let Err(error) = written {
            tracing::warn!(%error, "écoute non gardée");
        }
        Arc::make_mut(&mut self.list.lock().unwrap_or_else(PoisonError::into_inner)).push(listen);
    }

    pub fn clear(&self) -> std::io::Result<()> {
        match std::fs::remove_file(&self.file) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        *self.list.lock().unwrap_or_else(PoisonError::into_inner) = Arc::default();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_ecoutes_survivent_au_redemarrage_et_s_effacent() {
        let dir = std::env::temp_dir().join(format!("unisson-{}", crate::random::secret()));
        std::fs::create_dir_all(&dir).unwrap();
        let track = Track { uri: "spotify:track:a".into(), name: "A".into(), duration_ms: 5, ..Track::default() };
        Listens::load(&dir).add(Listen::new(&track, 1, 40_000));
        let mut file = std::fs::OpenOptions::new().append(true).open(dir.join(FILE)).unwrap();
        write!(file, "{{coupée").unwrap();
        Listens::load(&dir).add(Listen::new(&track, 2, 40_000));
        file.write_all(b"\xff\xfe\n").unwrap();
        Listens::load(&dir).add(Listen::new(&track, 3, 40_000));
        let again = Listens::load(&dir);
        assert_eq!(again.all().iter().map(|listen| listen.at).collect::<Vec<_>>(), [1, 2, 3], "une ligne abîmée n'en emporte aucune autre");
        assert_eq!(again.all()[0].track().name, "A");
        again.clear().unwrap();
        assert!(Listens::load(&dir).all().is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
