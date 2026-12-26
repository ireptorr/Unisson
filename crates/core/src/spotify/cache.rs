use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

const ENTRIES: usize = 300;

struct Entry {
    body: Arc<[u8]>,
    until: Instant,
    used: Instant,
}

/// Réponses déjà reçues. Une réponse périmée est gardée : elle dépanne quand
/// Spotify refuse de répondre.
#[derive(Default)]
pub struct Cache(Mutex<HashMap<String, Entry>>);

impl Cache {
    fn entries(&self) -> std::sync::MutexGuard<'_, HashMap<String, Entry>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub fn fresh(&self, key: &str) -> Option<Arc<[u8]>> {
        let now = Instant::now();
        let mut entries = self.entries();
        let entry = entries.get_mut(key).filter(|entry| entry.until > now)?;
        entry.used = now;
        Some(Arc::clone(&entry.body))
    }

    pub fn stale(&self, key: &str) -> Option<Arc<[u8]>> {
        self.entries().get(key).map(|entry| Arc::clone(&entry.body))
    }

    pub fn put(&self, key: String, body: Arc<[u8]>, lifetime: Duration) {
        let now = Instant::now();
        let mut entries = self.entries();
        if entries.len() >= ENTRIES
            && !entries.contains_key(&key)
            && let Some(oldest) = entries.iter().min_by_key(|(_, entry)| entry.used).map(|(key, _)| key.clone())
        {
            entries.remove(&oldest);
        }
        entries.insert(key, Entry { body, until: now + lifetime, used: now });
    }

    /// Retire ce qu'une écriture vient de rendre faux.
    pub fn forget(&self, prefix: &str) {
        self.entries().retain(|key, _| !key.starts_with(prefix));
    }

    pub fn clear(&self) {
        self.entries().clear();
    }
}
