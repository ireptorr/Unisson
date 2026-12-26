//! Une version publiée et la preuve qu'elle vient bien de notre dépôt.
//!
//! Aucune clé secrète à garder : au moment de publier, GitHub signe un jeton OIDC qui nomme le
//! dépôt et la branche. Son audience, que nous choisissons, porte le numéro de version et
//! l'empreinte du fichier. L'application vérifie ce jeton avant d'installer quoi que ce soit :
//! même quelqu'un qui prendrait la main sur le serveur ne pourrait pas lui faire accepter
//! un autre programme.

use std::fmt::{self, Write as _};
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rsa::pkcs1v15::{Signature, VerifyingKey};
use rsa::signature::Verifier as _;
use rsa::{BigUint, RsaPublicKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest as _, Sha256};

/// Décrit la dernière version. Une requête `PUT` y publie la suivante.
pub const RELEASE_PATH: &str = "/version";
/// Le fichier lui-même. L'adresse sert aussi à un ami qui installe Unisson pour la première fois.
pub const PACKAGE_PATH: &str = "/Unisson-windows.zip";
/// Numéro de la version envoyée avec un `PUT`.
pub const VERSION_HEADER: &str = "x-unisson-version";
/// Empreinte du fichier envoyé avec un `PUT`.
pub const FINGERPRINT_HEADER: &str = "x-unisson-sha256";
pub const PACKAGE_BYTES: usize = 48 * 1024 * 1024;

/// Clés publiques de GitHub.
pub const KEYS_URL: &str = "https://token.actions.githubusercontent.com/.well-known/jwks";
const ISSUER: &str = "https://token.actions.githubusercontent.com";
/// Numéro du dépôt : contrairement au nom, il ne peut pas être repris par quelqu'un d'autre.
const REPOSITORY_ID: &str = "1512533478";
const BRANCH: &str = "refs/heads/main";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(u32, u32, u32);

impl FromStr for Version {
    type Err = Refused;

    fn from_str(text: &str) -> Result<Self, Refused> {
        let mut parts = text.split('.').map(|part| part.parse().map_err(|_| Refused::Unreadable));
        let mut next = || parts.next().unwrap_or(Err(Refused::Unreadable));
        let version = Self(next()?, next()?, next()?);
        if parts.next().is_none() { Ok(version) } else { Err(Refused::Unreadable) }
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Release {
    pub version: String,
    /// Empreinte SHA-256 du fichier, en hexadécimal.
    pub sha256: String,
    pub size: usize,
    /// Jeton signé par GitHub.
    pub proof: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    #[error("version ou preuve illisible")]
    Unreadable,
    #[error("signature inconnue ou fausse")]
    Forged,
    #[error("preuve faite pour autre chose")]
    OffTopic,
    #[error("fichier différent de celui qui a été publié")]
    Altered,
}

pub fn fingerprint(package: &[u8]) -> String {
    Sha256::digest(package).iter().fold(String::with_capacity(64), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

/// Ce que GitHub signe avec le nom du dépôt.
pub fn audience(version: &str, sha256: &str) -> String {
    format!("unisson {version} {sha256}")
}

/// Les clés publiées par GitHub, au format JWKS.
#[derive(Debug, Clone, Deserialize)]
pub struct Keys {
    keys: Vec<Key>,
}

#[derive(Debug, Clone, Deserialize)]
struct Key {
    kid: String,
    #[serde(default)]
    n: String,
    #[serde(default)]
    e: String,
}

#[derive(Deserialize)]
struct Header {
    alg: String,
    kid: String,
}

#[derive(Deserialize)]
struct Claims {
    iss: String,
    aud: String,
    exp: u64,
    repository_id: String,
    #[serde(rename = "ref")]
    branch: String,
}

fn decode(text: &str) -> Result<Vec<u8>, Refused> {
    URL_SAFE_NO_PAD.decode(text).map_err(|_| Refused::Unreadable)
}

fn parse<'a, T: Deserialize<'a>>(bytes: &'a [u8]) -> Result<T, Refused> {
    serde_json::from_slice(bytes).map_err(|_| Refused::Unreadable)
}

impl Release {
    /// Vérifie que cette version a été publiée par notre dépôt. Rend l'échéance du jeton, en
    /// secondes Unix : elle compte pour celui qui reçoit la publication, pas pour qui l'installe
    /// des mois plus tard.
    pub fn verify(&self, keys: &Keys) -> Result<u64, Refused> {
        let (signed, signature) = self.proof.rsplit_once('.').ok_or(Refused::Unreadable)?;
        let (header, claims) = signed.split_once('.').ok_or(Refused::Unreadable)?;
        let header = decode(header)?;
        let header: Header = parse(&header)?;
        if header.alg != "RS256" {
            return Err(Refused::Forged);
        }
        let key = keys.keys.iter().find(|key| key.kid == header.kid).ok_or(Refused::Forged)?;
        let number = |text: &str| decode(text).map(|bytes| BigUint::from_bytes_be(&bytes));
        let key = RsaPublicKey::new(number(&key.n)?, number(&key.e)?).map_err(|_| Refused::Forged)?;
        let signature = Signature::try_from(decode(signature)?.as_slice()).map_err(|_| Refused::Forged)?;
        VerifyingKey::<Sha256>::new(key).verify(signed.as_bytes(), &signature).map_err(|_| Refused::Forged)?;

        let claims = decode(claims)?;
        let claims: Claims = parse(&claims)?;
        let ours = claims.iss == ISSUER
            && claims.repository_id == REPOSITORY_ID
            && claims.branch == BRANCH
            && claims.aud == audience(&self.version, &self.sha256);
        if ours { Ok(claims.exp) } else { Err(Refused::OffTopic) }
    }

    /// Vérifie que le fichier reçu est bien celui de cette version.
    pub fn matches(&self, package: &[u8]) -> Result<(), Refused> {
        if fingerprint(package) == self.sha256 { Ok(()) } else { Err(Refused::Altered) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_versions_se_comparent_par_nombres() {
        let version = |text: &str| text.parse::<Version>();
        assert!(version("0.10.0").unwrap() > version("0.9.12").unwrap());
        assert_eq!(version("1.2.3").unwrap().to_string(), "1.2.3");
        for refused in ["", "1.2", "1.2.3.4", "1.2.x", "v1.2.3"] {
            assert_eq!(version(refused), Err(Refused::Unreadable), "{refused}");
        }
    }
}
