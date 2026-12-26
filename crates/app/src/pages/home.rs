use eframe::egui::Ui;
use unisson_core::Remote;
use unisson_core::model::Home as Data;

use crate::cx::Cx;
use crate::format::greeting;
use crate::tracks::{cards, list};
use crate::widgets::{empty, heading, loaded, page_title};

const RECENT: usize = 6;

pub struct Home {
    data: Remote<Data>,
}

fn load(cx: &Cx) -> Remote<Data> {
    cx.core.fetch(|api| async move { api.home().await })
}

impl Home {
    pub fn new(cx: &Cx) -> Self {
        Self { data: load(cx) }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let name = cx.state.social.me.as_ref().map(|me| format!(" {}", me.name)).unwrap_or_default();
        page_title(ui, &format!("{}{name}", greeting()));
        let retry = loaded(ui, &self.data, |ui, home| {
            if home.recent.is_empty() && home.top_tracks.is_empty() {
                empty(ui, "Ton accueil est encore vide", "Écoute quelques titres : tes habitudes apparaîtront ici.");
            }
            if !home.top_artists.is_empty() {
                heading(ui, "Tes artistes du mois");
                cards(ui, cx, "artistes", &home.top_artists, true);
            }
            if !home.recent.is_empty() {
                heading(ui, "Écouté récemment");
                list(ui, cx, "recents", &home.recent[..home.recent.len().min(RECENT)], None, false);
            }
            if !home.top_tracks.is_empty() {
                heading(ui, "Tes titres du mois");
                list(ui, cx, "titres", &home.top_tracks, None, false);
            }
        });
        if retry {
            self.data = load(cx);
        }
    }
}
