//! Le profil d'un ami Spotify : ce qu'il écoute, ses artistes et ses playlists publiques.

use eframe::egui::Ui;
use unisson_core::model::{Card, Kind};
use unisson_core::{ChatTarget, Command, Remote, SpotifyFriends, SpotifyProfile};

use super::collections::Saved;
use crate::cards::{cards, page_head};
use crate::cx::{Ask, Cx};
use crate::format::count;
use crate::widgets::{Tone, button, empty, heading, loaded, soft};

pub struct Person {
    id: String,
    data: Remote<SpotifyProfile>,
    saved: Saved,
}

impl Person {
    pub fn new(cx: &Cx, id: &str) -> Self {
        Self { id: id.to_owned(), data: cx.core.spotify_profile(id), saved: Saved::new(cx, format!("spotify:user:{id}")) }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { id, data, saved } = self;
        let retry = loaded(ui, data, |ui, profile| {
            let head = Card {
                // Comme un artiste, une personne a un portrait rond.
                kind: Kind::Artist,
                id: id.clone(),
                uri: format!("spotify:user:{id}"),
                name: profile.name.clone(),
                detail: String::new(),
                image: profile.image.clone(),
                date: String::new(),
            };
            let friend = match &cx.state.spotify_jam.friends {
                SpotifyFriends::Known(friends) => friends.iter().find(|friend| friend.id == *id).cloned(),
                _ => None,
            };
            let facts = [
                (!profile.playlists.is_empty()).then(|| count(profile.playlists.len(), "playlist")),
                profile.followers.map(|many| format!("{many} {}", if many > 1 { "abonnés" } else { "abonné" })),
                profile.following.map(|many| format!("{many} {}", if many > 1 { "abonnements" } else { "abonnement" })),
            ];
            let facts = facts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
            page_head(
                ui,
                cx,
                &head,
                "Profil",
                |ui, _| soft(ui, &facts),
                |ui, cx| {
                    if let Some(friend) = &friend
                        && button(ui, "Lire son dernier titre", Tone::Main).on_hover_text(&friend.track).clicked()
                    {
                        cx.send(Command::PlayUri(friend.track_uri.clone()));
                    }
                    saved.follow(ui, cx, &head);
                    if button(ui, "Écrire", Tone::Quiet).clicked() {
                        cx.asks.push(Ask::Chat(Some(ChatTarget::Person(id.clone()))));
                    }
                    if button(ui, "Copier le lien du profil", Tone::Quiet).clicked() {
                        cx.copy(ui.ctx(), &format!("https://open.spotify.com/user/{id}"), "Lien copié.");
                    }
                },
            );
            if !profile.artists.is_empty() {
                heading(ui, "Artistes écoutés récemment");
                cards(ui, cx, "artistes", &profile.artists, true);
            }
            if !profile.playlists.is_empty() {
                heading(ui, "Playlists publiques");
                cards(ui, cx, "playlists", &profile.playlists, false);
            }
            if profile.artists.is_empty() && profile.playlists.is_empty() {
                empty(ui, "Rien de public ici", "Cette personne ne montre ni playlists ni artistes sur son profil.");
            }
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}
