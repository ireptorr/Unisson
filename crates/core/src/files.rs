//! La musique rangée sur cet ordinateur : MP3, M4A, FLAC, OGG, Opus et WAV.
//!
//! Chaque fichier porte l'adresse que l'appli Spotify lui donnerait, tirée de son artiste, de son album,
//! de son titre et de sa durée. Un fichier déjà rangé dans une playlist depuis l'appli Spotify est donc reconnu.
//! Rien de tout cela ne quitte l'ordinateur.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::UNIX_EPOCH;

use lofty::config::ParseOptions;
use lofty::prelude::*;
use lofty::probe::Probe;
use lofty::tag::Tag;
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::settings::LocalFiles;
use crate::spotify::model::{Named, Track};
use crate::texts::plain;

const FILE: &str = "fichiers.json";
/// Contexte de lecture de la page « Fichiers locaux ».
pub const FILES: &str = "unisson:files";
/// Début de l'adresse d'une pochette rangée dans un fichier.
pub const COVER: &str = "unisson:cover:";
const LOCAL: &str = "spotify:local:";
const MOST: usize = 50_000;
/// Des dossiers dans des dossiers : au-delà, ce n'est plus de la musique rangée.
const DEPTH: usize = 12;
/// Plus gros morceau rendu au lecteur en une fois : il demande la suite.
const CHUNK: u64 = 4 * 1024 * 1024;
/// Écart de durée admis entre ce que Spotify a noté et ce que nous lisons, en secondes.
const SLACK: u64 = 3;

/// Ce que le lecteur sait jouer, et le nom qu'il attend.
const TYPES: [(&str, &str); 9] = [
    ("mp3", "audio/mpeg"),
    ("m4a", "audio/mp4"),
    ("m4b", "audio/mp4"),
    ("aac", "audio/aac"),
    ("flac", "audio/flac"),
    ("ogg", "audio/ogg"),
    ("oga", "audio/ogg"),
    ("opus", "audio/ogg"),
    ("wav", "audio/wav"),
];

fn type_of(path: &Path) -> Option<&'static str> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    TYPES.iter().find(|(known, _)| *known == extension).map(|(_, kind)| *kind)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Found {
    path: PathBuf,
    /// Date de modification et taille : un fichier inchangé n'est pas relu.
    modified: u64,
    size: u64,
    track: Track,
}

#[derive(Default)]
struct Index {
    list: Vec<Found>,
    /// Rang de chaque adresse.
    exact: HashMap<String, usize>,
    /// Rangs pour un artiste et un titre donnés, écrits simplement.
    close: HashMap<String, Vec<usize>>,
    shown: Arc<[Track]>,
}

impl Index {
    fn new(mut list: Vec<Found>) -> Self {
        // Deux copies du même morceau n'en font qu'un, comme chez Spotify.
        let mut exact = HashMap::new();
        let mut kept = 0;
        list.retain(|found| {
            let new = !exact.contains_key(&found.track.uri);
            if new {
                exact.insert(found.track.uri.clone(), kept);
                kept += 1;
            }
            new
        });
        let mut close: HashMap<String, Vec<usize>> = HashMap::new();
        for (at, found) in list.iter().enumerate() {
            close.entry(simple(&found.track.uri)).or_default().push(at);
        }
        let shown = list.iter().map(|found| found.track.clone()).collect();
        Self { list, exact, close, shown }
    }

    fn find(&self, uri: &str) -> Option<&Found> {
        let at = self.exact.get(uri).copied().or_else(|| {
            let length = seconds(uri);
            let near = |at: &usize| seconds(&self.list[*at].track.uri).abs_diff(length);
            self.close.get(&simple(uri))?.iter().copied().filter(|at| near(at) <= SLACK).min_by_key(near)
        })?;
        self.list.get(at)
    }
}

/// Artiste et titre d'une adresse, sans accents ni casse.
fn simple(uri: &str) -> String {
    let parts: Vec<String> = uri.split(':').map(decoded).collect();
    let part = |at: usize| parts.get(at).map(String::as_str).unwrap_or_default();
    plain(&format!("{}\n{}", part(2), part(4)))
}

fn decoded(part: &str) -> String {
    url::form_urlencoded::parse(format!("a={part}").as_bytes()).next().map(|(_, value)| value.into_owned()).unwrap_or_default()
}

fn seconds(uri: &str) -> u64 {
    uri.rsplit(':').next().and_then(|length| length.parse().ok()).unwrap_or(0)
}

