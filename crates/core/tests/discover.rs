//! La file, la lecture automatique, les radios et les suggestions, contre le faux Spotify.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use testkit::{Person, World, uri};
use unisson_core::model::Track;
use unisson_core::{Command, Preferences, Quality, RadioSeed, Remote, Sound, SpotifyJamAsk as Ask, SpotifyJamStep as Step};

#[track_caller]
fn ready<T>(remote: &Remote<T>) -> Arc<T> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(result) = remote.get() {
            return result.unwrap_or_else(|failure| panic!("{failure}"));
        }
        assert!(Instant::now() < end, "réponse jamais arrivée");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn liked(person: &Person) -> Arc<[Track]> {
    ready(&person.core.fetch(|api| async move { api.liked(0).await })).items.clone().into()
}

fn planned(person: &Person) -> Vec<String> {
    person.core.state().plan.iter().map(|item| item.track.uri.clone()).collect()
}

fn hears(person: &Person, number: usize) {
    person.hears(&format!("titre {number}"), |playing, _, paused| playing == uri(number) && !paused);
}

#[test]
fn la_file_se_range_et_la_musique_ne_s_arrete_pas() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);

    lea.core.send(Command::Play { tracks: tracks[..3].into(), start: 0, context: None });
    hears(&lea, 0);
    lea.core.send(Command::Enqueue(tracks[5].clone()));
    lea.core.send(Command::Enqueue(tracks[6].clone()));
    lea.core.send(Command::PlayNext(tracks[7..9].into()));
    lea.wait("file", |state| state.plan.len() == 4);
    assert_eq!(planned(&lea), [7, 8, 5, 6].map(uri));
    let id = |index: usize| lea.core.state().plan[index].id;
    lea.core.send(Command::MoveInQueue { id: id(3), before: Some(id(0)) });
    lea.core.send(Command::Unqueue(id(1)));
    lea.wait("rangée", |state| state.plan.len() == 3 && state.plan[0].track.uri == uri(6));
    assert!(!world.spotify.calls().iter().any(|call| call.ends_with("me/player/queue")), "rien n'est confié à Spotify avant l'heure");

    // Le suivant est celui de la file, puis on saute à son dernier titre.
    lea.core.send(Command::Next);
    hears(&lea, 6);
    lea.wait("sorti de la file", |state| state.plan.len() == 2);
    lea.core.send(Command::JumpTo(id(1)));
    hears(&lea, 5);
    lea.wait("file vide", |state| state.plan.is_empty());

    // Près de la fin du dernier titre de la liste, une suite se prépare toute seule.
    lea.core.send(Command::Play { tracks: tracks[2..3].into(), start: 0, context: None });
    hears(&lea, 2);
    lea.wait("dernier titre", |state| state.player.is_current(&uri(2)));
    lea.core.send(Command::Seek(Duration::from_millis(tracks[2].duration_ms - 15_000)));
    let state = lea.wait("suite automatique", |state| !state.plan.is_empty());
    assert!(state.plan.iter().all(|item| item.auto));
    let next = state.plan[0].track.uri.clone();
    lea.core.send(Command::Next);
    lea.hears("la suite", |playing, _, _| playing == next);

    lea.core.send(Command::Prefer(Preferences { autoplay: false, ..Preferences::default() }));
    lea.core.send(Command::Play { tracks: tracks[4..5].into(), start: 0, context: None });
    hears(&lea, 4);
    // Un titre court peut déjà avoir confié le suivant à Spotify, qui le garde.
    lea.wait("sans suite", |state| state.player.is_current(&uri(4)) && state.plan.iter().all(|item| item.sent));
}

#[test]
fn les_reglages_du_son_arrivent_au_lecteur() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tuned = |what: &str, ready: &dyn Fn(&serde_json::Value) -> bool| lea.wait(what, |_| ready(&lea.player.tuning()));
    tuned("réglages d'origine", &|sound| sound["crossfade"] == 0 && sound["bands"].is_null() && sound["level"].is_null());

    let gains = [6.0, 0.0, -3.0, 0.0, 0.0, 12.0];
    let sound = Sound { quality: Quality::VeryHigh, crossfade: 6, equalizer: true, gains, normalize: true, mono: true, ..Sound::default() };
    lea.core.send(Command::Prefer(Preferences { sound, ..Preferences::default() }));
    tuned("réglages choisis", &|sound| {
        sound["quality"] == 256_000
            && sound["crossfade"] == 6
            && sound["bands"][5] == 12.0
            && sound["level"] == -14.0
            && sound["mono"] == true
    });

    // S'il ne peut pas se brancher, le lecteur repart sans lui et reprend le titre où il en était.
    let tracks = liked(&lea);
    lea.core.send(Command::Play { tracks: tracks.clone(), start: 1, context: None });
    hears(&lea, 1);
    lea.wait("en lecture", |state| state.player.is_current(&uri(1)) && !state.player.paused);
    lea.player.sound_failure();
    lea.wait("échec dit", |state| state.player.sound_failed);
    tuned("sans traitement", &|sound| sound["quality"] == 256_000 && sound["crossfade"] == 0 && sound["bands"].is_null());
    lea.wait("lecteur reparti", |state| state.player.status == unisson_core::PlayerStatus::Ready);
    hears(&lea, 1);
}

