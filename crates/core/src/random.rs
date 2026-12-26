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
