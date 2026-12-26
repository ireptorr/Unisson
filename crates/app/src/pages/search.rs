use std::time::Duration;

use eframe::egui::Ui;
use unisson_core::Remote;
use unisson_core::model::Search as Found;

use crate::cx::Cx;
use crate::tracks::{cards, list};
use crate::widgets::{empty, heading, loaded};

/// Assez long pour ne pas dépenser une requête par lettre tapée.
const TYPING: f64 = 0.3;

#[derive(Default)]
pub struct Search {
    /// Texte du champ, dans la barre du haut.
    pub text: String,
    /// Dernier texte vu, et depuis quand il ne change plus.
    settling: (String, f64),
    results: Option<(String, Remote<Found>)>,
    /// Gardés à l'écran pendant que les suivants chargent : la page ne clignote pas entre deux lettres.
    shown: Option<Remote<Found>>,
}

impl Search {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let wanted = self.text.trim();
        let now = ui.input(|input| input.time);
        if self.settling.0 != wanted {
            self.settling = (wanted.to_owned(), now);
        }
        if wanted.is_empty() {
            self.results = None;
            self.shown = None;
            return empty(ui, "Que veux-tu écouter ?", "Cherche un titre, un artiste, un album ou une playlist.");
        }
        if self.results.as_ref().is_none_or(|(text, _)| text != wanted) {
            let left = TYPING - (now - self.settling.1);
            if left <= 0.0 {
                let text = wanted.to_owned();
                self.results = Some((wanted.to_owned(), cx.core.fetch(move |api| async move { api.search(&text).await })));
            } else {
                ui.ctx().request_repaint_after(Duration::from_secs_f64(left));
            }
        }
        if let Some((_, results)) = &self.results
            && (self.shown.is_none() || results.get().is_some())
        {
            self.shown = Some(results.clone());
        }
        let Some(shown) = &self.shown else { return crate::widgets::skeleton(ui, 8) };
        let retry = loaded(ui, shown, |ui, found| {
            if found.tracks.is_empty() && found.artists.is_empty() && found.albums.is_empty() && found.playlists.is_empty() {
                return empty(ui, &format!("Rien pour « {wanted} »"), "Vérifie l'orthographe ou essaie avec moins de mots.");
            }
            if !found.tracks.is_empty() {
                heading(ui, "Titres");
                list(ui, cx, "titres", &found.tracks, None, false);
            }
            for (title, items) in [("Artistes", &found.artists), ("Albums", &found.albums), ("Playlists", &found.playlists)] {
                if !items.is_empty() {
                    heading(ui, title);
                    cards(ui, cx, title, items, true);
                }
            }
        });
        if retry {
            self.results = None;
            self.shown = None;
        }
    }
}