fn address(artist: &str, album: &str, title: &str, seconds: u64) -> String {
    let part = |text: &str| url::form_urlencoded::byte_serialize(text.as_bytes()).collect::<String>();
    format!("{LOCAL}{}:{}:{}:{seconds}", part(artist), part(album), part(title))
}

pub struct Files {
    cache: PathBuf,
    index: Mutex<Index>,
}

impl Files {
    /// Retrouve ce qui avait été lu la dernière fois : les fichiers se montrent sans attendre une nouvelle lecture.
    pub fn load(dir: &Path) -> Self {
        let cache = dir.join(FILE);
        let list = std::fs::read(&cache).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
        Self { cache, index: Mutex::new(Index::new(list)) }
    }

    fn index(&self) -> std::sync::MutexGuard<'_, Index> {
        self.index.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Tous les fichiers, par artiste, album puis numéro.
    pub fn all(&self) -> Arc<[Track]> {
        Arc::clone(&self.index().shown)
    }

    /// Le même titre, rendu lisible si son fichier est ici.
    pub fn known(&self, track: Track) -> Track {
        if !track.is_local() {
            return track;
        }
        let index = self.index();
        match index.find(&track.uri) {
            Some(found) => Track { playable: true, image: found.track.image.clone(), duration_ms: found.track.duration_ms, ..track },
            None => track,
        }
    }

    fn path(&self, uri: &str) -> Option<PathBuf> {
        self.index().find(uri).map(|found| found.path.clone())
    }

    /// Relit les dossiers choisis. Vrai si la liste a changé. Lent : à ne pas appeler depuis un fil asynchrone.
    pub fn scan(&self, wanted: &LocalFiles) -> bool {
        let mut paths = Vec::new();
        for folder in wanted.sources() {
            walk(&folder, 0, &mut paths);
        }
        paths.sort();
        paths.dedup();
        let mut known: HashMap<PathBuf, Found> = self.index().list.clone().into_iter().map(|found| (found.path.clone(), found)).collect();
        let before = known.len();
        let mut changed = false;
        let mut list: Vec<Found> = Vec::with_capacity(paths.len());
        for path in paths {
            let Some((modified, size)) = stamp(&path) else { continue };
            match known.remove(&path).filter(|found| found.modified == modified && found.size == size) {
                Some(found) => list.push(found),
                None => list.extend(read(path, modified, size).inspect(|_| changed = true)),
            }
        }
        if !changed && list.len() == before {
            return false;
        }
        list.sort_by_cached_key(|found| {
            let album = found.track.album.as_ref().map(|album| plain(&album.name)).unwrap_or_default();
            (plain(&found.track.artist_names()), album, found.track.disc, found.path.clone())
        });
        let index = Index::new(list);
        match serde_json::to_vec(&index.list) {
            Ok(bytes) => {
                if let Err(error) = std::fs::write(&self.cache, bytes) {
                    tracing::warn!(%error, "liste des fichiers locaux non gardée");
                }
            }
            Err(error) => tracing::warn!(%error, "liste des fichiers locaux illisible"),
        }
        tracing::info!(count = index.list.len(), "fichiers locaux lus");
        *self.index() = index;
        true
    }

    /// L'image rangée dans un fichier, à partir de son adresse.
    pub fn cover(&self, address: &str) -> Option<Vec<u8>> {
        let path = self.path(address.strip_prefix(COVER)?)?;
        let file = Probe::open(&path).ok()?.options(ParseOptions::new().read_properties(false)).read().ok()?;
        let tag = file.primary_tag().or_else(|| file.first_tag())?;
        tag.pictures().first().map(|picture| picture.data().to_vec())
    }

    /// Un morceau d'un fichier de la liste. Jamais un autre fichier : l'adresse n'est pas un chemin.
    pub fn read(&self, uri: &str, range: Option<&str>) -> Option<Part> {
        let path = self.path(uri)?;
        let kind = type_of(&path)?;
        let mut file = File::open(&path).ok()?;
        let size = file.metadata().ok()?.len();
        let from = range.and_then(start_of).unwrap_or(0);
        if from >= size {
            return None;
        }
        let to = range.and_then(end_of).unwrap_or(u64::MAX).min(size - 1).min(from + CHUNK - 1);
        file.seek(SeekFrom::Start(from)).ok()?;
        let mut bytes = Vec::new();
        file.take(to.checked_sub(from)? + 1).read_to_end(&mut bytes).ok()?;
        Some(Part { kind, from, size, bytes })
    }
}

