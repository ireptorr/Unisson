//! Le transport vers les adresses internes : une session librespot, ou un faux Spotify en test.

use std::sync::{Arc, Mutex, PoisonError};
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
/// Où l'application de Spotify lit ses pages.
const PAGES: &str = "https://api-partner.spotify.com";
const QUERY: &str = "/pathfinder/v2/query";
const SPEECH: &str = "/client-tts/v1/fulfill";
const TIMEOUT: Duration = Duration::from_secs(20);

/// Une seule session pour toutes les copies : chacune compterait comme un appareil de plus.
#[derive(Clone)]
pub struct Door {
    auth: Arc<Auth>,
    http: reqwest::Client,
    proxy: Option<url::Url>,
    fake: Option<String>,
    session: Arc<Mutex<Option<Session>>>,
    /// Tenu pendant une connexion : deux demandes n'en ouvrent pas deux.
    opening: Arc<tokio::sync::Mutex<()>>,
}

/// Une demande enregistrée chez Spotify, que l'on ne désigne que par son nom et son empreinte.
#[derive(Debug, Clone, Copy)]
pub struct Operation {
    pub name: &'static str,
    pub hash: &'static str,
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
    pub fn new(auth: Arc<Auth>, http: reqwest::Client, fake: Option<String>, proxy: Option<&str>) -> Self {
        // Cette connexion-là ne sait passer que par un serveur HTTP.
        let proxy = proxy.and_then(|proxy| url::Url::parse(proxy).ok()).filter(|url| url.scheme() == "http");
        Self { auth, http, fake, proxy, session: Arc::default(), opening: Arc::default() }
    }

    pub fn close(&mut self) {
        if let Some(session) = self.session.lock().unwrap_or_else(PoisonError::into_inner).take() {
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
        read(path, &self.common(Method::POST, COMMON, path, "application/json", body.to_string().into_bytes()).await?)
    }

    pub async fn post_empty(&mut self, path: &str) -> Result<serde_json::Value> {
        read(path, &self.common(Method::POST, COMMON, path, "application/json", Vec::new()).await?)
    }

    /// Vrai pendant les tests, face à un faux Spotify.
    pub fn is_fake(&self) -> bool {
        self.fake.is_some()
    }

    /// Une page de l'application de Spotify.
    pub async fn page(&mut self, operation: Operation, variables: serde_json::Value) -> Result<serde_json::Value> {
        let body = serde_json::json!({
            "operationName": operation.name,
            "variables": variables,
            "extensions": { "persistedQuery": { "version": 1, "sha256Hash": operation.hash } },
        });
        let answer: serde_json::Value =
            read(QUERY, &self.common(Method::POST, PAGES, QUERY, "application/json", body.to_string().into_bytes()).await?)?;
        // Un refus arrive avec un code de réussite.
        if answer.get("errors").and_then(serde_json::Value::as_array).is_some_and(|errors| !errors.is_empty()) {
            tracing::warn!(operation = operation.name, "page refusée par Spotify");
            return Err(Error::Forbidden);
        }
        Ok(answer)
    }

    /// Pays du compte et jeton, que demande l'accueil.
    pub async fn place(&mut self) -> Result<(String, String)> {
        let token = self.auth.token().await?;
        if self.fake.is_some() {
            return Ok(("FR".to_owned(), token));
        }
        Ok((self.session().await?.country(), token))
    }

    /// Une demande de la messagerie, qui ne parle que protobuf.
    pub async fn post_proto(&mut self, path: &str, body: &impl prost::Message) -> Result<Vec<u8>> {
        self.common(Method::POST, COMMON, path, "application/x-protobuf", body.encode_to_vec()).await
    }

    /// Le compte connecté.
    pub async fn me(&mut self) -> Result<String> {
        if self.fake.is_some() {
            // Les jetons du faux Spotify portent le nom du compte.
            return Ok(self.auth.token().await?.trim_start_matches("token-").to_owned());
        }
        Ok(self.session().await?.username())
    }

    /// Comme [`Door::get`], mais à l'adresse commune.
    pub async fn get_common(&mut self, path: &str) -> Result<serde_json::Value> {
        read(path, &self.common(Method::GET, COMMON, path, "application/json", Vec::new()).await?)
    }

    pub async fn put_common(&mut self, path: &str) -> Result<serde_json::Value> {
        read(path, &self.common(Method::PUT, COMMON, path, "application/json", Vec::new()).await?)
    }

    /// Retire quelque chose du compte. La réponse est vide.
    pub async fn delete_common(&mut self, path: &str) -> Result<()> {
        self.common(Method::DELETE, COMMON, path, "application/json", Vec::new()).await.map(drop)
    }

    /// Fait dire ce texte par la voix du DJ. Rend l'adresse du son, valable quelques minutes.
    pub async fn speech(&mut self, words: &impl prost::Message) -> Result<String> {
        let response = self.ask(Method::POST, COMMON, SPEECH, "application/x-www-form-urlencoded", words.encode_to_vec()).await?;
        let status = response.status().as_u16();
        let address = response.headers().get(reqwest::header::LOCATION).and_then(|address| address.to_str().ok());
        let expected = |address: &&str| {
            let host = url::Url::parse(address).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_default();
            self.fake.is_some() || (address.starts_with("https://") && host.ends_with(".spotifycdn.com"))
        };
        address.filter(expected).map(str::to_owned).ok_or(Error::Unexpected(status))
    }

    async fn common(&mut self, method: Method, host: &str, path: &str, kind: &'static str, body: Vec<u8>) -> Result<Vec<u8>> {
        let response = self.ask(method, host, path, kind, body).await?;
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(response.bytes().await?.to_vec());
        }
        tracing::warn!(path = path.split('?').next(), status, "adresse commune refusée");
        Err(match status {
            403 => Error::Forbidden,
            404 => Error::NotFound,
            429 => Error::RateLimited(60),
            other => Error::Unexpected(other),
        })
    }

