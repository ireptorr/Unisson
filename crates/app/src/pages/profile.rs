//! Le compte de l'utilisateur, tel que les autres le voient, avec ce qu'il écoute le plus.

use eframe::egui::{OpenUrl, Ui};
use unisson_core::Remote;
use unisson_core::model::{Card, Kind, Period, Track};

use super::Route;
use crate::cards::{cards, page_head};
use crate::cx::Cx;
use crate::format::count;
use crate::tracks::list;
use crate::widgets::{Tone, button, heading, heading_more, skeleton, soft};

const TOP: usize = 5;

pub struct Profile {
    artists: Remote<Vec<Card>>,
    tracks: Remote<Vec<Track>>,
}

impl Profile {
    pub fn new(cx: &Cx) -> Self {
        Self {
            artists: cx.core.fetch(|api| async move { api.top_artists(Period::Month).await }),
            tracks: cx.core.fetch(|api| async move { api.top_tracks(Period::Month).await }),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Some(me) = cx.shelf.me() else { return skeleton(ui, 6) };
        let head = Card {
            // Comme un artiste, une personne a un portrait rond.
            kind: Kind::Artist,
            id: me.id.clone(),
            uri: format!("spotify:user:{}", me.id),
            name: me.name.clone(),
            detail: String::new(),
            image: me.image.clone(),
            date: String::new(),
        };
        let shelf = cx.shelf;
        let mine: Vec<Card> = shelf.playlists.items.iter().filter(|card| card.detail == me.name).cloned().collect();
        let facts = format!(
            "{} · {}",
            count(mine.len(), "playlist"),
            count(shelf.artists.items.len(), "artiste suivi").replace("artiste suivis", "artistes suivis")
        );
        let link = format!("https://open.spotify.com/user/{}", me.id);
        page_head(
            ui,
            cx,
            &head,
            "Profil",
            |ui, _| soft(ui, &facts),
            |ui, cx| {
                if button(ui, "Copier le lien du profil", Tone::Quiet).clicked() {
                    cx.copy(ui.ctx(), &link, "Lien copié.");
                }
                if button(ui, "Modifier sur Spotify", Tone::Quiet).clicked() {
                    ui.ctx().open_url(OpenUrl::new_tab("https://www.spotify.com/account/profile/"));
                }
                if button(ui, "Tes statistiques", Tone::Quiet).clicked() {
                    cx.go(Route::Stats);
                }
            },
        );
        if let Some(Ok(artists)) = self.artists.get()
            && !artists.is_empty()
        {
            if heading_more(ui, "Tes artistes du mois", "Tout voir") {
                cx.go(Route::Tops);
            }
            cards(ui, cx, "artistes", &artists, true);
        }
        if let Some(Ok(tracks)) = self.tracks.get()
            && !tracks.is_empty()
        {
            if heading_more(ui, "Tes titres du mois", "Tout voir") {
                cx.go(Route::Tops);
            }
            list(ui, cx, "titres", &tracks[..tracks.len().min(TOP)], None, true);
        }
        if !mine.is_empty() {
            heading(ui, "Tes playlists");
            cards(ui, cx, "playlists", &mine, true);
        }
        if !shelf.artists.items.is_empty() {
            if heading_more(ui, "Artistes que tu suis", "Tout voir") {
                cx.go(Route::Shelf(Kind::Artist));
            }
            cards(ui, cx, "suivis", &shelf.artists.items, true);
        }
    }
}
