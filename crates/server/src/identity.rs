use std::time::Duration;

use tokio::sync::Semaphore;
use unisson_social::{IdentityError, Verified};

const TIMEOUT: Duration = Duration::from_secs(8);
/// Borne les appels vers Spotify quand beaucoup de connexions arrivent d'un coup.
const PARALLEL_CHECKS: usize = 8;

pub struct Identity {
    http: reqwest::Client,
    url: String,
    slots: Semaphore,
}

impl Identity {
    pub fn new(api: &str) -> anyhow::Result<Self> {
        let http = reqwest::Client::builder().timeout(TIMEOUT).redirect(reqwest::redirect::Policy::none()).build()?;
        Ok(Self { http, url: format!("{api}/v1/me"), slots: Semaphore::new(PARALLEL_CHECKS) })
    }

    pub async fn verify(&self, spotify_token: &str) -> Result<Verified, IdentityError> {
        let _slot = self.slots.acquire().await.map_err(|_| IdentityError::Unreachable)?;
        let response = self.http.get(&self.url).bearer_auth(spotify_token).send().await.map_err(|_| IdentityError::Unreachable)?;
        let status = response.status().as_u16();
        let body = response.bytes().await.map_err(|_| IdentityError::Unreachable)?;
        Verified::from_spotify(status, &body)
    }
}
