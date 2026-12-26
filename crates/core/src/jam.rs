//! Garde le lecteur local avec le jam. Chacun lit avec son propre compte
//! Spotify ; seuls le titre, la position et la pause sont partagés.
//!
//! Aucune entrée-sortie ici : [`Follower::step`] regarde où en est le lecteur et dit quoi lui ordonner.

use std::time::{Duration, Instant};

use unisson_protocol::JamPlayback;

use crate::player::Player;

pub const CHECK: Duration = Duration::from_millis(500);
/// En dessous, l'écart gêne moins que la coupure d'un saut.
const DRIFT: Duration = Duration::from_millis(600);
/// Après un ordre, le lecteur passe par des états transitoires qu'il ne faut pas interpréter.
const SETTLE: Duration = Duration::from_secs(2);
/// Une fois le lecteur là où on l'attendait, le reste vient de l'utilisateur.
const SETTLED: Duration = Duration::from_millis(400);
/// Un titre refusé (pays, retrait) n'est pas redemandé en boucle.
const RETRY: Duration = Duration::from_secs(15);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Order {
    Play { uri: String, position: Duration },
    Pause,
    Resume,
    Seek(Duration),
}

/// Ce que signifie une pause ou une reprise venue d'ailleurs que de l'application.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outside {
    Paused,
    Resumed,
}

#[derive(Debug, Default)]
pub struct Follower {
    settled_at: Option<Instant>,
    refused: Option<(String, Instant)>,
}

impl Follower {
    fn settling(&self, now: Instant) -> bool {
        self.settled_at.is_some_and(|at| now < at)
    }

    /// Un nouvel ordre du jam n'attend pas la stabilisation du précédent.
    pub fn interrupt(&mut self) {
        self.settled_at = None;
    }

    pub fn settle(&mut self, now: Instant) {
        self.settled_at = Some(now + SETTLE);
    }

    /// Le lecteur a rejoint le jam plus tôt que prévu : l'attente raccourcit.
    pub fn arrived(&mut self, playback: &JamPlayback, player: &Player, now: Instant) {
        if player.is_current(&playback.track.uri) && player.paused == playback.paused {
            self.settled_at = self.settled_at.map(|at| at.min(now + SETTLED));
        }
    }

    pub fn refuse(&mut self, uri: String, now: Instant) {
        self.refused = Some((uri, now + RETRY));
    }

    pub fn step(&mut self, playback: Option<&JamPlayback>, player: &Player, server_now: u64, now: Instant) -> Option<Order> {
        if self.settling(now) {
            return None;
        }
        let order = decide(playback, player, server_now, now)?;
        if let Order::Play { uri, .. } = &order
            && self.refused.as_ref().is_some_and(|(refused, until)| refused == uri && now < *until)
        {
            return None;
        }
        self.settle(now);
        Some(order)
    }

    /// Touches média ou casque : la pause du lecteur diffère de celle du jam sans qu'on l'ait demandé.
    pub fn outside_change(&self, playback: &JamPlayback, player: &Player, server_now: u64, now: Instant) -> Option<Outside> {
        if self.settling(now) || player.paused == playback.paused || !player.is_current(&playback.track.uri) {
            return None;
        }
        if !player.paused {
            return Some(Outside::Resumed);
        }
        // En fin de titre, le lecteur s'arrête de lui-même un peu avant que le serveur n'enchaîne.
        let left = playback.track.duration_ms - playback.position_at(server_now);
        (Duration::from_millis(left) > SETTLE).then_some(Outside::Paused)
    }
}

fn decide(playback: Option<&JamPlayback>, player: &Player, server_now: u64, now: Instant) -> Option<Order> {
    let Some(playback) = playback else {
        return (!player.paused).then_some(Order::Pause);
    };
    let expected = Duration::from_millis(playback.position_at(server_now));
    if !player.is_current(&playback.track.uri) {
        // Rien à charger pour un jam en pause : la reprise s'en chargera.
        return (!playback.paused).then(|| Order::Play { uri: playback.track.uri.clone(), position: expected });
    }
    if player.paused != playback.paused {
        return Some(if playback.paused { Order::Pause } else { Order::Resume });
    }
    (player.position_at(now).abs_diff(expected) > DRIFT).then_some(Order::Seek(expected))
}

#[cfg(test)]
mod tests {
    use unisson_protocol::Track as Shared;

    use super::*;
    use crate::state::from_shared;

    const URI: &str = "spotify:track:a";

    fn playback(paused: bool, position_ms: u64) -> JamPlayback {
        let track = Shared { uri: URI.into(), name: "A".into(), artists: String::new(), image: None, duration_ms: 100_000 };
        JamPlayback { track, position_ms, paused, at: 1_000 }
    }

    fn player(paused: bool, seconds: u64, now: Instant) -> Player {
        let track = from_shared(&playback(false, 0).track);
        Player {
            track: Some(track),
            paused,
            position: Duration::from_secs(seconds),
            at: now,
            duration: Duration::from_secs(100),
            ..Player::default()
        }
    }

    #[test]
    fn corrige_titre_pause_puis_position() {
        let now = Instant::now();
        let step = |playback: Option<&JamPlayback>, player: &Player| Follower::default().step(playback, player, 11_000, now);
        let jam = playback(false, 5_000);
        assert_eq!(step(Some(&jam), &Player::default()), Some(Order::Play { uri: URI.into(), position: Duration::from_secs(15) }));
        assert_eq!(step(Some(&jam), &player(true, 15, now)), Some(Order::Resume));
        assert_eq!(step(Some(&jam), &player(false, 40, now)), Some(Order::Seek(Duration::from_secs(15))));
        assert_eq!(step(Some(&jam), &player(false, 15, now)), None);
        assert_eq!(step(Some(&playback(true, 5_000)), &player(false, 5, now)), Some(Order::Pause));
        assert_eq!(step(Some(&playback(true, 5_000)), &Player::default()), None, "un jam en pause ne lance rien");
        assert_eq!(step(None, &player(false, 5, now)), Some(Order::Pause));
    }

    #[test]
    fn laisse_le_lecteur_se_stabiliser_et_n_insiste_pas() {
        let now = Instant::now();
        let mut follower = Follower::default();
        let jam = playback(false, 0);
        assert!(follower.step(Some(&jam), &Player::default(), 1_000, now).is_some());
        assert_eq!(follower.step(Some(&jam), &Player::default(), 1_000, now), None);
        follower.interrupt();
        assert!(follower.step(Some(&jam), &Player::default(), 1_000, now).is_some());
        follower.refuse(URI.into(), now);
        assert_eq!(follower.step(Some(&jam), &Player::default(), 1_000, now + SETTLE), None);
        assert!(follower.step(Some(&jam), &Player::default(), 1_000, now + RETRY).is_some());
    }

    #[test]
    fn une_touche_media_compte_mais_pas_la_fin_du_titre() {
        let now = Instant::now();
        let mut follower = Follower::default();
        let jam = playback(false, 0);
        let outside = |follower: &Follower, server_now| follower.outside_change(&jam, &player(true, 5, now), server_now, now);
        assert_eq!(outside(&follower, 6_000), Some(Outside::Paused));
        assert_eq!(outside(&follower, 100_500), None);
        follower.settle(now);
        assert_eq!(outside(&follower, 6_000), None, "écho de notre propre ordre");
        follower.arrived(&jam, &player(false, 5, now), now - SETTLED);
        assert_eq!(outside(&follower, 6_000), Some(Outside::Paused), "le lecteur avait déjà obéi");
    }
}
