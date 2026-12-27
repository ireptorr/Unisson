//! Peu de demandes à Spotify, et aucune pendant les pauses qu'il impose.
#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::time::{Duration, Instant};

use testkit::{Person, World};
use unisson_core::{Failure, Remote};

fn answer<T>(remote: &Remote<T>) -> Result<Arc<T>, Failure> {
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(answer) = remote.get() {
            return answer;
        }
        assert!(Instant::now() < end, "réponse jamais arrivée");
        std::thread::sleep(Duration::from_millis(10));
    }
}

/// Appels reçus à cette adresse.
fn asked(world: &World, path: &str) -> usize {
    world.spotify.calls().iter().filter(|call| call.split(' ').nth(2).is_some_and(|called| called.starts_with(path))).count()
}

fn names(person: &Person) -> Result<usize, String> {
    let page = person.core.fetch(|api| async move { api.playlists(0).await });
    answer(&page).map(|page| page.items.len()).map_err(|failure| failure.to_string())
}

fn search(person: &Person, text: &'static str) -> Result<usize, String> {
    let page = person.core.fetch(move |api| async move { api.search_tracks(text, 0).await });
    answer(&page).map(|page| page.items.len()).map_err(|failure| failure.to_string())
}

#[test]
fn rouvrir_unisson_ne_redemande_rien() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let load = |person: &Person| {
        answer(&person.core.fetch(|api| async move { api.home().await })).unwrap();
        answer(&person.core.fetch(|api| async move { api.releases().await })).unwrap();
        names(person).unwrap();
        search(person, "marée").unwrap();
    };
    load(&lea);
    let count = || ["me/top", "me/playlists", "me/following", "artists", "search"].map(|path| asked(&world, path));
    let before = count();
    assert!(before.iter().all(|calls| *calls > 0));
    drop(lea);
    load(&world.stranger("lea"));
    assert_eq!(count(), before);
}

#[test]
fn une_pause_tient_apres_un_redemarrage_et_ne_bloque_que_son_groupe() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let found = search(&lea, "marée").unwrap();
    world.spotify.exhaust("search", 81_488);
    let refusal = search(&lea, "quai").unwrap_err();
    assert!(refusal.contains("22 h 39"), "{refusal}");
    let calls = asked(&world, "search");
    drop(lea);

    let lea = world.stranger("lea");
    assert!(lea.core.pause().is_some_and(|left| left > Duration::from_secs(81_000)));
    assert!(search(&lea, "quai").is_err());
    assert_eq!(search(&lea, "marée"), Ok(found), "ce qui est connu reste montré");
    assert_eq!(asked(&world, "search"), calls, "rien ne part pendant la pause");
    assert!(names(&lea).is_ok(), "le reste répond encore");

    // Se reconnecter ne raccourcit pas la pause : elle vise l'application, pas le compte.
    world.log_in(&lea);
    assert!(search(&lea, "marée").is_err());
    assert_eq!(asked(&world, "search"), calls);
}

#[test]
fn seuls_les_titres_inconnus_sont_demandes() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let id = |number: usize| testkit::uri(number).rsplit(':').next().unwrap().to_owned();
    let read = |numbers: &[usize]| {
        let ids: Vec<String> = numbers.iter().map(|number| id(*number)).collect();
        answer(&lea.core.fetch(|api| async move { api.tracks(&ids).await }))
            .unwrap()
            .iter()
            .map(|track| track.uri.clone())
            .collect::<Vec<_>>()
    };
    read(&[1, 2, 3]);
    let calls = asked(&world, "tracks");
    assert_eq!(read(&[3, 1, 3]), [3, 1, 3].map(testkit::uri));
    assert_eq!(asked(&world, "tracks"), calls);
    assert_eq!(read(&[2, 4]), [2, 4].map(testkit::uri));
    assert_eq!(asked(&world, "tracks"), calls + 1);
}

#[test]
fn deux_lectures_simultanees_n_en_font_qu_une() {
    let world = World::new();
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let calls = asked(&world, "me/albums");
    let both = [(); 2].map(|()| lea.core.fetch(|api| async move { api.albums(0).await }));
    both.iter().for_each(|page| drop(answer(page).unwrap()));
    assert_eq!(asked(&world, "me/albums"), calls + 1);
}
