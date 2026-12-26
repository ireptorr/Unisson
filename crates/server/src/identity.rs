use std::time::Duration;

use serde::Deserialize;
use tokio::sync::Semaphore;
use unisson_protocol::Profile;

use crate::token;

const TIMEOUT: Duration = Duration::from_secs(8);
/// Borne les appels vers Spotify quand beaucoup de connexions arrivent d'un coup.
const PARALLEL_CHECKS: usize = 8;

#[derive(Debug, thiserror::Error)]
pub enum IdentityError {
    #[error("jeton refusé par Spotify")]
    Refused,
    #[error("Spotify injoignable")]
    Unreachable,
}

/// Compte Spotify vérifié. L'identifiant Spotify n'est gardé qu'en empreinte.
pub struct Verified {
    pub account: String,
    pub name: String,
    pub image: Option<String>,
}

pub struct Identity {
    http: reqwest::Client,
    url: String,
    slots: Semaphore,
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

impl Identity {
    pub fn new(api: String) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(Self { http, url: format!("{api}/v1/me"), slots: Semaphore::new(PARALLEL_CHECKS) })
    }

    pub async fn verify(&self, spotify_token: &str) -> Result<Verified, IdentityError> {
        let _slot = self.slots.acquire().await.map_err(|_| IdentityError::Unreachable)?;
        let response = self.http.get(&self.url).bearer_auth(spotify_token).send().await.map_err(|_| IdentityError::Unreachable)?;
        match response.status().as_u16() {
            200 => {}
            400 | 401 | 403 => return Err(IdentityError::Refused),
            status => {
                tracing::warn!(status, "vérification de compte impossible");
                return Err(IdentityError::Unreachable);
            }
        }
        let me: Me = response.json().await.map_err(|_| IdentityError::Unreachable)?;
        let profile = Profile {
            id: String::new(),
            name: me.display_name.unwrap_or_default(),
            image: me.images.into_iter().next().map(|image| image.url),
        }
        .sanitized();
        Ok(Verified { account: token::digest(&me.id), name: profile.name, image: profile.image })
    }
}
