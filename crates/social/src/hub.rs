//! Relie les connexions ouvertes, la base et les jams.
//!
//! Tout l'état vit derrière un seul verrou, tenu le temps d'un message : pas
//! d'ordre de verrouillage à respecter, et chaque changement est vu en entier
//! ou pas du tout. SQLite répond bien en dessous de la milliseconde à cette échelle.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use tokio::sync::mpsc;
use unisson_protocol::limits::{FRAME_BYTES, FRIENDS};
use unisson_protocol::{Activity, ClientMessage, ErrorCode, Friend, JamAction, JamPlayback, Profile, ServerMessage, Track};

use crate::clock::now_ms;
use crate::database::{self, Database, DatabaseError};
use crate::identity::Verified;
use crate::jam::{ConnectionId, Jam};
use crate::limiter::Limiter;
use crate::store::{Link, Store, User};
use crate::token;

/// Un client qui laisse s'accumuler plus que cela est déconnecté.
const OUTBOX: usize = 256;
/// L'application envoie un ping toutes les 15 s : au-delà, la connexion est morte.
const SILENCE_MS: u64 = 50_000;

pub type Outbox = mpsc::Receiver<Arc<str>>;

struct Connection {
    user: String,
    /// `None` : fermeture demandée, la tâche de la connexion va s'arrêter.
    outbox: Option<mpsc::Sender<Arc<str>>>,
    limiter: Limiter,
    heard_at: u64,
}

struct State<D> {
    store: Store<D>,
    connections: HashMap<ConnectionId, Connection>,
    next_connection: ConnectionId,
    jams: HashMap<String, Jam>,
}

pub struct Hub<D> {
    state: Mutex<State<D>>,
    jam_grace: Duration,
}

#[derive(Debug, thiserror::Error)]
enum Failure {
    #[error("{0:?}")]
    Refused(ErrorCode),
    #[error(transparent)]
    Database(#[from] DatabaseError),
}

impl From<ErrorCode> for Failure {
    fn from(code: ErrorCode) -> Self {
        Self::Refused(code)
    }
}

type Outcome<T = ()> = Result<T, Failure>;

impl<D: Database> Hub<D> {
    /// Reprend les jams en cours avant le dernier arrêt.
    pub fn new(store: Store<D>, jam_grace: Duration) -> database::Result<Self> {
        let now = now_ms();
        let jams = store.jams()?.into_iter().map(|(code, jam)| (code, jam.restored(now))).collect();
        let state = State { store, connections: HashMap::new(), next_connection: 1, jams };
        Ok(Self { state: Mutex::new(state), jam_grace })
    }

    fn state(&self) -> MutexGuard<'_, State<D>> {
        self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn sign_in(&self, verified: &Verified) -> database::Result<String> {
        self.state().store.sign_in(verified)
    }

    pub fn resume(&self, session: &str) -> database::Result<Option<String>> {
        self.state().store.resume(session)
    }

    pub fn connect(&self, user: String) -> database::Result<(ConnectionId, Outbox)> {
        let mut state = self.state();
        let (outbox, inbox) = mpsc::channel(OUTBOX);
        let now = now_ms();
        let id = state.next_connection;
        state.next_connection += 1;
        state.connections.insert(id, Connection { user: user.clone(), outbox: Some(outbox), limiter: Limiter::new(now), heard_at: now });
        for jam in state.jams.values_mut() {
            jam.reconnect(&user, id);
        }
        if let Err(error) = state.welcome(id, &user) {
            state.connections.remove(&id);
            return Err(error);
        }
        state.announce(&user)?;
        Ok((id, inbox))
    }

    pub fn disconnect(&self, id: ConnectionId) {
        let mut state = self.state();
        let Some(connection) = state.connections.remove(&id) else { return };
        let now = now_ms();
        for jam in state.jams.values_mut() {
            jam.disconnect(id, now);
        }
        if let Err(error) = state.went_away(&connection.user) {
            tracing::error!(%error, "départ mal enregistré");
        }
    }

    /// Ferme toutes les connexions : leur boîte d'envoi disparaît, la tâche s'arrête.
    pub fn disconnect_all(&self) {
        self.state().connections.clear();
    }

    /// Traite un message reçu tel quel d'une application.
    pub fn receive(&self, id: ConnectionId, text: &str) {
        let mut state = self.state();
        let Some(connection) = state.connections.get_mut(&id) else { return };
        let now = now_ms();
        connection.heard_at = now;
        let user = connection.user.clone();
        let outcome = if !connection.limiter.allow(now) {
            Err(ErrorCode::TooFast.into())
        } else {
            match serde_json::from_str::<ClientMessage>(text) {
                Ok(message) if text.len() <= FRAME_BYTES && message.is_valid() => state.dispatch(id, &user, message),
                _ => Err(ErrorCode::Invalid.into()),
            }
        };
        let code = match outcome {
            Ok(()) => return,
            Err(Failure::Refused(code)) => code,
            Err(Failure::Database(error)) => {
                tracing::error!(%error, "requête en échec");
                ErrorCode::Internal
            }
        };
        state.send(id, &ServerMessage::Error { code });
    }