/// Un morceau de fichier pour le lecteur.
pub struct Part {
    pub kind: &'static str,
    pub from: u64,
    pub size: u64,
    pub bytes: Vec<u8>,
}

fn start_of(range: &str) -> Option<u64> {
    range.strip_prefix("bytes=")?.split('-').next()?.parse().ok()
}

fn end_of(range: &str) -> Option<u64> {
    range.split('-').nth(1)?.parse().ok()
}

fn stamp(path: &Path) -> Option<(u64, u64)> {
    let about = std::fs::metadata(path).ok()?;
    let modified = about.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_secs();
    Some((modified, about.len()))
}

/// Sans suivre les raccourcis, qui peuvent tourner en rond.
fn walk(folder: &Path, depth: usize, paths: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(folder) else { return };
    for entry in entries.flatten() {
        if paths.len() >= MOST {
            return;
        }
        let Ok(kind) = entry.file_type() else { continue };
        let path = entry.path();
        if kind.is_dir() && depth < DEPTH {
            walk(&path, depth + 1, paths);
        } else if kind.is_file() && type_of(&path).is_some() {
            paths.push(path);
        }
    }
}

/// `None` si ce n'est pas de la musique lisible.
fn read(path: PathBuf, modified: u64, size: u64) -> Option<Found> {
    let file = Probe::open(&path).ok()?.read().inspect_err(|error| tracing::debug!(%error, "fichier illisible")).ok()?;
    let duration = file.properties().duration();
    if duration.is_zero() {
        return None;
    }
    let tag = file.primary_tag().or_else(|| file.first_tag());
    let text = |read: fn(&Tag) -> Option<std::borrow::Cow<'_, str>>| {
        tag.and_then(read).map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
    };
    let title = text(|tag| tag.title()).or_else(|| Some(path.file_stem()?.to_string_lossy().into_owned()))?;
    let artist = text(|tag| tag.artist());
    let album = text(|tag| tag.album());
    let uri = address(artist.as_deref().unwrap_or_default(), album.as_deref().unwrap_or_default(), &title, duration.as_secs());
    let added = i64::try_from(modified).ok().and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok()?.format(&Rfc3339).ok());
    let track = Track {
        image: tag.filter(|tag| !tag.pictures().is_empty()).map(|_| format!("{COVER}{uri}")),
        uri,
        name: title,
        artists: artist.into_iter().map(|name| Named { id: None, name }).collect(),
        album: album.map(|name| Named { id: None, name }),
        duration_ms: u64::try_from(duration.as_millis()).unwrap_or(0),
        playable: true,
        explicit: false,
        added,
        // Le disque puis le numéro, pour ranger un album dans son ordre.
        disc: tag.map_or(0, |tag| tag.disk().unwrap_or(1) * 1000 + tag.track().unwrap_or(0)),
    };
    Some(Found { path, modified, size, track })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(artist: &str, title: &str, seconds: u64) -> Found {
        let uri = address(artist, "Album", title, seconds);
        Found {
            path: PathBuf::from(format!("{title}.mp3")),
            modified: 0,
            size: 0,
            track: Track { uri, name: title.into(), playable: true, ..Track::default() },
        }
    }

    #[test]
    fn reconnait_un_fichier_range_par_l_appli_spotify() {
        let index = Index::new(vec![found("Léa & Tom", "Été : l'aube", 200), found("Léa & Tom", "Été : l'aube", 320)]);
        assert_eq!(index.list[0].track.uri, "spotify:local:L%C3%A9a+%26+Tom:Album:%C3%89t%C3%A9+%3A+l%27aube:200");
        let near = index.find("spotify:local:lea+%26+tom::%C3%A9t%C3%A9+%3A+l%27aube:201").unwrap();
        assert_eq!(seconds(&near.track.uri), 200);
        assert!(index.find("spotify:local:lea+%26+tom::%C3%A9t%C3%A9+%3A+l%27aube:260").is_none());
    }

    #[test]
    fn lit_les_morceaux_demandes_par_le_lecteur() {
        assert_eq!((start_of("bytes=100-"), end_of("bytes=100-")), (Some(100), None));
        assert_eq!((start_of("bytes=0-1"), end_of("bytes=0-1")), (Some(0), Some(1)));
    }
}
