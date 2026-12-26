//! Les versions publiées sur un faux GitHub, qui redirige comme le vrai.

use std::collections::HashMap;
use std::io::{Cursor, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::extract::{Path as Asked, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Redirect, Response};
use axum::routing::get;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use unisson_core::Updates;

/// Contenu servi à chaque adresse.
type Shelf = Arc<Mutex<HashMap<String, Vec<u8>>>>;

pub struct Publisher {
    shelf: Shelf,
    url: String,
    _runtime: Runtime,
}

/// Un fichier publié, avec ces contenus.
pub fn package(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, content) in files {
        archive.start_file(format!("Unisson/{name}"), zip::write::SimpleFileOptions::default()).unwrap();
        archive.write_all(content).unwrap();
    }
    archive.finish().unwrap().into_inner()
}

async fn stored(State(shelf): State<Shelf>, Asked(path): Asked<String>) -> Response {
    let content = shelf.lock().unwrap().get(&path).cloned();
    content.map_or_else(|| StatusCode::NOT_FOUND.into_response(), |content| content.into_response())
}

async fn redirected(State(shelf): State<Shelf>, Asked(path): Asked<String>) -> Response {
    if shelf.lock().unwrap().contains_key(&path) {
        Redirect::temporary(&format!("/stockage/{path}")).into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}

impl Default for Publisher {
    fn default() -> Self {
        Self::new()
    }
}

impl Publisher {
    pub fn new() -> Self {
        let shelf = Shelf::default();
        let router = Router::new()
            .route("/stockage/{*path}", get(stored))
            .route("/releases/{*path}", get(redirected))
            .with_state(Arc::clone(&shelf));
        let runtime = Runtime::new().unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}/releases", listener.local_addr().unwrap());
        runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { shelf, url, _runtime: runtime }
    }

    pub fn publish(&self, version: &str, package: Vec<u8>) {
        let sha256 = format!("{:x}", Sha256::digest(&package));
        self.shelf.lock().unwrap().insert(format!("download/v{version}/Unisson-windows.zip"), package);
        self.announce(version, &sha256);
    }

    /// Change seulement la description de la dernière version.
    pub fn announce(&self, version: &str, sha256: &str) {
        let description = json!({ "version": version, "sha256": sha256 }).to_string();
        self.shelf.lock().unwrap().insert("latest/download/version.json".to_owned(), description.into_bytes());
    }

    pub fn updates(&self, program: &Path, installed: &str) -> Updates {
        Updates { releases: self.url.clone(), program: program.to_owned(), installed: installed.to_owned(), first_look: Duration::ZERO }
    }
}
