//! Connexion OAuth avec PKCE : aucun secret d'application.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use serde::Deserialize;
use url::Url;

use super::{Error, Result};
use crate::random;
use crate::secrets::Secrets;
use crate::settings::Settings;

const SCOPES: &str = "streaming user-read-email user-read-private user-read-playback-state user-modify-playback-state \
user-read-currently-playing user-read-recently-played user-top-read user-library-read user-library-modify user-follow-read \
user-follow-modify playlist-read-private playlist-read-collaborative playlist-modify-public playlist-modify-private \
ugc-image-upload user-read-playback-position";
/// Un jeton est renouvelé un peu avant sa fin, pour ne pas expirer en route.
const MARGIN: Duration = Duration::from_secs(60);

struct Access {
    token: String,
    until: Instant,
}

struct Pending {
    verifier: String,
    state: String,
}

pub struct Auth {
    http: reqwest::Client,
    secrets: Arc<Secrets>,
    accounts: String,
    redirect: String,
    scopes: &'static str,
    client_id: Mutex<Option<String>>,
    pending: Mutex<Option<Pending>>,
    /// Verrou asynchrone : dix appels simultanés ne déclenchent qu'un renouvellement.
    access: tokio::sync::Mutex<Option<Access>>,
    /// Compte connecté par une version qui demandait moins d'autorisations.
    outdated: AtomicBool,
    /// Prévenu quand Spotify ne veut plus de la connexion gardée.
    revoked: tokio::sync::Notify,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: u64,
    refresh_token: Option<String>,
    scope: Option<String>,
}

fn secret_name(client_id: &str) -> String {
    format!("spotify:{client_id}")
}

impl Auth {
    pub fn new(http: reqwest::Client, secrets: Arc<Secrets>, settings: &Settings, accounts: String, redirect: String) -> Self {
        Self::for_client(http, secrets, settings.get().client_id, SCOPES, accounts, redirect)
    }

    /// Connexion au nom d'une autre application, gardée à part de celle de l'utilisateur.
    pub fn for_client(
        http: reqwest::Client,
        secrets: Arc<Secrets>,
        client_id: Option<String>,
        scopes: &'static str,
        accounts: String,
        redirect: String,
    ) -> Self {
        Self {
            http,
            secrets,
            accounts,
            redirect,
            scopes,
            client_id: Mutex::new(client_id),
            pending: Mutex::new(None),
            access: tokio::sync::Mutex::new(None),
            outdated: AtomicBool::new(false),
            revoked: tokio::sync::Notify::new(),
        }
    }

    pub fn redirect(&self) -> &str {
        &self.redirect
    }

    fn client_id(&self) -> Option<String> {
        self.client_id.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub async fn set_client_id(&self, id: String) {
        *self.access.lock().await = None;
        *self.client_id.lock().unwrap_or_else(PoisonError::into_inner) = Some(id);
    }

    /// Il manque une autorisation que seule une nouvelle connexion peut donner.
    pub fn outdated(&self) -> bool {
        self.outdated.load(Ordering::Relaxed)
    }

    /// Attend que Spotify refuse la connexion gardée : mot de passe changé, accès retiré.
    pub async fn revoked(&self) {
        self.revoked.notified().await;
    }

    pub fn logged_in(&self) -> bool {
        self.client_id().is_some_and(|id| self.secrets.load(&secret_name(&id)).is_some())
    }

    /// Prépare une connexion et rend la page de Spotify à ouvrir.
    pub fn begin(&self) -> Result<Url> {
        let client_id = self.client_id().ok_or(Error::LoggedOut)?;
        let (verifier, state) = (random::secret(), random::secret());
        let challenge = random::digest(&verifier);
        let url = Url::parse_with_params(
            &format!("{}/authorize", self.accounts),
            [
                ("client_id", client_id.as_str()),
                ("response_type", "code"),
                ("redirect_uri", &self.redirect),
                ("scope", self.scopes),
                ("state", &state),
                ("code_challenge_method", "S256"),
                ("code_challenge", &challenge),
            ],
        )
        .map_err(|error| Error::Network(error.to_string()))?;
        *self.pending.lock().unwrap_or_else(PoisonError::into_inner) = Some(Pending { verifier, state });
        Ok(url)
    }

    pub async fn finish(&self, code: &str, state: &str) -> Result<()> {
        let verifier = {
            let mut pending = self.pending.lock().unwrap_or_else(PoisonError::into_inner);
            // Un retour qui ne vient pas de notre demande ne doit pas annuler celle en cours.
            pending.take_if(|pending| pending.state == state).ok_or(Error::Forbidden)?.verifier
        };
        let client_id = self.client_id().ok_or(Error::LoggedOut)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", &self.redirect),
            ("client_id", &client_id),
            ("code_verifier", &verifier),
        ];
        let mut access = self.access.lock().await;
        *access = Some(self.exchange(&client_id, &form).await?);
        Ok(())
    }

    pub async fn logout(&self) {
        *self.access.lock().await = None;
        if let Some(id) = self.client_id() {
            self.secrets.forget(&secret_name(&id));
        }
    }

    /// Oublie un jeton que Spotify vient de refuser, s'il n'a pas déjà été remplacé.
    pub async fn reject(&self, token: &str) {
        self.access.lock().await.take_if(|access| access.token == token);
    }

    pub async fn token(&self) -> Result<String> {
        let mut access = self.access.lock().await;
        if let Some(access) = access.as_ref().filter(|access| access.until > Instant::now()) {
            return Ok(access.token.clone());
        }
        let client_id = self.client_id().ok_or(Error::LoggedOut)?;
        let refresh = self.secrets.load(&secret_name(&client_id)).ok_or(Error::LoggedOut)?;
        let form = [("grant_type", "refresh_token"), ("refresh_token", &refresh), ("client_id", &client_id)];
        match self.exchange(&client_id, &form).await {
            Ok(fresh) => Ok(access.insert(fresh).token.clone()),
            // Accès retiré par l'utilisateur ou jeton périmé : il faut se reconnecter.
            Err(Error::Forbidden) => {
                self.secrets.forget(&secret_name(&client_id));
                self.revoked.notify_one();
                Err(Error::LoggedOut)
            }
            Err(error) => Err(error),
        }
    }

    async fn exchange(&self, client_id: &str, form: &[(&str, &str)]) -> Result<Access> {
        let response = self.http.post(format!("{}/api/token", self.accounts)).form(form).send().await?;
        match response.status().as_u16() {
            200 => {}
            400 | 401 => return Err(Error::Forbidden),
            status => return Err(Error::Unexpected(status)),
        }
        let tokens: Tokens = response.json().await?;
        if let Some(refresh) = &tokens.refresh_token {
            self.secrets.save(&secret_name(client_id), refresh);
        }
        if let Some(granted) = &tokens.scope {
            let granted: Vec<_> = granted.split_whitespace().collect();
            self.outdated.store(SCOPES.split_whitespace().any(|scope| !granted.contains(&scope)), Ordering::Relaxed);
        }
        let lifetime = Duration::from_secs(tokens.expires_in).saturating_sub(MARGIN);
        Ok(Access { token: tokens.access_token, until: Instant::now() + lifetime })
    }
}
