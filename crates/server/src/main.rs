use std::path::PathBuf;

use anyhow::Context;
use tracing_subscriber::EnvFilter;
use unisson_server::{Config, serve};

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")))
        .with_writer(std::io::stderr)
        .init();

    let port: u16 = match std::env::var("PORT") {
        Ok(port) => port.parse().context("PORT n'est pas un numéro de port")?,
        Err(_) => 8975,
    };
    let database = std::env::var_os("UNISSON_DATABASE").map_or_else(|| PathBuf::from("unisson.db"), PathBuf::from);
    let config = Config { database, ..Config::default() };

    let listener = tokio::net::TcpListener::bind(("0.0.0.0", port)).await.context("port indisponible")?;
    tracing::info!(port, "serveur prêt");
    serve(listener, config, shutdown()).await
}

/// Ctrl+C en local, SIGTERM quand un hébergeur arrête le conteneur.
async fn shutdown() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        let Ok(mut terminate) = signal(SignalKind::terminate()) else { return interrupt.await };
        tokio::select! {
            () = interrupt => {}
            _ = terminate.recv() => {}
        }
    }
    #[cfg(not(unix))]
    interrupt.await;
}