    /// Une demande signée comme celles de l'application de Spotify, sans juger la réponse.
    async fn ask(&mut self, method: Method, host: &str, path: &str, kind: &'static str, body: Vec<u8>) -> Result<reqwest::Response> {
        let work = async {
            let mut request = if let Some(fake) = &self.fake {
                self.http.request(method, format!("{fake}{path}")).bearer_auth(self.auth.token().await?)
            } else {
                let session = self.session().await?;
                let token = session.login5().auth_token().await.map_err(|error| refused(&error))?;
                let request = self.http.request(method, format!("{host}{path}")).bearer_auth(token.access_token);
                match session.spclient().client_token().await {
                    Ok(client) => request.header("client-token", client),
                    Err(_) => request,
                }
            };
            request = request.header(reqwest::header::CONTENT_TYPE, kind).header(reqwest::header::ACCEPT, accepted(kind));
            if let Ok(zone) = iana_time_zone::get_timezone() {
                // Le DJ salue selon l'heure qu'il est ici.
                request = request.header("time-zone", zone);
            }
            Ok(request.body(body).send().await?)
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
        let known = |door: &Self| {
            let session = door.session.lock().unwrap_or_else(PoisonError::into_inner);
            session.as_ref().filter(|session| !session.is_invalid()).cloned()
        };
        if let Some(session) = known(self) {
            return Ok(session);
        }
        let _opening = self.opening.lock().await;
        if let Some(session) = known(self) {
            return Ok(session);
        }
        let token = self.auth.token().await?;
        let session = Session::new(SessionConfig { proxy: self.proxy.clone(), ..SessionConfig::default() }, None);
        session.connect(Credentials::with_access_token(token), false).await.map_err(|error| {
            tracing::warn!(%error, "session des Jams refusée");
            refused(&error)
        })?;
        *self.session.lock().unwrap_or_else(PoisonError::into_inner) = Some(session.clone());
        Ok(session)
    }
}

/// La voix du DJ s'envoie comme un formulaire et revient en son : tout convient.
fn accepted(kind: &'static str) -> &'static str {
    if kind == "application/x-www-form-urlencoded" { "*/*" } else { kind }
}

fn read<T: DeserializeOwned>(path: &str, bytes: &[u8]) -> Result<T> {
    serde_json::from_slice(bytes).map_err(|error| {
        // Sans le contenu, qui nomme des gens.
        tracing::warn!(path = path.split('?').next(), %error, "réponse interne illisible");
        Error::Unexpected(200)
    })
}
