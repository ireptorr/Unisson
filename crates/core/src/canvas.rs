//! La courte vidéo en boucle qu'un artiste attache à un titre, le « Canvas » de Spotify.
//!
//! C'est un fichier ordinaire, sans protection. La page du lecteur le découpe en images : aucun
//! décodeur vidéo n'entre dans l'application. Un clip musical, lui, est protégé et reste chez Spotify.

use std::time::Duration;

use serde_json::{Value, json};

use crate::discover::Discover;
use crate::spotify::{Error, Result};
use crate::spotify_jam::Operation;

const CANVAS: Operation = Operation { name: "canvas", hashes: &["575138ab27cd5c1b3e54da54d0a7cc8d85485402de26340c2145f0f6bb5e7a9f"] };
const MAX_BYTES: usize = 12 * 1024 * 1024;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Canvas {
    pub uri: String,
    /// En JPEG. Vide tant que la vidéo n'est pas là, ou si le titre n'en a pas.
    pub frames: Vec<Vec<u8>>,
    pub step: Duration,
}

/// Seulement chez Spotify : l'adresse vient d'une réponse que l'on ne maîtrise pas.
fn trusted(address: &str, fake: bool) -> bool {
    let Ok(url) = url::Url::parse(address) else { return false };
    let host = url.host_str().unwrap_or_default();
    (url.scheme() == "https" && host.ends_with(".scdn.co")) || (fake && host == "127.0.0.1")
}

impl Discover {
    /// Le fichier de la vidéo de ce titre, s'il en a une.
    pub async fn canvas(&self, uri: &str) -> Result<Option<Vec<u8>>> {
        if !self.inside() {
            return Ok(None);
        }
        let fake = self.door()?.is_fake();
        let page = self.page(CANVAS, json!({ "trackUri": uri })).await?;
        let Some(address) = page.pointer("/data/trackUnion/canvas/url").and_then(Value::as_str).filter(|address| trusted(address, fake))
        else {
            return Ok(None);
        };
        let mut response = self.http().get(address).send().await?;
        if response.status() != reqwest::StatusCode::OK {
            return Err(Error::Unexpected(response.status().as_u16()));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BYTES {
                return Ok(None);
            }
        }
        Ok(Some(bytes))
    }
}

/// Certains titres n'ont qu'une image fixe.
pub fn is_picture(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xff, 0xd8, 0xff]) || bytes.starts_with(b"\x89PNG")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ne_telecharge_que_chez_spotify() {
        assert!(trusted("https://canvaz.scdn.co/upload/a.cnvs.mp4", false));
        for refused in ["http://canvaz.scdn.co/a", "https://scdn.co.exemple.fr/a", "file:///etc/passwd", "http://127.0.0.1/a", ""] {
            assert!(!trusted(refused, false), "{refused}");
        }
    }
}
