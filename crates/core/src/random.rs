use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

/// 256 bits au hasard, utilisables dans une adresse.
pub fn secret() -> String {
    let mut bytes = [0; 32];
    // Sans hasard, aucun secret n'est sûr : mieux vaut s'arrêter.
    getrandom::fill(&mut bytes).expect("générateur aléatoire du système indisponible");
    URL_SAFE_NO_PAD.encode(bytes)
}

pub fn digest(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
}

/// Un entier plus petit que `end`, qui doit être positif.
pub fn below(end: usize) -> usize {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).expect("générateur aléatoire du système indisponible");
    // Le biais du modulo ne s'entend pas dans l'ordre d'une playlist.
    usize::try_from(u64::from_le_bytes(bytes) % end.max(1) as u64).unwrap_or(0)
}

pub fn shuffle<T>(items: &mut [T]) {
    for last in (1..items.len()).rev() {
        items.swap(last, below(last + 1));
    }
}