    /// Vrai tant qu'un jam a besoin d'être suivi de près.
    pub fn has_jams(&self) -> bool {
        !self.state().jams.is_empty()
    }

    pub fn has_connections(&self) -> bool {
        !self.state().connections.is_empty()
    }

    /// Enchaîne les titres finis, retire les membres partis pour de bon et ferme les connexions mortes.
    pub fn tick(&self) {
        let mut state = self.state();
        let now = now_ms();
        for connection in state.connections.values_mut() {
            if now.saturating_sub(connection.heard_at) > SILENCE_MS {
                connection.outbox = None;
            }
        }
        let mut changed = Vec::new();
        let mut gone = Vec::new();
        for (code, jam) in &mut state.jams {
            if jam.tick(now) {
                changed.push(code.clone());
            }
            gone.extend(jam.expired(self.jam_grace, now).into_iter().map(|user| (code.clone(), user)));
        }
        for code in changed {
            state.broadcast_jam(&code);
        }
        for (code, user) in gone {
            state.quit(&code, &user);
        }
    }
}

impl<D: Database> State<D> {
    fn send(&mut self, id: ConnectionId, message: &ServerMessage) {
        match serde_json::to_string(message) {
            Ok(text) => self.send_text(id, text.into()),
            Err(error) => tracing::error!(%error, "message non sérialisable"),
        }
    }

    fn send_text(&mut self, id: ConnectionId, text: Arc<str>) {
        let Some(connection) = self.connections.get_mut(&id) else { return };
        // Boîte pleine : le client ne lit plus. La fermer le fera se reconnecter avec un état frais.
        if connection.outbox.as_ref().is_some_and(|outbox| outbox.try_send(text).is_err()) {
            connection.outbox = None;
        }
    }

    fn connections_of(&self, user: &str) -> Vec<ConnectionId> {
        self.connections.iter().filter(|(_, connection)| connection.user == user).map(|(id, _)| *id).collect()
    }

    fn is_online(&self, user: &str) -> bool {
        self.connections.values().any(|connection| connection.user == user)
    }

    fn send_user(&mut self, user: &str, message: &ServerMessage) {
        for id in self.connections_of(user) {
            self.send(id, message);
        }
    }

    fn user(&self, id: &str) -> Outcome<User> {
        Ok(self.store.user(id)?.ok_or(ErrorCode::Unauthorized)?)
    }

    fn as_friend(&self, user: User) -> Friend {
        let online = self.is_online(&user.profile.id);
        let in_jam = self.jam_of(&user.profile.id).is_some();
        let activity = user.activity.filter(|_| user.sharing).map(|activity| Activity { playing: activity.playing && online, ..activity });
        Friend { online, in_jam, activity, profile: user.profile }
    }

    fn jam_of(&self, user: &str) -> Option<&Jam> {
        self.jams.values().find(|jam| jam.has(user))
    }

    fn jam_code_of(&self, user: &str) -> Option<String> {
        self.jams.iter().find(|(_, jam)| jam.has(user)).map(|(code, _)| code.clone())
    }

    fn welcome(&mut self, id: ConnectionId, user: &str) -> database::Result<()> {
        let Some(me) = self.store.user(user)? else { return Err(DatabaseError("compte introuvable".to_owned())) };
        let relations = self.store.relations(user)?;
        let jam = self.jam_of(user).filter(|jam| jam.connection_of(user) == Some(id)).map(Jam::state);
        let ready = ServerMessage::Ready {
            me: me.profile,
            friend_code: me.friend_code,
            sharing: me.sharing,
            friends: relations.friends.into_iter().map(|friend| self.as_friend(friend)).collect(),
            incoming: relations.incoming,
            outgoing: relations.outgoing,
            conversations: self.store.conversations(user)?,
            jam,
            now: now_ms(),
        };
        self.send(id, &ready);
        Ok(())
    }

    /// Prévient les amis connectés que la présence ou l'écoute a changé.
    fn announce(&mut self, user: &str) -> database::Result<()> {
        let Some(row) = self.store.user(user)? else { return Ok(()) };
        let update = ServerMessage::FriendUpdate { friend: self.as_friend(row) };
        for friend in self.store.friend_ids(user)? {
            self.send_user(&friend, &update);
        }
        Ok(())
    }