#[test]
fn reprend_ou_la_musique_s_etait_arretee() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    lea.core.send(Command::Play { tracks: tracks.clone(), start: 1, context: None });
    hears(&lea, 1);
    lea.wait("en lecture", |state| state.player.is_current(&uri(1)));
    // Un titre très court est tenu pour écouté à sa moitié.
    std::thread::sleep(Duration::from_millis(2300));
    lea.core.send(Command::Toggle);
    lea.wait("en pause", |state| state.player.paused);
    drop(lea);

    let lea = world.stranger("lea");
    let state = lea.wait("titre retrouvé", |state| state.player.track.is_some());
    assert!(state.player.is_current(&uri(1)) && state.player.paused && state.player.position > Duration::from_secs(2));
    let listens = lea.core.listens();
    assert_eq!(listens.iter().map(|listen| listen.uri.clone()).collect::<Vec<_>>(), [uri(1)]);
    lea.wait("lecteur prêt", |state| state.player.status == unisson_core::PlayerStatus::Ready);
    lea.core.send(Command::Toggle);
    lea.hears("la reprise", |playing, position, paused| playing == uri(1) && position > Duration::from_secs(2) && !paused);
    lea.core.send(Command::ForgetListens);
    lea.wait("écoutes effacées", |_| lea.core.listens().is_empty());
}

#[test]
fn decouvre_avec_ou_sans_la_connexion_des_jams() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    let artist = tracks[0].artists[0].clone();
    let id = artist.id.clone().unwrap();

    // Sans elle : les bases ouvertes, et la recherche officielle.
    assert!(ready(&lea.core.discover(|discover| async move { discover.home().await })).is_empty());
    let more = {
        let id = id.clone();
        ready(&lea.core.discover(|discover| async move { discover.artist(&id).await }))
    };
    assert_eq!((more.source, more.related.len(), more.listeners), ("Wikipédia", 6, None));
    let trends = ready(&lea.core.discover(|discover| async move { discover.trends().await }));
    assert_eq!((trends.len(), trends[1].name.as_str()), (12, "Le quai"));
    let track = tracks[0].clone();
    let credits = ready(&lea.core.discover(|discover| async move { discover.credits(&track).await }));
    assert_eq!((credits.len(), credits[0].people[0].name.as_str()), (1, "Paul Aubry"));
    let seed = RadioSeed { uri: tracks[0].uri.clone(), name: "Nuit blanche".into(), artist: Some(artist), first: Some(tracks[0].clone()) };
    lea.core.send(Command::Radio(seed.clone()));
    hears(&lea, 0);
    lea.wait("nom de la radio", |state| state.station.as_deref() == Some("Nuit blanche"));

    // Avec elle : les pages de Spotify.
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.wait("connexion à faire", |state| state.spotify_jam.step == Step::LoggedOut);
    lea.core.send(Command::SpotifyJam(Ask::Login));
    world.approve_jams(&lea);
    lea.wait("prête", |state| state.spotify_jam.step == Step::Ready);
    let home = ready(&lea.core.discover(|discover| async move { discover.home().await }));
    assert_eq!(home.iter().map(|section| section.title.as_str()).collect::<Vec<_>>(), ["Conçu pour toi", "Radios pour toi"]);
    let more = ready(&lea.core.discover(|discover| async move { discover.artist(&id).await }));
    assert_eq!((more.source, more.listeners, more.popular[1].1), ("Spotify", Some(1_284_933), 24_100_688));
    let mix = home[0].cards[0].uri.clone();
    assert_eq!(ready(&lea.core.discover(|discover| async move { discover.contents(&mix).await })).len(), 30);
    lea.core.send(Command::Play { tracks, start: 3, context: None });
    hears(&lea, 3);
    lea.core.send(Command::Radio(seed));
    hears(&lea, 0);
    lea.core.send(Command::Next);
    hears(&lea, 20);

    // Tout fermer ferme vraiment tout.
    lea.core.send(Command::AllowSpotifyJams(false));
    lea.core.send(Command::Prefer(Preferences { discover: false, ..Preferences::default() }));
    lea.wait("fermé", |state| state.spotify_jam.step == Step::Off && !state.session.preferences.discover);
    assert!(ready(&lea.core.discover(|discover| async move { discover.trends().await })).is_empty());
}
