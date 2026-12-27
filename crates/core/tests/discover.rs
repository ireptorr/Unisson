//! La file, la lecture automatique, les radios et les suggestions, contre le faux Spotify.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use testkit::{BLEND_LINK, Person, World, uri};
use unisson_core::model::Track;
use unisson_core::{
    BlendStep, Command, ConcertFilter, Preferences, Quality, RadioSeed, Remote, Sound, SpotifyJamAsk as Ask, SpotifyJamStep as Step, TRENDS,
};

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
    let trends = ready(&lea.core.discover(|discover| async move { discover.trends(TRENDS).await }));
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
    assert!(ready(&lea.core.discover(|discover| async move { discover.trends(TRENDS).await })).is_empty());
}

/// Avec la connexion des Jams, que tout ce qui suit demande.
fn inside(world: &World, name: &str) -> Person {
    let person = world.stranger(name);
    world.log_in(&person);
    person.core.send(Command::AllowSpotifyJams(true));
    person.core.send(Command::SpotifyJam(Ask::Login));
    world.approve_jams(&person);
    person.wait("connexion des Jams", |state| state.spotify_jam.step == Step::Ready);
    person
}

#[test]
fn trouve_les_concerts_et_leurs_billets() {
    let world = World::new();
    let lea = inside(&world, "lea");
    let spot = ready(&lea.core.discover(|discover| async move { discover.concert_place(None).await }));
    assert_eq!((spot.place.as_ref().unwrap().name.as_str(), spot.genres.len()), ("Paris", 12));
    let filter = ConcertFilter { place: spot.place.clone(), radius: 100, ..ConcertFilter::default() };
    let (first, again) = (filter.clone(), filter.clone());
    let page = ready(&lea.core.discover(|discover| async move { discover.concerts(first, None).await }));
    assert_eq!((page.groups.len(), page.all.len()), (2, 14));
    let next = page.next.clone();
    let rest = ready(&lea.core.discover(|discover| async move { discover.concerts(again, next).await }));
    assert_eq!((rest.all.len(), rest.next.is_none()), (14, true));
    assert_eq!(*ready(&lea.core.discover(|discover| async move { discover.count_concerts(filter).await })), 28);
    let concert = ready(&lea.core.discover(|discover| async move { discover.concert("c1").await }));
    assert_eq!((concert.offers.len(), concert.offers[1].sold_out, concert.related.len()), (2, true, 6));
    for wanted in [true, false] {
        assert_eq!(*ready(&lea.core.discover(move |discover| async move { discover.mark_concert("c1", wanted).await })), wanted);
        assert_eq!(ready(&lea.core.discover(|discover| async move { discover.concert("c1").await })).saved, wanted);
    }
    // Une ville retenue par son seul nom retrouve ses coordonnées.
    let places = ready(&lea.core.discover(|discover| async move { discover.find_places("Lyon").await }));
    let chosen = unisson_core::Place { geohash: String::new(), ..places[0].clone() };
    let spot = ready(&lea.core.discover(|discover| async move { discover.concert_place(Some(chosen)).await }));
    assert_eq!(spot.place, Some(places[0].clone()));
}

