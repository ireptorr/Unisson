use std::sync::Arc;

use eframe::egui::Ui;
use unisson_core::model::{Card, Track};
use unisson_core::{Command, Remote, TRENDS};

use super::home::intro;
use crate::cards::cards;
use crate::cx::Cx;
use crate::tracks::list;
use crate::widgets::{Tone, bar, button, empty, heading, loaded, page_title};

/// Les classements officiels ne sont plus donnés aux autres applications : ceux-ci viennent d'une base libre.
pub struct Charts {
    tracks: Remote<Vec<Track>>,
    artists: Remote<Vec<Card>>,
    sources: u64,
}

impl Charts {
    pub fn new(cx: &Cx) -> Self {
        Self {
            tracks: cx.core.discover(|discover| async move { discover.trends(TRENDS).await }),
            artists: cx.core.discover(|discover| async move { discover.trending_artists().await }),
            sources: cx.state.sources,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if self.sources != cx.state.sources {
            *self = Self::new(cx);
        }
        page_title(ui, "Tendances");
        intro(ui, "Ce que le monde écoute cette semaine, d'après la base libre ListenBrainz.");
        if !cx.state.session.preferences.discover {
            empty(ui, "Les suggestions sont coupées", "Réactive-les dans les réglages pour voir les tendances.");
            return;
        }
        if let Some(Ok(artists)) = self.artists.get()
            && !artists.is_empty()
        {
            heading(ui, "Artistes du moment");
            cards(ui, cx, "artistes", &artists, true);
        }
        let retry = loaded(ui, &self.tracks, |ui, tracks| {
            if tracks.is_empty() {
                return empty(ui, "Pas de classement pour l'instant", "Réessaie un peu plus tard.");
            }
            heading(ui, "Titres du moment");
            bar(ui, |ui| {
                if button(ui, "Lire", Tone::Main).clicked() {
                    cx.send(Command::PlayAll { tracks: Arc::from(tracks.as_slice()), context: None });
                }
                if button(ui, "Dans le désordre", Tone::Quiet).clicked() {
                    cx.send(Command::PlayShuffled { tracks: Arc::from(tracks.as_slice()), context: None });
                }
            });
            ui.add_space(6.0);
            list(ui, cx, "titres", tracks, None, true);
        });
        if retry {
            *self = Self::new(cx);
        }
    }
}
