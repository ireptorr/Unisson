//! Le titre en cours sur un faux Discord.
#![cfg(unix)]
#![allow(clippy::unwrap_used)]

use std::time::Duration;

use testkit::{FakeDiscord, World, uri};
use unisson_core::{Command, Preferences};

#[test]
fn montre_le_titre_en_cours_sur_discord() {
    let world = World::new();
    let discord = FakeDiscord::open(&world.discord());
    let lea = world.stranger("lea");
    world.log_in(&lea);
    let page = lea.core.fetch(|api| async move { api.liked(0).await });
    lea.wait("titres", |_| page.get().is_some());
    let tracks: std::sync::Arc<[_]> = page.get().unwrap().unwrap().items.as_slice().into();

    lea.core.send(Command::Play { tracks: tracks.clone(), start: 2, context: None });
    let first = discord.wait("le premier titre", |shown| shown["details"] == tracks[2].name.as_str());
    assert_eq!(first["type"], 2);
    assert!(first["timestamps"]["end"].as_u64() > first["timestamps"]["start"].as_u64());

    // Changer de titre remplace l'ancien sans vider le profil entre les deux.
    lea.core.send(Command::Next);
    lea.hears("le suivant", |playing, _, _| playing == uri(3));
    let second = discord.wait("le suivant", |shown| shown["details"] == tracks[3].name.as_str());
    assert_eq!(discord.shown().len(), 2, "{:?}", discord.shown());

    // Avancer dans le titre corrige la barre de temps.
    lea.core.send(Command::Seek(Duration::from_secs(60)));
    let before = second["timestamps"]["start"].as_u64().unwrap();
    discord.wait("la nouvelle position", |shown| shown["timestamps"]["start"].as_u64().is_some_and(|start| start + 40 < before));

    lea.core.send(Command::Toggle);
    discord.wait("rien pendant la pause", serde_json::Value::is_null);
    lea.core.send(Command::Toggle);
    discord.wait("la reprise", |shown| shown["details"] == tracks[3].name.as_str());
    lea.core.send(Command::Prefer(Preferences { discord: false, ..Preferences::default() }));
    discord.wait("rien, réglage éteint", serde_json::Value::is_null);
}