#[test]
fn ne_cree_ni_ne_rejoint_un_blend_sans_qu_on_le_demande() {
    let world = World::new();
    let lea = inside(&world, "lea");
    let written =
        || world.spotify.calls().into_iter().filter(|call| call.contains(" blend/") && !call.contains(" GET ")).collect::<Vec<_>>();
    assert_eq!(ready(&lea.core.discover(|discover| async move { discover.blends().await })).len(), 1);
    let text = format!("Viens ! {BLEND_LINK}");
    let invite = ready(&lea.core.discover(|discover| async move { discover.blend_invite(&text).await }));
    assert_eq!((invite.step, invite.people[0].name.as_str()), (BlendStep::Open, "Tom"));
    assert!(written().is_empty(), "voir une invitation ne change rien");

    let id = invite.id.clone();
    let joined = ready(&lea.core.discover(|discover| async move { discover.join_blend(&id).await })).to_string();
    assert_eq!(written(), ["lea PUT blend/v2/join/invitationdetom"]);
    let page = ready(&lea.core.discover(|discover| async move { discover.blend(&joined).await }));
    assert_eq!((page.people.len(), page.stories.len(), page.tracks.len()), (2, 3, 30));
    let link = ready(&lea.core.discover(|discover| async move { discover.create_blend().await }));
    assert!(link.starts_with("https://open.spotify.com/blend/taste-match/"));

    let list = lea.core.discover(|discover| async move { discover.blends().await });
    let id = ready(&list)[0].id.clone();
    let wanted = id.clone();
    ready(&lea.core.discover(|discover| async move { discover.rename_blend(&wanted, " Nous deux ").await }));
    let wanted = id.clone();
    let page = ready(&lea.core.discover(|discover| async move { discover.blend(&wanted).await }));
    assert_eq!((page.title.as_str(), page.rights.rename, page.rights.leave), ("Nous deux", true, true));
    ready(&lea.core.discover(|discover| async move { discover.leave_blend(&id).await }));
    assert_eq!(ready(&lea.core.discover(|discover| async move { discover.blends().await })).len(), 1);
}

#[test]
fn le_dj_presente_ses_titres_et_change_d_avis() {
    let world = World::new();
    let lea = inside(&world, "lea");
    lea.core.send(Command::Dj);
    hears(&lea, 5);
    let state = lea.wait("thème", |state| state.dj.as_ref().is_some_and(|dj| dj.theme == "Pour rouler la nuit" && !dj.looking));
    assert_eq!(state.dj.as_ref().unwrap().words, "Salut Léa, content de te revoir. On continue avec Tempête Calme.");
    let said = |what: &str, wanted: &[&str]| {
        lea.wait(what, |_| lea.player.voices().iter().map(|voice| voice.rsplit('/').next().unwrap()).eq(wanted.iter().copied()));
    };
    said("bonjour", &["bonjour.mp3", "suite.mp3"]);

    // « Laisser le DJ choisir autre chose » passe à la série suivante.
    lea.core.send(Command::Dj);
    hears(&lea, 10);
    said("changement", &["bonjour.mp3", "suite.mp3", "autre.mp3"]);

    // Au dernier titre, la série d'après s'enchaîne toute seule.
    for number in 11..15 {
        lea.core.send(Command::Next);
        hears(&lea, number);
        lea.wait("arrivé", |state| state.player.is_current(&uri(number)));
    }
    lea.core.send(Command::Next);
    hears(&lea, 15);
    lea.wait("thème suivant", |state| state.dj.as_ref().is_some_and(|dj| dj.theme == "Doux et lointain") && state.plan.len() == 4);
    said("suite", &["bonjour.mp3", "suite.mp3", "autre.mp3", "suite.mp3"]);

    // Sans sa voix, il choisit encore. Lancer autre chose le renvoie.
    lea.core.send(Command::Prefer(Preferences { dj_voice: false, ..Preferences::default() }));
    lea.core.send(Command::Dj);
    hears(&lea, 20);
    lea.wait("thème muet", |state| state.dj.as_ref().is_some_and(|dj| dj.theme == "Pour rouler la nuit"));
    assert_eq!(lea.player.voices().len(), 4);
    lea.core.send(Command::Play { tracks: liked(&lea)[2..4].into(), start: 0, context: None });
    lea.wait("DJ parti", |state| state.dj.is_none() && state.plan.is_empty());
}

#[test]
fn montre_la_video_d_un_titre_qui_en_a_une() {
    let world = World::new();
    let lea = inside(&world, "lea");
    lea.core.send(Command::Canvas(uri(3)));
    lea.core.send(Command::Canvas(uri(4)));
    let state = lea.wait("vidéo", |state| state.canvas.as_ref().is_some_and(|canvas| canvas.uri == uri(4) && canvas.frames.len() == 2));
    assert!(state.canvas.as_ref().unwrap().frames[0].starts_with(&[0xff, 0xd8]));
}