    fn went_away(&mut self, user: &str) -> database::Result<()> {
        if self.is_online(user) {
            return Ok(());
        }
        if let Some(activity) = self.store.user(user)?.and_then(|row| row.activity).filter(|activity| activity.playing) {
            self.store.set_activity(user, &Activity { playing: false, at: now_ms(), ..activity })?;
        }
        self.announce(user)
    }

    fn send_relations(&mut self, user: &str) -> database::Result<()> {
        if !self.is_online(user) {
            return Ok(());
        }
        let relations = self.store.relations(user)?;
        let message = ServerMessage::Friends {
            friends: relations.friends.into_iter().map(|friend| self.as_friend(friend)).collect(),
            incoming: relations.incoming,
            outgoing: relations.outgoing,
        };
        self.send_user(user, &message);
        Ok(())
    }

    fn send_settings(&mut self, user: &str) -> Outcome {
        let row = self.user(user)?;
        self.send_user(user, &ServerMessage::Settings { friend_code: row.friend_code, sharing: row.sharing });
        Ok(())
    }

    fn require_friend(&self, user: &str, other: &str) -> Outcome {
        match self.store.link(user, other)? {
            Link::Friends => Ok(()),
            _ => Err(ErrorCode::NotFriends.into()),
        }
    }

    fn dispatch(&mut self, id: ConnectionId, user: &str, message: ClientMessage) -> Outcome {
        match message {
            ClientMessage::Ping { at } => self.send(id, &ServerMessage::Pong { at, now: now_ms() }),
            ClientMessage::SetActivity { track, playing } => self.set_activity(user, track, playing)?,
            ClientMessage::SetSharing { enabled } => {
                self.store.set_sharing(user, enabled)?;
                self.send_settings(user)?;
                self.announce(user)?;
            }
            ClientMessage::RenewFriendCode => {
                self.store.renew_code(user)?;
                self.send_settings(user)?;
            }
            ClientMessage::AddFriend { code } => self.add_friend(user, &code)?,
            ClientMessage::AcceptFriend { user: other } => {
                if !self.store.accept_friend(user, &other)? {
                    return Err(ErrorCode::NotFriends.into());
                }
                self.send_relations(user)?;
                self.send_relations(&other)?;
            }
            ClientMessage::RemoveFriend { user: other } => {
                if self.store.remove_friend(user, &other)? {
                    self.send_relations(user)?;
                    self.send_relations(&other)?;
                }
            }
            ClientMessage::SendMessage { to, body } => {
                self.require_friend(user, &to)?;
                let message = self.store.add_message(user, &to, body)?;
                let sent = ServerMessage::Message { message };
                self.send_user(user, &sent);
                self.send_user(&to, &sent);
            }
            ClientMessage::MarkRead { friend, up_to } => {
                self.require_friend(user, &friend)?;
                self.store.mark_read(user, &friend, up_to)?;
                self.send_user(user, &ServerMessage::Read { friend, up_to });
            }
            ClientMessage::History { friend, before } => {
                self.require_friend(user, &friend)?;
                let (messages, more) = self.store.history(user, &friend, before)?;
                self.send(id, &ServerMessage::History { friend, messages, more });
            }
            ClientMessage::CreateJam { track, position_ms, paused } => {
                let me = self.user(user)?.profile;
                self.quit_current(user);
                let playback =
                    track.map(|track| JamPlayback { position_ms: position_ms.min(track.duration_ms), track, paused, at: now_ms() });
                let code = self.free_code();
                self.jams.insert(code.clone(), Jam::new(code.clone(), me, id, playback));
                self.broadcast_jam(&code);
                self.announce(user)?;
            }
            ClientMessage::JoinJam { code } => self.join_jam(id, user, &code)?,
            ClientMessage::LeaveJam => {
                self.quit_current(user);
                self.send(id, &ServerMessage::Jam { jam: None });
            }
            ClientMessage::Jam { action } => self.act(user, action)?,
            ClientMessage::DeleteAccount => self.delete_account(user)?,
        }
        Ok(())
    }

    fn set_activity(&mut self, user: &str, track: Option<Track>, playing: bool) -> Outcome {
        let row = self.user(user)?;
        if !row.sharing {
            return Ok(());
        }
        // Lecteur vidé : la dernière écoute reste visible, à l'arrêt.
        let Some(track) = track.or_else(|| row.activity.as_ref().map(|activity| activity.track.clone())) else { return Ok(()) };
        if row.activity.is_some_and(|known| known.track == track && known.playing == playing) {
            return Ok(());
        }
        self.store.set_activity(user, &Activity { track, playing, at: now_ms() })?;
        self.announce(user)?;
        Ok(())
    }

