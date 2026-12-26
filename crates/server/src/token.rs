//! Valeurs aléatoires et empreintes.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use unisson_protocol::limits::{CODE_ALPHABET, CODE_CHARS};

fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0; N];
    // Sans hasard, aucun secret n'est sûr : mieux vaut s'arrêter.
    getrandom::fill(&mut bytes).expect("générateur aléatoire du système indisponible");
    bytes
}

pub fn secret() -> String {
    URL_SAFE_NO_PAD.encode(random::<32>())
}

pub fn user_id() -> String {
    URL_SAFE_NO_PAD.encode(random::<12>())
}

/// L'alphabet compte 32 signes : le reste de la division est sans biais.
pub fn code() -> String {
    random::<CODE_CHARS>().iter().map(|byte| char::from(CODE_ALPHABET[usize::from(*byte) % CODE_ALPHABET.len()])).collect()
}

pub fn digest(text: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(text.as_bytes()))
}
