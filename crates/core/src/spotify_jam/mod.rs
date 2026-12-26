//! Les vrais Jams de Spotify, ceux de son application.
//!
//! Spotify n'ouvre pas cette fonction aux autres applications : tout passe par ses adresses
//! internes, qui peuvent changer sans prévenir et dont l'usage peut coûter un compte. Rien ici
//! ne part donc sans l'accord explicite de l'utilisateur. Seule la participation passe par là :
//! le son reste celui du lecteur officiel.
//!
//! Les routes viennent de Starless (MIT, Bairon Villar) et de spotify-group-session.

mod door;
mod link;

use std::sync::Arc;
use std::time::Duration;

use librespot_core::SessionConfig;
use serde::Deserialize;
use tokio::sync::mpsc;
use tokio::time::{Instant, sleep_until};

use crate::conductor::Input;
use crate::local::JAM_LOGIN_PATH;
use crate::secrets::Secrets;
use crate::spotify::{Auth, Error, Result};
use crate::texts::Failure;
use door::Door;

/// Assez pour voir arriver quelqu'un, sans harceler Spotify.
const REFRESH: Duration = Duration::from_secs(12);
const SCOPES: &str = "streaming user-read-private user-read-playback-state user-modify-playback-state user-read-currently-playing";

/// Ce que l'interface montre des Jams de Spotify.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SpotifyJam {
    pub step: Step,
    /// Page de connexion en cours, à recopier si le navigateur ne s'ouvre pas.
    pub login_page: Option<String>,
    pub room: Option<Room>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Step {
    /// L'utilisateur n'a pas accepté cet accès.
    #[default]
    Off,
    LoggedOut,
    Busy,
    Ready,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub id: String,
    /// Lien à envoyer pour inviter quelqu'un.
    pub link: Option<String>,
    pub host: bool,
    pub members: Vec<Member>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    pub name: String,
    pub image: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// Reprend la connexion gardée, ou annonce qu'il en faut une.
    Open,
    Login,
    Create,
    /// Lien ou code d'invitation.
    Join(String),
    Leave,
    /// Accord retiré : la connexion est effacée.
    Forget,
}

/// Réponse de Spotify. Tout est facultatif sauf l'identifiant : ce format n'est garanti par personne.
#[derive(Debug, Deserialize)]
struct RawRoom {
    session_id: String,
    join_session_token: Option<String>,
    #[serde(default)]
    active: Option<bool>,
    #[serde(default)]
    is_session_owner: bool,
    #[serde(default)]
    session_members: Vec<RawMember>,
}

#[derive(Debug, Deserialize)]
struct RawMember {
    id: Option<String>,
    username: Option<String>,
    display_name: Option<String>,
    image_url: Option<String>,
}

impl RawRoom {
    fn room(self) -> Room {
        let members = self.session_members.into_iter().filter_map(|member| {
            let id = member.id.or_else(|| member.username.clone())?;
            let name = member.display_name.or(member.username).unwrap_or_else(|| "Quelqu'un".to_owned());
            Some(Member { id, name, image: member.image_url.filter(|url| url.starts_with("https://")) })
        });
        Room {
            members: members.collect(),
            link: self.join_session_token.as_deref().map(link::invitation),
            host: self.is_session_owner,
            id: self.session_id,
        }
    }
}

/// Connexion au nom de l'application de Spotify : ses adresses internes ne répondent à aucune autre.
pub fn auth(http: reqwest::Client, secrets: Arc<Secrets>, accounts: String, origin: &str) -> Auth {
    let client_id = SessionConfig::default().client_id;
    Auth::for_client(http, secrets, Some(client_id), SCOPES, accounts, format!("{origin}{JAM_LOGIN_PATH}"))
}

struct Jams {
    auth: Arc<Auth>,
    http: reqwest::Client,
    door: Door,
    inputs: mpsc::UnboundedSender<Input>,
    shown: SpotifyJam,
    next_refresh: Instant,
}

/// Lance la tâche des Jams. Elle n'appelle Spotify qu'après une première demande.
/// Chaque demande vient avec l'appareil du lecteur, s'il est prêt.
pub fn start(
    auth: Arc<Auth>,
    http: reqwest::Client,
    fake: Option<String>,
    inputs: mpsc::UnboundedSender<Input>,
) -> mpsc::UnboundedSender<(Ask, Option<String>)> {
    let (asks, inbox) = mpsc::unbounded_channel();
    let door = Door::new(Arc::clone(&auth), http.clone(), fake);
    let jams = Jams { auth, http, door, inputs, shown: SpotifyJam::default(), next_refresh: Instant::now() };
    tokio::spawn(jams.run(inbox));
    asks
}