    fn add_friend(&mut self, user: &str, code: &str) -> Outcome {
        let other = self.store.user_by_code(code)?.ok_or(ErrorCode::UnknownCode)?;
        if other == user {
            return Err(ErrorCode::OwnCode.into());
        }
        match self.store.link(user, &other)? {
            Link::Friends => return Err(ErrorCode::AlreadyFriends.into()),
            Link::Outgoing => {}
            // Chacun a saisi le code de l'autre : plus rien à confirmer.
            Link::Incoming => {
                self.store.accept_friend(user, &other)?;
            }
            Link::None => {
                if self.store.relation_count(user)? >= FRIENDS || self.store.relation_count(&other)? >= FRIENDS {
                    return Err(ErrorCode::TooManyFriends.into());
                }
                self.store.request_friend(user, &other)?;
            }
        }
        self.send_relations(user)?;
        self.send_relations(&other)?;
        Ok(())
    }

    fn free_code(&self) -> String {
        loop {
            let code = token::code();
            if !self.jams.contains_key(&code) {
                return code;
            }
        }
    }

    fn join_jam(&mut self, id: ConnectionId, user: &str, code: &str) -> Outcome {
        if !self.jams.contains_key(code) {
            return Err(ErrorCode::UnknownCode.into());
        }
        let me: Profile = self.user(user)?.profile;
        let previous = self.jam_code_of(user).filter(|current| current != code);
        let jam = self.jams.get_mut(code).ok_or(ErrorCode::UnknownCode)?;
        let replaced = jam.connection_of(user).filter(|connection| *connection != id);
        jam.join(me, id)?;
        // Quitté seulement une fois l'entrée acceptée : un refus ne fait pas perdre l'ancien jam.
        if let Some(previous) = previous {
            self.quit(&previous, user);
        }
        if let Some(replaced) = replaced {
            self.send(replaced, &ServerMessage::Jam { jam: None });
        }
        self.broadcast_jam(code);
        self.announce(user)?;
        Ok(())
    }

    fn act(&mut self, user: &str, action: JamAction) -> Outcome {
        let code = self.jam_code_of(user).ok_or(ErrorCode::NotInJam)?;
        let jam = self.jams.get_mut(&code).ok_or(ErrorCode::NotInJam)?;
        let kicked = match &action {
            JamAction::Kick { user } => Some((user.clone(), jam.connection_of(user))),
            _ => None,
        };
        jam.apply(user, action, now_ms())?;
        self.broadcast_jam(&code);
        if let Some((target, connection)) = kicked {
            if let Some(connection) = connection {
                self.send(connection, &ServerMessage::Jam { jam: None });
            }
            self.announce(&target)?;
        }
        Ok(())
    }

    fn broadcast_jam(&mut self, code: &str) {
        let Some(jam) = self.jams.get(code) else { return };
        // Sans cette copie, le jam continue ; il ne survivrait juste pas à un redémarrage.
        if let Err(error) = self.store.save_jam(code, jam) {
            tracing::error!(%error, "jam non enregistré");
        }
        let targets: Vec<_> = jam.connections().collect();
        let message = ServerMessage::Jam { jam: Some(jam.state()) };
        match serde_json::to_string(&message) {
            Ok(text) => {
                let text: Arc<str> = text.into();
                for id in targets {
                    self.send_text(id, Arc::clone(&text));
                }
            }
            Err(error) => tracing::error!(%error, "jam non sérialisable"),
        }
    }

    fn quit_current(&mut self, user: &str) {
        if let Some(code) = self.jam_code_of(user) {
            self.quit(&code, user);
        }
    }

    fn quit(&mut self, code: &str, user: &str) {
        let Some(jam) = self.jams.get_mut(code) else { return };
        jam.remove(user);
        if jam.is_empty() {
            self.jams.remove(code);
            if let Err(error) = self.store.forget_jam(code) {
                tracing::error!(%error, "jam non effacé");
            }
        } else {
            self.broadcast_jam(code);
        }
        if let Err(error) = self.announce(user) {
            tracing::error!(%error, "départ du jam non annoncé");
        }
    }

    fn delete_account(&mut self, user: &str) -> Outcome {
        self.quit_current(user);
        let relations = self.store.relations(user)?;
        self.store.delete_user(user)?;
        self.send_user(user, &ServerMessage::Deleted);
        self.connections.retain(|_, connection| connection.user != user);
        let others = relations.friends.into_iter().map(|friend| friend.profile).chain(relations.incoming).chain(relations.outgoing);
        for other in others {
            self.send_relations(&other.id)?;
        }
        Ok(())
    }
}
