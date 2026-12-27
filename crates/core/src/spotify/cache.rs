//! Réponses déjà reçues, gardées sur le disque d'un lancement à l'autre : ce qui est encore
//! bon ne se redemande pas, et ce qui est périmé dépanne quand Spotify refuse de répondre.

use std::collections::HashMap;
use std::fs::File;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use super::pause::now;

pub const FILE: &str = "reponses.bin";
/// À changer avec la forme du fichier : une version qui ne la connaît pas repart de rien.
const MARK: &[u8; 8] = b"UNISSON1";
const ENTRIES: usize = 4000;
const BYTES: usize = 16 * 1024 * 1024;

struct Entry {
    body: Arc<[u8]>,
    /// En secondes depuis 1970, comme `used`.
    until: u64,
    used: u64,
}

#[derive(Default)]
struct Entries {
    map: HashMap<String, Entry>,
    bytes: usize,
}

impl Entries {
    fn remove(&mut self, key: &str) {
        if let Some(entry) = self.map.remove(key) {
            self.bytes -= entry.body.len();
        }
    }

    fn insert(&mut self, key: String, entry: Entry) {
        self.remove(&key);
        self.bytes += entry.body.len();
        self.map.insert(key, entry);
        while self.map.len() > ENTRIES || self.bytes > BYTES {
            let Some(oldest) = self.map.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone()) else { break };
            self.remove(&oldest);
        }
    }
}

pub struct Cache {
    file: PathBuf,
    entries: Mutex<Entries>,
    changed: AtomicBool,
    /// Une seule écriture du fichier à la fois.
    writing: Mutex<()>,
}

fn number(from: &mut impl Read) -> Option<u64> {
    let mut bytes = [0; 8];
    from.read_exact(&mut bytes).ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn block(from: &mut impl Read) -> Option<Vec<u8>> {
    let length = usize::try_from(number(from)?).ok().filter(|length| *length <= BYTES)?;
    let mut bytes = vec![0; length];
    from.read_exact(&mut bytes).ok()?;
    Some(bytes)
}

fn put_block(into: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    into.write_all(&(bytes.len() as u64).to_le_bytes())?;
    into.write_all(bytes)
}

impl Cache {
    /// Un fichier absent ou abîmé donne ce qui a pu en être lu.
    pub fn load(file: PathBuf) -> Self {
        let mut entries = Entries::default();
        if let Ok(opened) = File::open(&file) {
            let mut from = BufReader::new(opened);
            let mut mark = [0; MARK.len()];
            if from.read_exact(&mut mark).is_ok() && &mark == MARK {
                let mut next = || {
                    let (until, used) = (number(&mut from)?, number(&mut from)?);
                    let (key, body) = (String::from_utf8(block(&mut from)?).ok()?, block(&mut from)?);
                    Some((key, Entry { body: body.into(), until, used }))
                };
                while let Some((key, entry)) = next() {
                    entries.insert(key, entry);
                }
            }
        }
        Self { file, entries: Mutex::new(entries), changed: AtomicBool::new(false), writing: Mutex::new(()) }
    }

    /// Écrit ce qui a changé. À appeler hors des fils qui ne doivent pas attendre le disque.
    pub fn save(&self) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.changed.swap(false, Ordering::AcqRel) {
            return;
        }
        let entries: Vec<(String, Arc<[u8]>, u64, u64)> =
            self.entries().map.iter().map(|(key, entry)| (key.clone(), Arc::clone(&entry.body), entry.until, entry.used)).collect();
        let write = || {
            let draft = self.file.with_extension("tmp");
            let mut into = BufWriter::new(File::create(&draft)?);
            into.write_all(MARK)?;
            for (key, body, until, used) in entries {
                into.write_all(&until.to_le_bytes())?;
                into.write_all(&used.to_le_bytes())?;
                put_block(&mut into, key.as_bytes())?;
                put_block(&mut into, &body)?;
            }
            into.into_inner()?.sync_all()?;
            std::fs::rename(draft, &self.file)
        };
        if let Err(error) = write() {
            tracing::warn!(%error, "réponses de Spotify non gardées");
        }
    }

    fn entries(&self) -> std::sync::MutexGuard<'_, Entries> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn fresh(&self, key: &str) -> Option<Arc<[u8]>> {
        let now = now();
        let mut entries = self.entries();
        let entry = entries.map.get_mut(key).filter(|entry| entry.until > now)?;
        entry.used = now;
        Some(Arc::clone(&entry.body))
    }

    pub fn stale(&self, key: &str) -> Option<Arc<[u8]>> {
        let mut entries = self.entries();
        let entry = entries.map.get_mut(key)?;
        entry.used = now();
        Some(Arc::clone(&entry.body))
    }

    pub fn put(&self, key: String, body: Arc<[u8]>, lifetime: Duration) {
        let now = now();
        self.entries().insert(key, Entry { body, until: now + lifetime.as_secs(), used: now });
        self.changed.store(true, Ordering::Release);
    }

    /// Retire ce qu'une écriture vient de rendre faux.
    pub fn forget(&self, prefix: &str) {
        let mut entries = self.entries();
        let gone: Vec<String> = entries.map.keys().filter(|key| key.starts_with(prefix)).cloned().collect();
        for key in &gone {
            entries.remove(key);
        }
        if !gone.is_empty() {
            self.changed.store(true, Ordering::Release);
        }
    }

    /// Le compte change : le disque aussi oublie, tout de suite.
    pub fn clear(&self) {
        let _writing = self.writing.lock().unwrap_or_else(PoisonError::into_inner);
        *self.entries() = Entries::default();
        self.changed.store(false, Ordering::Release);
        let _ = std::fs::remove_file(&self.file);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: Duration = Duration::from_secs(3600);

    #[test]
    fn garde_les_reponses_d_un_lancement_a_l_autre() {
        let file = std::env::temp_dir().join(format!("unisson-{}.bin", crate::random::secret()));
        let cache = Cache::load(file.clone());
        cache.put("/v1/me".into(), b"moi".as_slice().into(), HOUR);
        cache.put("/v1/search&q=a".into(), b"vieux".as_slice().into(), Duration::ZERO);
        cache.save();
        let whole = std::fs::read(&file).unwrap();

        let cache = Cache::load(file.clone());
        assert_eq!(cache.fresh("/v1/me").as_deref(), Some(b"moi".as_slice()));
        assert!(cache.fresh("/v1/search&q=a").is_none());
        assert_eq!(cache.stale("/v1/search&q=a").as_deref(), Some(b"vieux".as_slice()));

        // Un fichier coupé en route ne doit rien casser.
        std::fs::write(&file, &whole[..whole.len() - 2]).unwrap();
        assert!(Cache::load(file.clone()).entries().map.len() < 2);

        cache.clear();
        assert!(!file.exists());
    }

    #[test]
    fn oublie_ce_qui_sert_le_moins_au_dela_de_sa_taille() {
        let cache = Cache::load(std::env::temp_dir().join("unisson-jamais-ecrit.bin"));
        let body: Arc<[u8]> = vec![0; BYTES / 3].into();
        for key in ["a", "b", "c", "d"] {
            cache.put(key.into(), Arc::clone(&body), HOUR);
        }
        let entries = cache.entries();
        assert!(entries.bytes <= BYTES);
        assert_eq!(entries.map.len(), 3);
        assert_eq!(entries.bytes, 3 * (BYTES / 3));
    }
}
