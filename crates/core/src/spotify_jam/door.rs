//! Le transport vers les adresses internes : une session librespot, ou un faux Spotify en test.

use std::sync::Arc;
use std::time::Duration;

use librespot_core::authentication::Credentials;
use librespot_core::error::ErrorKind;
use librespot_core::{Session, SessionConfig};
use reqwest::Method;
use serde::de::DeserializeOwned;

use crate::spotify::{Auth, Error, Result};

/// L'adresse commune à toutes les applications. Celle que choisit librespot dépend de la région et
/// ne connaît pas encore toutes les nouveautés.
const COMMON: &str = "https://spclient.wg.spotify.com";
const TIMEOUT: Duration = Duration::from_secs(20);

pub struct Door {
    auth: Arc<Auth>,
    http: reqwest::Client,
    fake: Option<String>,
    session: Option<Session>,
}

fn refused(error: &librespot_core::Error) -> Error {
    match error.kind {
        ErrorKind::NotFound => Error::NotFound,
        ErrorKind::PermissionDenied => Error::Forbidden,
        ErrorKind::Unauthenticated => Error::LoggedOut,
        ErrorKind::ResourceExhausted => Error::RateLimited(60),
        ErrorKind::InvalidArgument => Error::Unexpected(400),
        _ => Error::Network(error.to_string()),
    }
}

impl Door {
    pub fn new(auth: Arc<Auth>, http: reqwest::Client, fake: Option<String>) -> Self {
        Self { auth, http, fake, session: None }
    }

    pub fn close(&mut self) {
        if let Some(session) = self.session.take() {
            session.shutdown();
        }
    }

    pub async fn get<T: DeserializeOwned>(&mut self, path: &str) -> Result<T> {
        read(path, &self.call(Method::GET, path, None).await?)
    }

    pub async fn post<T: DeserializeOwned>(&mut self, path: &str) -> Result<T> {
        read(path, &self.call(Method::POST, path, None).await?)
    }

    pub async fn post_json<T: DeserializeOwned>(&mut self, path: &str, body: &serde_json::Value) -> Result<T> {
        read(path, &self.call(Method::POST, path, Some(body.to_string())).await?)
    }

    /// Comme [`Door::post_json`], mais à l'adresse commune et sans rien ajouter à la demande.
    pub async fn post_common(&mut self, path: &str, body: &serde_json::Value) -> Result<serde_json::Value> {
        read(path, &self.common(path, "application/json", body.to_string().into_bytes()).await?)
    }

    /// Une demande de la messagerie, qui ne parle que protobuf.
    pub async fn post_proto(&mut self, path: &str, body: &impl prost::Message) -> Result<Vec<u8>> {
        self.common(path, "application/x-protobuf", body.encode_to_vec()).await
    }

    /// Le compte connecté.
    pub async fn me(&mut self) -> Result<String> {
        if self.fake.is_some() {
            // Les jetons du faux Spotify portent le nom du compte.
            return Ok(self.auth.token().await?.trim_start_matches("token-").to_owned());
        }
        Ok(self.session().await?.username())
    }

    async fn common(&mut self, path: &str, kind: &'static str, body: Vec<u8>) -> Result<Vec<u8>> {
        if let Some(fake) = &self.fake {
            return self.call_fake(fake, Method::POST, path, body).await;
        }
        let work = async {
            let session = self.session().await?;
            let token = session.login5().auth_token().await.map_err(|error| refused(&error))?;
            let mut request = self.http.post(format!("{COMMON}{path}")).bearer_auth(token.access_token).body(body);
            request = request.header(reqwest::header::CONTENT_TYPE, kind).header(reqwest::header::ACCEPT, kind);
            if let Ok(client) = session.spclient().client_token().await {
                request = request.header("client-token", client);
            }
            let response = request.send().await?;
            let status = response.status().as_u16();
            if status == 200 {
                return Ok(response.bytes().await?.to_vec());
            }
            tracing::warn!(path, status, "adresse commune refusée");
            Err(match status {
                403 => Error::Forbidden,
                404 => Error::NotFound,
                429 => Error::RateLimited(60),
                other => Error::Unexpected(other),
            })
        };
        tokio::time::timeout(TIMEOUT, work).await.unwrap_or_else(|_| Err(Error::Network("délai dépassé".to_owned())))
    }

    /// Envoie sans attendre de contenu en retour.
    pub async fn send(&mut self, path: &str) -> Result<()> {
        self.call(Method::POST, path, None).await.map(drop)
    }

    async fn call(&mut self, method: Method, path: &str, body: Option<String>) -> Result<Vec<u8>> {
        let work = async {
            if let Some(fake) = &self.fake {
                return self.call_fake(fake, method, path, body.unwrap_or_default().into_bytes()).await;
            }
            let session = self.session().await?;
            let body = (method == Method::POST).then(|| body.unwrap_or_else(|| "{}".to_owned()));
            let mut headers = reqwest::header::HeaderMap::new();
            headers.insert(reqwest::header::CONTENT_TYPE, reqwest::header::HeaderValue::from_static("application/json"));
            let answer = session.spclient().request_as_json(&method, path, Some(headers), body.as_deref()).await;
            answer.map(|bytes| bytes.to_vec()).map_err(|error| {
                tracing::warn!(%method, path = path.split('?').next(), %error, "adresse interne refusée");
                refused(&error)
            })
        };
        tokio::time::timeout(TIMEOUT, work).await.unwrap_or_else(|_| Err(Error::Network("délai dépassé".to_owned())))
    }

    async fn call_fake(&self, fake: &str, method: Method, path: &str, body: Vec<u8>) -> Result<Vec<u8>> {
        let request = self.http.request(method, format!("{fake}{path}")).bearer_auth(self.auth.token().await?).body(body);
        let response = request.send().await?;
        match response.status().as_u16() {
            200..300 => Ok(response.bytes().await?.to_vec()),
            404 => Err(Error::NotFound),
            status => Err(Error::Unexpected(status)),
        }
    }

    async fn session(&mut self) -> Result<Session> {
        if let Some(session) = self.session.as_ref().filter(|session| !session.is_invalid()) {
            return Ok(session.clone());
        }
        let token = self.auth.token().await?;
        let session = Session::new(SessionConfig::default(), None);
        session.connect(Credentials::with_access_token(token), false).await.map_err(|error| {
            tracing::warn!(%error, "session des Jams refusée");
            refused(&error)
        })?;
        self.session = Some(session.clone());
        Ok(session)
    }
}

fn read<T: DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| {
        // Sans le contenu, qui nomme des gens.
        tracing::warn!(path = path.split('?').next(), %error, "réponse interne illisible");
        Error::Unexpected(200)
    })
}
