//! La musique rangée sur l'ordinateur, seule ou mêlée à celle de Spotify.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use testkit::{Person, World, uri, wav};
use unisson_core::model::Track;
use unisson_core::{Command, FILES, LIKED, LocalFiles, Preferences, SpotifyJamAsk, SpotifyJamStep};

/// Léa a rangé trois morceaux de trois secondes dans un dossier.
fn lea(world: &World) -> Person {
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let folder = world.folder.join("musique");
    std::fs::create_dir_all(folder.join("Demo")).unwrap();
    for (name, title) in [("a.wav", "Un"), ("Demo/b.wav", "Deux"), ("Demo/c.WAV", "Trois")] {
        std::fs::write(folder.join(name), wav("Garage", "Maquette", title, 3)).unwrap();
    }
    std::fs::write(folder.join("faux.mp3"), "pas de la musique").unwrap();
    let local = LocalFiles { on: true, music: false, downloads: false, folders: vec![folder] };
    lea.core.send(Command::Prefer(Preferences { local, ..Preferences::default() }));
    lea.wait("fichiers lus", |state| state.files > 0 && !state.scanning);
    lea
}

fn liked(person: &Person) -> Vec<Track> {
    let page = person.core.fetch(|api| async move { api.liked(0).await });
    let end = Instant::now() + Duration::from_secs(10);
    while page.get().is_none() {
        assert!(Instant::now() < end, "titres likés jamais arrivés");
        std::thread::sleep(Duration::from_millis(10));
    }
    page.get().unwrap().unwrap().items.clone()
}

fn hears(person: &Person, what: &str) {
    person.hears(what, |playing, _, paused| playing == what && !paused);
}

#[test]
fn lit_un_dossier_et_enchaine_ses_morceaux() {
    let world = World::new();
    let lea = lea(&world);
    let files = lea.core.local_files();
    assert_eq!(files.iter().map(|track| track.name.as_str()).collect::<Vec<_>>(), ["Deux", "Trois", "Un"]);
    assert_eq!(files[0].uri, "spotify:local:Garage:Maquette:Deux:3");
    let before = world.spotify.calls().len();
    lea.core.send(Command::Play { tracks: Arc::clone(&files), start: 0, context: Some(FILES.into()) });
    hears(&lea, &files[0].uri);
    lea.wait("la suite est dans la file", |state| state.plan.len() == 2 && state.player.context.as_deref() == Some(FILES));
    hears(&lea, &files[1].uri);
    lea.core.send(Command::Next);
    hears(&lea, &files[2].uri);
    lea.core.send(Command::Previous);
    hears(&lea, &files[1].uri);
    lea.core.send(Command::Toggle);
    lea.hears("la pause", |_, _, paused| paused);
    lea.core.send(Command::Seek(Duration::from_secs(1)));
    lea.hears("le déplacement", |_, position, _| position == Duration::from_secs(1));
    lea.core.send(Command::Toggle);
    hears(&lea, &files[2].uri);
    lea.wait("tout est fini", |state| state.player.paused && state.plan.is_empty());
    assert_eq!(world.spotify.calls().len(), before, "Spotify n'apprend rien des fichiers");
}

#[test]
fn se_mele_aux_titres_de_spotify() {
    let world = World::new();
    let lea = lea(&world);
    let (songs, files) = (liked(&lea), lea.core.local_files());
    let mixed: Vec<Track> = vec![songs[0].clone(), files[0].clone(), files[1].clone(), songs[1].clone(), songs[2].clone()];
    lea.core.send(Command::Play { tracks: mixed.into(), start: 0, context: None });
    hears(&lea, &uri(0));
    lea.wait("en lecture", |state| state.player.is_current(&uri(0)) && !state.player.paused);
    lea.core.send(Command::Next);
    hears(&lea, &files[0].uri);
    // Un fichier passe seul au suivant, puis rend la main à Spotify.
    hears(&lea, &files[1].uri);
    hears(&lea, &uri(1));
    lea.wait("en lecture", |state| state.player.is_current(&uri(1)));
    lea.core.send(Command::Next);
    hears(&lea, &uri(2));
}

#[test]
fn rend_la_main_a_la_liste_de_spotify() {
    let world = World::new();
    let lea = lea(&world);
    let (songs, files) = (liked(&lea), lea.core.local_files());
    lea.core.send(Command::Play { tracks: songs.into(), start: 3, context: Some(LIKED.into()) });
    hears(&lea, &uri(3));
    lea.wait("en lecture", |state| state.player.is_current(&uri(3)));
    lea.core.send(Command::Enqueue(files[2].clone()));
    lea.wait("dans la file", |state| state.plan.len() == 1);
    lea.core.send(Command::Next);
    hears(&lea, &files[2].uri);
    // La liste d'où l'on venait continue là où elle en était.
    hears(&lea, &uri(4));
    lea.wait("même liste", |state| state.player.is_current(&uri(4)) && state.player.context.as_deref() == Some(LIKED));
}

#[test]
fn reprend_un_fichier_au_lancement_suivant() {
    let world = World::new();
    let person = lea(&world);
    let files = person.core.local_files();
    person.core.send(Command::Play { tracks: Arc::clone(&files), start: 1, context: Some(FILES.into()) });
    hears(&person, &files[1].uri);
    person.core.send(Command::Toggle);
    person.wait("en pause", |state| state.player.paused);
    drop(person);
    let lea = world.stranger("lea");
    lea.wait("titre retrouvé", |state| state.player.is_current(&files[1].uri) && state.player.paused);
    lea.core.send(Command::Toggle);
    hears(&lea, &files[1].uri);
    lea.core.send(Command::Next);
    hears(&lea, &files[2].uri);
}

#[test]
fn saute_ce_que_l_on_ne_veut_plus_entendre() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let songs = liked(&lea);
    let mut preferences = Preferences::default();
    preferences.toggle_hidden(&uri(6), "Six");
    lea.core.send(Command::Prefer(preferences));
    lea.core.send(Command::Play { tracks: songs.into(), start: 5, context: Some(LIKED.into()) });
    hears(&lea, &uri(5));
    lea.wait("en lecture", |state| state.player.is_current(&uri(5)));
    lea.core.send(Command::Next);
    hears(&lea, &uri(7));
}

#[test]
fn glisse_des_suggestions_dans_une_playlist() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    lea.core.send(Command::AllowSpotifyJams(true));
    lea.core.send(Command::SpotifyJam(SpotifyJamAsk::Login));
    world.approve_jams(&lea);
    lea.wait("connexion des Jams", |state| state.spotify_jam.step == SpotifyJamStep::Ready);
    let playlist = format!("spotify:playlist:p{:0>21}", 0);
    lea.core.send(Command::Play { tracks: liked(&lea).into(), start: 0, context: Some(playlist.clone()) });
    lea.wait("en lecture", |state| state.player.is_current(&uri(0)) && state.player.context.as_ref() == Some(&playlist));
    lea.core.send(Command::Shuffle);
    lea.wait("aléatoire", |state| state.player.shuffle && state.smart.is_none());
    lea.core.send(Command::Shuffle);
    let state = lea.wait("intelligente", |state| state.smart.is_some() && !state.plan.is_empty());
    let ideas = state.smart.clone().unwrap();
    assert!(state.plan.iter().any(|item| ideas.contains(&item.track.uri)), "une suggestion est dans la file");
    assert!(state.player.is_current(&uri(0)), "la musique n'a pas été coupée");
    lea.core.send(Command::Shuffle);
    lea.wait("éteinte", |state| !state.player.shuffle && state.smart.is_none() && state.plan.is_empty());
}
