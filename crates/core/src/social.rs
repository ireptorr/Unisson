//! Liaison avec le serveur social : ouvre la session, garde la connexion en
//! vie et la rétablit, mesure l'écart d'horloge pour les jams.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use futures_util::{SinkExt, StreamExt};
use tokio::sync::{Mutex, mpsc, watch};
use tokio::time::{Instant, interval, sleep, timeout};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::http::header::AUTHORIZATION;
use tokio_tungstenite::tungstenite::{self, Message as Frame};
use unisson_protocol::{ClientMessage, ErrorCode, LOGIN_PATH, LoginRequest, LoginResponse, PROTOCOL_VERSION, SOCKET_PATH, ServerMessage};

use crate::conductor::Input;
use crate::secrets::Secrets;
use crate::settings::Settings;
use crate::spotify::Auth;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(30);
const PING_EVERY: Duration = Duration::from_secs(15);
/// Le serveur envoie un ping toutes les 20 s : au-delà, la connexion est morte.
const SILENCE: Duration = Duration::from_secs(50);
/// Premières mesures d'horloge, rapprochées.
const FIRST_PINGS: usize = 4;
const FIRST_PING_GAP: Duration = Duration::from_millis(250);
const COMMANDS: usize = 64;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    /// Aucun serveur configuré, ou pas de compte Spotify connecté.
    #[default]
    Off,
    Connecting,
    Online,
    /// Le serveur a refusé : réessayer n'y changerait rien.
    Refused,
    /// Le serveur parle une version plus récente.
    Outdated,
}

#[derive(Debug, thiserror::Error)]
enum LinkError {
    #[error("refusé par le serveur")]
    Refused,
    #[error("application trop ancienne")]
    Outdated,
    #[error("{0}")]
    Broken(String),
}

/// La liaison elle-même. Ce qu'elle reçoit part au chef d'orchestre.
pub struct Link {
    commands: Mutex<mpsc::Receiver<ClientMessage>>,
    sender: mpsc::Sender<ClientMessage>,
    /// Chaque changement relance la liaison depuis le début.
    restart: watch::Sender<u64>,
    status: watch::Sender<Status>,
    http: reqwest::Client,
    auth: Arc<Auth>,
    secrets: Arc<Secrets>,
    settings: Arc<Settings>,
    inputs: mpsc::UnboundedSender<Input>,
}

pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX))
}

fn secret_name(server: &str) -> String {
    format!("social:{server}")
}

/// Garde la mesure faite pendant l'aller-retour le plus court, la plus juste.
#[derive(Default)]
struct Clock {
    best: Option<u64>,
}

impl Clock {
    /// Écart à ajouter à l'heure locale pour obtenir celle du serveur, s'il s'est précisé.
    fn measure(&mut self, sent: u64, server: u64, received: u64) -> Option<i64> {
        let trip = received.checked_sub(sent)?;
        if self.best.is_some_and(|best| trip > best) {
            // Le seuil remonte lentement, pour suivre une horloge qui dérive.
            self.best = self.best.map(|best| best + 1);
            return None;
        }
        self.best = Some(trip);
        i64::try_from(server).ok()?.checked_sub(i64::try_from(sent + trip / 2).ok()?)
    }
}

impl Link {
    pub fn start(
        http: reqwest::Client,
        auth: Arc<Auth>,
        secrets: Arc<Secrets>,
        settings: Arc<Settings>,
        inputs: mpsc::UnboundedSender<Input>,
    ) -> Arc<Self> {
        let (sender, commands) = mpsc::channel(COMMANDS);
        let link = Arc::new(Self {
            commands: Mutex::new(commands),
            sender,
            restart: watch::Sender::new(0),
            status: watch::Sender::new(Status::Off),
            http,
            auth,
            secrets,
            settings,
            inputs,
        });
        tokio::spawn(Arc::clone(&link).run());
        link
    }

    /// Repart de zéro : autre serveur ou autre compte.
    pub fn restart(&self) {
        self.restart.send_modify(|turn| *turn += 1);
    }

    /// Oublie la session avant de changer de compte Spotify.
    pub fn sign_out(&self) {
        if let Some(server) = self.settings.get().server {
            self.secrets.forget(&secret_name(&server));
        }
        self.restart();
    }

    /// Faux hors ligne : mieux vaut le dire que de garder un message qui partirait plus tard.
    pub fn send(&self, message: ClientMessage) -> bool {
        *self.status.borrow() == Status::Online && self.sender.try_send(message).is_ok()
    }

    fn set_status(&self, status: Status) {
        self.status.send_replace(status);
        self.tell(Input::Link(status));
    }

    fn tell(&self, input: Input) {
        // Le chef d'orchestre ne s'arrête qu'avec toute l'application.
        let _ = self.inputs.send(input);
    }

    async fn run(self: Arc<Self>) {
        let mut restart = self.restart.subscribe();
        loop {
            if restart.changed().await.is_err() {
                return;
            }
            loop {
                restart.mark_unchanged();
                tokio::select! {
                    changed = restart.changed() => if changed.is_err() { return },
                    () = self.keep_alive() => break,
                }
            }
        }
    }

    /// Reste connecté tant que c'est possible ; rend la main quand il n'y a plus rien à tenter.
    async fn keep_alive(&self) {
        let mut wait = FIRST_RETRY;
        loop {
            let values = self.settings.get();
            let Some(server) = values.server.filter(|_| values.preferences.codes && self.auth.logged_in()) else {
                return self.set_status(Status::Off);
            };
            self.set_status(Status::Connecting);
            let started = Instant::now();
            match self.link(&server).await {
                Ok(()) => {}
                Err(LinkError::Refused) => return self.set_status(Status::Refused),
                Err(LinkError::Outdated) => return self.set_status(Status::Outdated),
                Err(LinkError::Broken(error)) => tracing::warn!(%error, "liaison sociale coupée"),
            }
            if started.elapsed() > LAST_RETRY {
                wait = FIRST_RETRY;
            }
            self.set_status(Status::Connecting);
            sleep(wait).await;
            wait = (wait * 2).min(LAST_RETRY);
        }
    }

