//! Serveur social d'Unisson.
//!
//! - [`identity`] vérifie auprès de Spotify à qui appartient un compte ;
//! - [`store`] garde comptes, amitiés et messages dans SQLite ;
//! - [`jam`] contient les règles d'un jam, sans réseau ;
//! - [`hub`] relie le tout aux connexions ouvertes ;
//! - [`http`] expose les routes et la WebSocket.

mod clock;
mod http;
mod hub;
mod identity;
mod jam;
mod limiter;
mod store;
mod token;

use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use tokio::net::TcpListener;

use crate::hub::Hub;
use crate::identity::Identity;
use crate::store::Store;

/// Fréquence à laquelle les jams passent au titre suivant.
const JAM_TICK: Duration = Duration::from_millis(200);

#[derive(Debug, Clone)]
pub struct Config {
    pub database: PathBuf,
    pub spotify_api: String,
    /// Temps laissé à un membre déconnecté pour retrouver sa place dans le jam.
    pub jam_grace: Duration,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            database: PathBuf::from("unisson.db"),
            // Remplaçable pour les tests de bout en bout.
            spotify_api: std::env::var("UNISSON_SPOTIFY_API").unwrap_or_else(|_| "https://api.spotify.com".to_owned()),
            jam_grace: Duration::from_secs(60),
        }
    }
}

pub async fn serve(listener: TcpListener, config: Config, shutdown: impl Future<Output = ()> + Send + 'static) -> anyhow::Result<()> {
    let store = Store::open(&config.database)?;
    let hub = Arc::new(Hub::new(store, config.jam_grace));
    let identity = Identity::new(config.spotify_api)?;

    let ticker = tokio::spawn({
        let hub = Arc::clone(&hub);
        async move {
            let mut interval = tokio::time::interval(JAM_TICK);
            loop {
                interval.tick().await;
                hub.tick();
            }
        }
    });
    let stopping = {
        let hub = Arc::clone(&hub);
        async move {
            shutdown.await;
            // Sans cela, l'arrêt attendrait que chaque application se déconnecte d'elle-même.
            hub.disconnect_all();
        }
    };
    let served = axum::serve(listener, http::router(hub, identity)).with_graceful_shutdown(stopping).await;
    ticker.abort();
    Ok(served?)
}
