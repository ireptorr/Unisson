//! Ce qu'Unisson et la page du lecteur gardent en réserve sur le disque : sa taille, et de quoi le vider.

use std::path::Path;

use crate::spotify::ANSWERS;

/// Dossier de la page du lecteur, dans les données d'Unisson.
pub const PLAYER: &str = "lecteur";
/// Posé quand l'utilisateur veut vider : le lecteur tient ses fichiers tant qu'il tourne.
const ORDER: &str = "vider-le-cache";
/// Seulement ce qui se télécharge de nouveau. Le reste, dont les autorisations de lecture, ne bouge pas.
const NAMES: [&str; 6] = ["Cache", "Code Cache", "GPUCache", "CacheStorage", "DawnGraphiteCache", "DawnWebGPUCache"];
const DEPTH: usize = 6;

/// Dossiers de cache sous celui-ci.
fn each(dir: &Path, depth: usize, found: &mut dyn FnMut(&Path)) {
    let Some(depth) = depth.checked_sub(1) else { return };
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            continue;
        }
        if entry.file_name().to_str().is_some_and(|name| NAMES.contains(&name)) {
            found(&entry.path());
        } else {
            each(&entry.path(), depth, found);
        }
    }
}

fn weight(dir: &Path) -> u64 {
    let entries = std::fs::read_dir(dir).into_iter().flatten().flatten();
    entries
        .map(|entry| match entry.metadata() {
            Ok(about) if about.is_dir() => weight(&entry.path()),
            Ok(about) => about.len(),
            Err(_) => 0,
        })
        .sum()
}

pub fn size(data: &Path) -> u64 {
    let mut total = std::fs::metadata(data.join(ANSWERS)).map_or(0, |about| about.len());
    each(&data.join(PLAYER), DEPTH, &mut |dir| total += weight(dir));
    total
}

pub fn empty_next_time(data: &Path) -> bool {
    std::fs::write(data.join(ORDER), b"").is_ok()
}

/// Au lancement, avant que la page du lecteur ne s'ouvre.
pub fn obey(data: &Path) {
    let order = data.join(ORDER);
    if order.exists() {
        each(&data.join(PLAYER), DEPTH, &mut |dir| drop(std::fs::remove_dir_all(dir)));
        let _ = std::fs::remove_file(data.join(ANSWERS));
        let _ = std::fs::remove_file(order);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vide_le_cache_sans_toucher_au_reste() {
        let data = std::env::temp_dir().join(format!("unisson-{}", crate::random::secret()));
        let profile = data.join(PLAYER).join("EBWebView/Default");
        for (file, bytes) in [("Cache/Cache_Data/f_1", 700), ("GPUCache/data_0", 50), ("Network/Cookies", 30)] {
            let path = profile.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, vec![0; bytes]).unwrap();
        }
        assert_eq!(size(&data), 750);
        obey(&data);
        assert_eq!(size(&data), 750);
        assert!(empty_next_time(&data));
        obey(&data);
        assert_eq!(size(&data), 0);
        assert!(profile.join("Network/Cookies").exists());
        std::fs::remove_dir_all(data).unwrap();
    }
}