    async fn login(&self, server: &str) -> Result<String, LinkError> {
        let broken = |error: &dyn std::fmt::Display| LinkError::Broken(error.to_string());
        let spotify_token = self.auth.token().await.map_err(|error| broken(&error))?;
        let request = LoginRequest { protocol: PROTOCOL_VERSION, spotify_token };
        let response = self.http.post(format!("{server}{LOGIN_PATH}")).json(&request).send().await.map_err(|error| broken(&error))?;
        match response.status().as_u16() {
            200 => {}
            401 => return Err(LinkError::Refused),
            426 => return Err(LinkError::Outdated),
            status => return Err(LinkError::Broken(format!("connexion refusée ({status})"))),
        }
        let session = response.json::<LoginResponse>().await.map_err(|error| broken(&error))?.session;
        self.secrets.save(&secret_name(server), &session);
        Ok(session)
    }

    async fn link(&self, server: &str) -> Result<(), LinkError> {
        let name = secret_name(server);
        let session = match self.secrets.load(&name) {
            Some(session) => session,
            None => self.login(server).await?,
        };
        let broken = |error: tungstenite::Error| LinkError::Broken(error.to_string());
        // `http` devient `ws` et `https` devient `wss`.
        let mut request = format!("ws{}{SOCKET_PATH}", server.trim_start_matches("http")).into_client_request().map_err(broken)?;
        let header = format!("Bearer {session}").parse().map_err(|_| LinkError::Broken("session illisible".to_owned()))?;
        request.headers_mut().insert(AUTHORIZATION, header);
        let connected = timeout(CONNECT_TIMEOUT, tokio_tungstenite::connect_async(request)).await;
        let (mut socket, _) = match connected {
            Ok(Ok(connected)) => connected,
            Ok(Err(tungstenite::Error::Http(response))) if response.status().as_u16() == 401 => {
                // Session expirée ou compte supprimé ailleurs : la prochaine tentative en ouvre une neuve.
                self.secrets.forget(&name);
                return Err(LinkError::Broken("session expirée".to_owned()));
            }
            Ok(Err(error)) => return Err(broken(error)),
            Err(_) => return Err(LinkError::Broken("délai dépassé".to_owned())),
        };

        let mut commands = self.commands.lock().await;
        // Ce qui restait d'une connexion précédente n'a plus de sens.
        while commands.try_recv().is_ok() {}
        let mut clock = Clock::default();
        let mut ping = interval(PING_EVERY);
        let mut first_pings = interval(FIRST_PING_GAP);
        let mut pings = 0;
        let mut heard = Instant::now();
        loop {
            let message = tokio::select! {
                frame = socket.next() => {
                    let Some(frame) = frame else { return Ok(()) };
                    heard = Instant::now();
                    if let Frame::Text(text) = frame.map_err(broken)? {
                        self.receive(&name, &text, &mut clock)?;
                    }
                    continue;
                }
                command = commands.recv() => match command {
                    Some(command) => command,
                    None => return Ok(()),
                },
                _ = first_pings.tick(), if pings < FIRST_PINGS => {
                    pings += 1;
                    ClientMessage::Ping { at: now_ms() }
                }
                _ = ping.tick() => {
                    if heard.elapsed() > SILENCE {
                        return Err(LinkError::Broken("serveur muet".to_owned()));
                    }
                    ClientMessage::Ping { at: now_ms() }
                }
            };
            let text = serde_json::to_string(&message).map_err(|error| LinkError::Broken(error.to_string()))?;
            socket.send(Frame::text(text)).await.map_err(broken)?;
        }
    }

    fn receive(&self, secret: &str, text: &str, clock: &mut Clock) -> Result<(), LinkError> {
        let message = match serde_json::from_str::<ServerMessage>(text) {
            Ok(message) => message,
            Err(error) => {
                tracing::warn!(%error, "message du serveur ignoré");
                return Ok(());
            }
        };
        match &message {
            ServerMessage::Pong { at, now } => {
                if let Some(offset) = clock.measure(*at, *now, now_ms()) {
                    self.tell(Input::Clock(offset));
                }
                return Ok(());
            }
            ServerMessage::Ready { .. } => self.set_status(Status::Online),
            ServerMessage::Deleted => {
                self.secrets.forget(secret);
                // Sans cela, le compte se recréerait tout seul juste après.
                if let Err(error) = self.settings.update(|values| values.friends_off = true) {
                    tracing::error!(%error, "réglages non enregistrés");
                }
            }
            ServerMessage::Error { code: ErrorCode::Unauthorized } => {
                self.secrets.forget(secret);
                return Err(LinkError::Broken("session expirée".to_owned()));
            }
            _ => {}
        }
        self.tell(Input::Social(Box::new(message)));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::Clock;

    #[test]
    fn l_horloge_retient_l_aller_retour_le_plus_court() {
        let mut clock = Clock::default();
        assert_eq!(clock.measure(1_000, 6_050, 1_100), Some(5_000));
        assert_eq!(clock.measure(2_000, 7_400, 2_500), None, "un aller-retour lent est moins sûr");
        assert_eq!(clock.measure(3_000, 8_015, 3_020), Some(5_005));
        assert_eq!(clock.measure(4_000, 9_000, 3_900), None, "l'horloge locale a reculé");
    }
}
