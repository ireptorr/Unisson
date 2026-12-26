//! Règles d'un jam. Le serveur tient l'horloge et la file : le jam continue
//! même si l'hôte se déconnecte, et tout le monde reçoit le même état.

use std::collections::{HashSet, VecDeque};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use unisson_protocol::limits::{JAM_MEMBERS, JAM_QUEUE};
use unisson_protocol::{ErrorCode, JamAction, JamPlayback, JamState, Profile, QueueEntry, Track};

pub type ConnectionId = u64;

#[derive(Serialize, Deserialize)]
struct Member {
    profile: Profile,
    /// La connexion qui joue le jam ; `None` pendant une coupure.
    #[serde(skip)]
    connection: Option<ConnectionId>,
    #[serde(skip)]
    lost_at: Option<u64>,
}

#[derive(Serialize, Deserialize)]
pub struct Jam {
    code: String,
    host: String,
    guests_control: bool,
    members: Vec<Member>,
    banned: HashSet<String>,
    playback: Option<JamPlayback>,
    queue: VecDeque<QueueEntry>,
    next_entry: u64,
}

impl Jam {
    pub fn new(code: String, host: Profile, connection: ConnectionId, playback: Option<JamPlayback>) -> Self {
        Self {
            code,
            host: host.id.clone(),
            guests_control: false,
            members: vec![Member { profile: host, connection: Some(connection), lost_at: None }],
            banned: HashSet::new(),
            playback,
            queue: VecDeque::new(),
            next_entry: 1,
        }
    }

    /// Après un redémarrage du serveur, chacun a le même délai qu'après une coupure pour revenir.
    pub fn restored(mut self, now: u64) -> Self {
        for member in &mut self.members {
            member.lost_at = Some(now);
        }
        self
    }

    pub fn state(&self) -> JamState {
        JamState {
            code: self.code.clone(),
            host: self.host.clone(),
            guests_control: self.guests_control,
            members: self.members.iter().map(|member| member.profile.clone()).collect(),
            playback: self.playback.clone(),
            queue: self.queue.iter().cloned().collect(),
        }
    }

