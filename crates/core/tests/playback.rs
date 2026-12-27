//! Lancer, passer et reprendre la musique dans les cas où Spotify répond de travers.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use testkit::{LOCKED, Person, World, uri};
use unisson_core::model::{Card, Kind, Track};
use unisson_core::{Command, LIKED, PlayerStatus, RadioSeed};

fn liked(person: &Person) -> Arc<[Track]> {
    let page = person.core.fetch(|api| async move { api.liked(0).await });
    let end = Instant::now() + Duration::from_secs(10);
    while page.get().is_none() {
        assert!(Instant::now() < end, "titres likés jamais arrivés");
        std::thread::sleep(Duration::from_millis(10));
    }
    page.get().unwrap().unwrap().items.clone().into()
}

fn hears(person: &Person, number: usize) {
    person.hears(&format!("titre {number}"), |playing, _, paused| playing == uri(number) && !paused);
}

fn playlist(number: usize) -> Card {
    let id = format!("p{number:0>21}");
    Card {
        kind: Kind::Playlist,
        uri: format!("spotify:playlist:{id}"),
        id,
        name: "Route de nuit".into(),
        detail: String::new(),
        image: None,
        date: String::new(),
    }
}

/// Léa écoute le deuxième titre de sa playlist, puis ferme et rouvre Unisson.
fn reopened(world: &World) -> Person {
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    lea.core.send(Command::Play { tracks, start: 2, context: Some(playlist(0).uri) });
    hears(&lea, 2);
    lea.wait("en lecture", |state| state.player.is_current(&uri(2)));
    lea.core.send(Command::Toggle);
    lea.wait("en pause", |state| state.player.paused);
    drop(lea);
    let lea = world.stranger("lea");
    lea.wait("titre retrouvé", |state| state.player.track.is_some() && state.player.status == PlayerStatus::Ready);
    lea
}

#[test]
fn suivant_marche_des_l_ouverture() {
    let world = World::new();
    let lea = reopened(&world);
    lea.core.send(Command::Next);
    hears(&lea, 3);
}

#[test]
fn suivant_n_est_pas_perdu_pendant_le_chargement() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    lea.wait("lecteur prêt", |state| state.player.status == PlayerStatus::Ready);
    lea.core.send(Command::Play { tracks, start: 4, context: None });
    lea.core.send(Command::Next);
    hears(&lea, 5);
}

#[test]
fn la_file_marche_des_l_ouverture() {
    let world = World::new();
    let lea = reopened(&world);
    let tracks = liked(&lea);
    lea.core.send(Command::EnqueueAll(tracks[7..10].into()));
    let state = lea.wait("file", |state| state.plan.len() == 3);
    lea.core.send(Command::JumpTo(state.plan[1].id));
    hears(&lea, 8);
    lea.wait("un seul reste", |state| state.plan.len() == 1 && state.plan[0].track.uri == uri(9));
}

#[test]
fn les_titres_likes_continuent_au_dela_des_titres_charges() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    assert_eq!(tracks.len(), 50);
    lea.core.send(Command::Play { tracks, start: 49, context: Some(LIKED.into()) });
    hears(&lea, 49);
    lea.wait("liste en cours", |state| state.player.context.as_deref() == Some(LIKED));
    lea.core.send(Command::Next);
    hears(&lea, 50);
}

#[test]
fn une_liste_refusee_est_lue_titre_par_titre() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let tracks = liked(&lea);
    lea.core.send(Command::Play { tracks: tracks[..6].into(), start: 4, context: Some(LOCKED.into()) });
    hears(&lea, 4);
    lea.core.send(Command::Next);
    hears(&lea, 5);
    assert!(lea.core.state().notices.is_empty(), "rien n'a raté");
}

#[test]
fn une_longue_playlist_entre_en_entier_dans_la_file() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let card = playlist(0);
    for _ in 0..2 {
        let known = world.spotify.playlist(0).len();
        lea.core.send(Command::AddToPlaylist {
            playlist: card.id.clone(),
            playlist_name: card.name.clone(),
            tracks: liked(&lea),
            twice: true,
        });
        lea.wait("titres ajoutés", |_| world.spotify.playlist(0).len() == known + 50);
    }
    lea.core.send(Command::Play { tracks: liked(&lea), start: 0, context: None });
    hears(&lea, 0);
    lea.core.send(Command::EnqueueCard { card, first: false });
    lea.wait("tout est là", |state| state.plan.iter().filter(|item| !item.auto).count() == 124);
}

#[test]
fn la_radio_d_un_album_trouve_son_artiste() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    lea.core.send(Command::Radio(RadioSeed {
        uri: format!("spotify:album:a{:0>21}", 2),
        name: "Plein sud".into(),
        artist: None,
        first: None,
    }));
    lea.wait("radio", |state| state.station.as_deref() == Some("Plein sud"));
    lea.hears("la radio", |_, _, paused| !paused);
}

#[test]
fn un_acces_retire_ramene_a_la_connexion() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    world.spotify.revoke("lea");
    let _ = lea.core.fetch(|api| async move { api.liked(0).await });
    lea.wait("déconnectée", |state| !state.session.logged_in && !state.notices.is_empty());
}
