use serde::Deserialize;
use unisson_protocol::Profile;

use crate::token;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("jeton refusé par Spotify")]
    Refused,
    #[error("Spotify injoignable")]
    Unreachable,
}

/// Compte Spotify vérifié. L'identifiant Spotify n'est gardé qu'en empreinte.
#[derive(Debug)]
pub struct Verified {
    pub(crate) account: String,
    pub(crate) name: String,
    pub(crate) image: Option<String>,
}

#[derive(Deserialize)]
struct Me {
    id: String,
    display_name: Option<String>,
    #[serde(default)]
    images: Vec<Image>,
}

#[derive(Deserialize)]
struct Image {
    url: String,
}

impl Verified {
    /// Lit la réponse de Spotify à `/v1/me`, demandée avec le jeton à vérifier.
    pub fn from_spotify(status: u16, body: &[u8]) -> Result<Self, IdentityError> {
        match status {
            200 => {}
            400 | 401 | 403 => return Err(IdentityError::Refused),
            _ => {
                tracing::warn!(status, "vérification de compte impossible");
                return Err(IdentityError::Unreachable);
            }
        }
        let me: Me = serde_json::from_slice(body).map_err(|_| IdentityError::Unreachable)?;
        let profile = Profile {
            id: String::new(),
            name: me.display_name.unwrap_or_default(),
            image: me.images.into_iter().next().map(|image| image.url),
        }
        .sanitized();
        Ok(Self { account: token::digest(&me.id), name: profile.name, image: profile.image })
    }
}
