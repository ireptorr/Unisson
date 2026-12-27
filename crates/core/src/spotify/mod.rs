//! Spotify : connexion (`auth`), appels (`api`) et modèles réduits (`model`).

mod api;
mod auth;
mod cache;
pub mod model;
mod pause;

pub use api::{Api, Control, LIKED, Play, RepeatMode, plain};
pub use auth::Auth;
pub use cache::FILE as ANSWERS;

#[derive(Debug, Clone, thiserror::Error)]
pub enum Error {
    #[error("aucun compte connecté")]
    LoggedOut,
    #[error("trop de requêtes, réessayer dans {0} s")]
    RateLimited(u64),
    #[error("Spotify refuse cette action")]
    Forbidden,
    /// Un refus des adresses internes, où ni Premium ni le Client ID n'y sont pour rien.
    #[error("Spotify refuse cette page à Unisson")]
    Refused,
    #[error("introuvable")]
    NotFound,
    #[error("Spotify injoignable : {0}")]
    Network(String),
    #[error("réponse inattendue de Spotify ({0})")]
    Unexpected(u16),
}

impl From<reqwest::Error> for Error {
    fn from(error: reqwest::Error) -> Self {
        // Sans l'adresse, qui peut contenir une recherche.
        Self::Network(error.without_url().to_string())
    }
}

pub type Result<T> = std::result::Result<T, Error>;