    pub fn connections(&self) -> impl Iterator<Item = ConnectionId> {
        self.members.iter().filter_map(|member| member.connection)
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn has(&self, user: &str) -> bool {
        self.members.iter().any(|member| member.profile.id == user)
    }

    fn member(&mut self, user: &str) -> Option<&mut Member> {
        self.members.iter_mut().find(|member| member.profile.id == user)
    }

    pub fn connection_of(&self, user: &str) -> Option<ConnectionId> {
        self.members.iter().find(|member| member.profile.id == user)?.connection
    }

    pub fn join(&mut self, profile: Profile, connection: ConnectionId) -> Result<(), ErrorCode> {
        if self.banned.contains(&profile.id) {
            return Err(ErrorCode::UnknownCode);
        }
        if let Some(member) = self.member(&profile.id) {
            member.connection = Some(connection);
            member.lost_at = None;
            return Ok(());
        }
        if self.members.len() >= JAM_MEMBERS {
            return Err(ErrorCode::JamFull);
        }
        self.members.push(Member { profile, connection: Some(connection), lost_at: None });
        Ok(())
    }

    /// Le plus ancien membre devient l'hôte quand celui-ci s'en va.
    pub fn remove(&mut self, user: &str) {
        self.members.retain(|member| member.profile.id != user);
        if self.host == user
            && let Some(next) = self.members.iter().find(|member| member.connection.is_some()).or(self.members.first())
        {
            self.host = next.profile.id.clone();
        }
    }

    /// Reprend sa place après une coupure, sauf si un autre appareil l'occupe.
    pub fn reconnect(&mut self, user: &str, connection: ConnectionId) -> bool {
        match self.member(user) {
            Some(member) if member.connection.is_none() => {
                member.connection = Some(connection);
                member.lost_at = None;
                true
            }
            _ => false,
        }
    }

    pub fn disconnect(&mut self, connection: ConnectionId, now: u64) {
        for member in &mut self.members {
            if member.connection == Some(connection) {
                member.connection = None;
                member.lost_at = Some(now);
            }
        }
    }

    pub fn expired(&self, grace: Duration, now: u64) -> Vec<String> {
        self.members
            .iter()
            .filter(|member| member.lost_at.is_some_and(|lost| u128::from(now.saturating_sub(lost)) >= grace.as_millis()))
            .map(|member| member.profile.id.clone())
            .collect()
    }

    pub fn apply(&mut self, user: &str, action: JamAction, now: u64) -> Result<(), ErrorCode> {
        let is_host = self.host == user;
        let may_control = is_host || self.guests_control;
        let require = |allowed: bool| if allowed { Ok(()) } else { Err(ErrorCode::HostOnly) };
        match action {
            JamAction::Play { track } => {
                require(may_control)?;
                self.start(track, now);
            }
            JamAction::Pause => {
                require(may_control)?;
                self.move_to(now, None, true);
            }
            JamAction::Resume => {
                require(may_control)?;
                if self.playback.is_none() {
                    self.advance(now);
                }
                self.move_to(now, None, false);
            }
            JamAction::Seek { position_ms } => {
                require(may_control)?;
                let paused = self.playback.as_ref().is_some_and(|playback| playback.paused);
                self.move_to(now, Some(position_ms), paused);
            }
            JamAction::Next => {
                require(may_control)?;
                self.advance(now);
            }
            JamAction::Enqueue { track } => {
                if self.queue.len() >= JAM_QUEUE {
                    return Err(ErrorCode::QueueFull);
                }
                if self.playback.is_none() {
                    self.start(track, now);
                } else {
                    self.queue.push_back(QueueEntry { id: self.next_entry, track, added_by: user.to_owned() });
                    self.next_entry += 1;
                }
            }
            JamAction::Dequeue { entry } => {
                // Chacun retire ses propres titres, même sans avoir la main.
                let own = self.queue.iter().any(|queued| queued.id == entry && queued.added_by == user);
                require(may_control || own)?;
                self.queue.retain(|queued| queued.id != entry);
            }
            JamAction::GuestsControl { enabled } => {
                require(is_host)?;
                self.guests_control = enabled;
            }
            JamAction::Kick { user: target } => {
                require(is_host && target != user)?;
                self.remove(&target);
                self.banned.insert(target);
            }
        }
        Ok(())
    }

    fn start(&mut self, track: Track, now: u64) {
        self.playback = Some(JamPlayback { track, position_ms: 0, paused: false, at: now });
    }

    fn move_to(&mut self, now: u64, position: Option<u64>, paused: bool) {
        if let Some(playback) = &mut self.playback {
            playback.position_ms = position.unwrap_or_else(|| playback.position_at(now)).min(playback.track.duration_ms);
            playback.paused = paused;
            playback.at = now;
        }
    }

    /// Passe au titre suivant de la file, ou s'arrête quand elle est vide.
    fn advance(&mut self, now: u64) {
        self.playback = None;
        if let Some(next) = self.queue.pop_front() {
            self.start(next.track, now);
        }
    }

    /// Vrai si le titre était fini et que l'état a changé.
    pub fn tick(&mut self, now: u64) -> bool {
        let over = self.playback.as_ref().is_some_and(|playback| playback.is_over(now));
        if over {
            self.advance(now);
        }
        over
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile(id: &str) -> Profile {
        Profile { id: id.into(), name: id.into(), image: None }
    }

    fn track(name: &str) -> Track {
        Track { uri: format!("spotify:track:{name}"), name: name.into(), artists: String::new(), image: None, duration_ms: 10_000 }
    }

    fn jam() -> Jam {
        let mut jam = Jam::new("CODE".into(), profile("lea"), 1, None);
        jam.join(profile("tom"), 2).unwrap();
        jam
    }

    fn playing(jam: &Jam) -> Option<String> {
        jam.state().playback.map(|playback| playback.track.name)
    }

    #[test]
    fn la_file_s_enchaine_toute_seule() {
        let mut jam = jam();
        for name in ["a", "b"] {
            jam.apply("tom", JamAction::Enqueue { track: track(name) }, 0).unwrap();
        }
        assert_eq!(playing(&jam).as_deref(), Some("a"), "le premier titre ajouté démarre");
        assert!(!jam.tick(9_999));
        assert!(jam.tick(10_000));
        assert_eq!(playing(&jam).as_deref(), Some("b"));
        assert!(jam.tick(20_000));
        assert_eq!(playing(&jam), None);
    }

    #[test]
    fn les_invites_ne_controlent_que_si_l_hote_le_permet() {
        let mut jam = jam();
        jam.apply("lea", JamAction::Play { track: track("a") }, 0).unwrap();
        assert_eq!(jam.apply("tom", JamAction::Pause, 1_000), Err(ErrorCode::HostOnly));
        assert_eq!(jam.apply("tom", JamAction::GuestsControl { enabled: true }, 0), Err(ErrorCode::HostOnly));
        jam.apply("lea", JamAction::GuestsControl { enabled: true }, 0).unwrap();
        jam.apply("tom", JamAction::Pause, 1_000).unwrap();
        jam.apply("tom", JamAction::Resume, 5_000).unwrap();
        assert_eq!(jam.state().playback.unwrap().position_at(6_000), 2_000);
    }

    #[test]
    fn chacun_retire_ses_propres_titres() {
        let mut jam = jam();
        jam.apply("lea", JamAction::Play { track: track("a") }, 0).unwrap();
        jam.apply("lea", JamAction::Enqueue { track: track("b") }, 0).unwrap();
        jam.apply("tom", JamAction::Enqueue { track: track("c") }, 0).unwrap();
        let ids: Vec<u64> = jam.state().queue.iter().map(|entry| entry.id).collect();
        assert_eq!(jam.apply("tom", JamAction::Dequeue { entry: ids[0] }, 0), Err(ErrorCode::HostOnly));
        jam.apply("tom", JamAction::Dequeue { entry: ids[1] }, 0).unwrap();
        assert_eq!(jam.state().queue.len(), 1);
    }

    #[test]
    fn l_hote_passe_la_main_en_partant() {
        let mut jam = jam();
        jam.remove("lea");
        assert_eq!(jam.state().host, "tom");
        jam.remove("tom");
        assert!(jam.is_empty());
    }

    #[test]
    fn un_exclu_ne_revient_pas() {
        let mut jam = jam();
        assert!(jam.apply("lea", JamAction::Kick { user: "lea".into() }, 0).is_err());
        jam.apply("lea", JamAction::Kick { user: "tom".into() }, 0).unwrap();
        assert_eq!(jam.join(profile("tom"), 3), Err(ErrorCode::UnknownCode));
    }

    #[test]
    fn une_coupure_garde_la_place() {
        let mut jam = jam();
        jam.disconnect(2, 1_000);
        assert!(jam.has("tom") && jam.expired(Duration::from_secs(60), 60_999).is_empty());
        assert_eq!(jam.expired(Duration::from_secs(60), 61_000), ["tom"]);
        assert!(jam.reconnect("tom", 9));
        assert!(!jam.reconnect("tom", 10), "un second appareil ne vole pas la place");
        assert!(jam.expired(Duration::ZERO, 90_000).is_empty());
    }

    #[test]
    fn un_jam_survit_a_un_redemarrage() {
        let mut jam = jam();
        jam.apply("lea", JamAction::Play { track: track("a") }, 0).unwrap();
        jam.apply("tom", JamAction::Enqueue { track: track("b") }, 0).unwrap();
        let saved = serde_json::to_string(&jam).unwrap();
        let mut back = serde_json::from_str::<Jam>(&saved).unwrap().restored(5_000);
        assert_eq!(back.state(), jam.state());
        assert!(back.reconnect("lea", 1));
        assert_eq!(back.expired(Duration::from_secs(1), 6_000), ["tom"]);
    }
}
