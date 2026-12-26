//! Un faux GitHub qui signe, et un faux serveur de versions.

use std::io::{Cursor, Write as _};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::http::StatusCode;
use axum::response::{IntoResponse as _, Response};
use axum::routing::get;
use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use rsa::RsaPrivateKey;
use rsa::pkcs1v15::SigningKey;
use rsa::sha2::Sha256;
use rsa::signature::{SignatureEncoding as _, Signer as _};
use rsa::traits::PublicKeyParts as _;
use serde_json::json;
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use unisson_core::Updates;
use unisson_release::{PACKAGE_PATH, RELEASE_PATH, Release, audience, fingerprint};

/// La version en ligne et son fichier.
type Shelf = Arc<Mutex<Option<(Release, Vec<u8>)>>>;

pub struct Publisher {
    key: RsaPrivateKey,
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

fn encode(bytes: impl AsRef<[u8]>) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

impl Default for Publisher {
    fn default() -> Self {
        Self::new()
    }
}

impl Publisher {
    pub fn new() -> Self {
        // Petite clé : elle ne protège que des tests, et se tire vite.
        let key = RsaPrivateKey::new(&mut rsa::rand_core::OsRng, 1024).unwrap();
        let public = json!({ "keys": [{ "kty": "RSA", "alg": "RS256", "kid": "essai",
            "n": encode(key.n().to_bytes_be()), "e": encode(key.e().to_bytes_be()) }] });
        let shelf = Shelf::default();
        let (described, sent) = (Arc::clone(&shelf), Arc::clone(&shelf));
        let missing = || StatusCode::NOT_FOUND.into_response();
        let router = Router::new()
            .route("/cles", get(move || std::future::ready(axum::Json(public.clone()))))
            .route(
                RELEASE_PATH,
                get(move || {
                    let release = described.lock().unwrap().as_ref().map(|(release, _)| release.clone());
                    std::future::ready(release.map_or_else(missing, |release| -> Response { axum::Json(release).into_response() }))
                }),
            )
            .route(
                PACKAGE_PATH,
                get(move || {
                    let package = sent.lock().unwrap().as_ref().map(|(_, package)| package.clone());
                    std::future::ready(package.map_or_else(missing, |package| -> Response { package.into_response() }))
                }),
            );
        let runtime = Runtime::new().unwrap();
        let listener = runtime.block_on(TcpListener::bind("127.0.0.1:0")).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        runtime.spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { key, shelf, url, _runtime: runtime }
    }

    /// Jeton signé comme par GitHub. `changes` remplace des informations.
    pub fn proof(&self, audience: &str, changes: serde_json::Value) -> String {
        let mut claims = json!({
            "iss": "https://token.actions.githubusercontent.com", "aud": audience, "exp": 4_102_444_800_u64,
            "repository_id": "1512533478", "ref": "refs/heads/main",
        });
        for (name, value) in changes.as_object().into_iter().flatten() {
            claims[name] = value.clone();
        }
        let header = json!({ "alg": "RS256", "kid": "essai", "typ": "JWT" });
        let signed = format!("{}.{}", encode(header.to_string()), encode(claims.to_string()));
        let signature = SigningKey::<Sha256>::new(self.key.clone()).sign(signed.as_bytes());
        format!("{signed}.{}", encode(signature.to_bytes()))
    }

    /// Met une version en ligne. `tamper` peut la fausser d'abord.
    pub fn publish(&self, version: &str, package: Vec<u8>, tamper: impl FnOnce(&Self, &mut Release)) {
        let sha256 = fingerprint(&package);
        let proof = self.proof(&audience(version, &sha256), json!({}));
        let mut release = Release { version: version.to_owned(), sha256, size: package.len(), proof };
        tamper(self, &mut release);
        *self.shelf.lock().unwrap() = Some((release, package));
    }

    pub fn updates(&self, program: &Path, installed: &str) -> Updates {
        Updates {
            server: self.url.clone(),
            keys: format!("{}/cles", self.url),
            program: program.to_owned(),
            installed: installed.to_owned(),
            first_look: Duration::ZERO,
        }
    }
}