impl Jams {
    async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<(Ask, Option<String>)>) {
        loop {
            let watching = self.shown.room.is_some();
            tokio::select! {
                ask = inbox.recv() => {
                    let Some((ask, device)) = ask else { return };
                    if let Err(error) = self.answer(ask, device.as_deref()).await {
                        self.failed(&error);
                    }
                }
                () = sleep_until(self.next_refresh), if watching => self.refresh().await,
            }
            self.next_refresh = Instant::now() + REFRESH;
        }
    }

    fn show(&mut self, step: Step, room: Option<Room>) {
        self.publish(SpotifyJam { step, login_page: None, room });
    }

    fn publish(&mut self, next: SpotifyJam) {
        if self.shown != next {
            self.shown = next.clone();
            // Le chef d'orchestre ne s'arrête qu'avec toute l'application.
            let _ = self.inputs.send(Input::SpotifyJam(next));
        }
    }

    fn notify(&self, text: impl Into<String>) {
        let _ = self.inputs.send(Input::Notice(text.into()));
    }

    fn failed(&mut self, error: &Error) {
        tracing::warn!(%error, "Jam de Spotify en échec");
        if matches!(error, Error::LoggedOut) {
            self.door.close();
            self.show(Step::LoggedOut, None);
            return self.notify("Reconnecte-toi à Spotify pour ses Jams.");
        }
        let room = self.shown.room.clone();
        self.show(Step::Ready, room);
        self.notify(match error {
            Error::NotFound => "Ce Jam n'existe plus, ou le lien est incomplet.".to_owned(),
            Error::Forbidden => "Spotify refuse l'accès à ce Jam.".to_owned(),
            Error::Unexpected(_) => "Spotify a refusé cette demande. Ses Jams ont peut-être changé.".to_owned(),
            other => Failure::from(other.clone()).to_string(),
        });
    }

    async fn answer(&mut self, ask: Ask, device: Option<&str>) -> Result<()> {
        match ask {
            Ask::Open => {
                if self.auth.logged_in() {
                    let room = self.shown.room.take();
                    self.show(Step::Ready, room);
                } else {
                    self.show(Step::LoggedOut, None);
                }
            }
            Ask::Login => {
                let page = self.auth.begin()?;
                self.publish(SpotifyJam { step: Step::LoggedOut, login_page: Some(page.into()), room: None });
            }
            Ask::Create => {
                self.show(Step::Busy, None);
                let room: RawRoom = self.door.get(&with_device("/social-connect/v2/sessions/current_or_new?activate=true", device)).await?;
                self.show(Step::Ready, Some(room.room()));
            }
            Ask::Join(text) => {
                self.show(Step::Busy, None);
                let token = link::token(&self.http, &text).await?.ok_or(Error::NotFound)?;
                let path = format!("/social-connect/v2/sessions/join/{token}?join_type=deeplinking&playback_control=listen_and_control");
                let room: RawRoom = self.door.post(&with_device(&path, device)).await?;
                self.show(Step::Ready, Some(room.room()));
            }
            Ask::Leave => {
                if let Some(room) = self.shown.room.clone() {
                    self.show(Step::Busy, Some(room.clone()));
                    match self.door.send(&with_device(&format!("/social-connect/v2/sessions/{}/leave", room.id), device)).await {
                        // Déjà terminé par son hôte : le résultat voulu est là.
                        Ok(()) | Err(Error::NotFound) => self.show(Step::Ready, None),
                        Err(error) => return Err(error),
                    }
                }
            }
            Ask::Forget => {
                if let Some(room) = self.shown.room.take() {
                    // Au mieux : l'accord est retiré quoi que réponde Spotify.
                    let _ = self.door.send(&format!("/social-connect/v2/sessions/{}/leave", room.id)).await;
                }
                self.door.close();
                self.auth.logout().await;
                self.show(Step::Off, None);
            }
        }
        Ok(())
    }

    /// Relit le Jam sans jamais en ouvrir un.
    async fn refresh(&mut self) {
        let Some(room) = self.shown.room.clone() else { return };
        match self.door.get::<RawRoom>("/social-connect/v2/sessions/current_or_new?activate=false").await {
            Ok(fresh) if fresh.session_id == room.id && fresh.active != Some(false) => self.show(Step::Ready, Some(fresh.room())),
            Ok(_) | Err(Error::NotFound) => {
                self.show(Step::Ready, None);
                self.notify("Le Jam est terminé.");
            }
            Err(Error::LoggedOut) => self.failed(&Error::LoggedOut),
            // Une coupure passagère ne fait pas quitter le Jam.
            Err(error) => tracing::debug!(%error, "Jam de Spotify non relu"),
        }
    }
}

fn with_device(path: &str, device: Option<&str>) -> String {
    let Some(device) = device else { return path.to_owned() };
    let separator = if path.contains('?') { '&' } else { '?' };
    format!("{path}{separator}local_device_id={device}")
}
