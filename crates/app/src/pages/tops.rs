use std::sync::Arc;

use eframe::egui::Ui;
use unisson_core::model::{Card, Period, Track};
use unisson_core::{Command, Remote};

use super::home::intro;
use crate::cards::cards;
use crate::cx::Cx;
use crate::tracks::list;
use crate::widgets::{Tone, bar, button, chip, empty, heading, loaded, page_title};

const PERIODS: [(Period, &str); 3] = [(Period::Month, "4 semaines"), (Period::HalfYear, "6 mois"), (Period::Year, "1 an")];

/// Les plus écoutés de l'utilisateur, tels que Spotify les compte.
pub struct Tops {
    period: Period,
    artists: Remote<Vec<Card>>,
    tracks: Remote<Vec<Track>>,
    all_artists: bool,
}

impl Tops {
    pub fn new(cx: &Cx) -> Self {
        Self::of(cx, Period::Month)
    }

    fn of(cx: &Cx, period: Period) -> Self {
        Self {
            period,
            artists: cx.core.fetch(move |api| async move { api.top_artists(period).await }),
            tracks: cx.core.fetch(move |api| async move { api.top_tracks(period).await }),
            all_artists: false,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Tes plus écoutés");
        intro(ui, "Spotify les recalcule environ une fois par jour.");
        let mut chosen = None;
        bar(ui, |ui| {
            for (period, label) in PERIODS {
                if chip(ui, label, self.period == period).clicked() {
                    chosen = Some(period);
                }
            }
        });
        let mut retry = loaded(ui, &self.artists, |ui, artists| {
            if artists.is_empty() {
                return empty(ui, "Pas encore assez d'écoutes", "Reviens après quelques jours de musique.");
            }
            heading(ui, "Artistes");
            cards(ui, cx, "artistes", artists, !self.all_artists);
            let label = if self.all_artists { "Voir moins" } else { "Voir tous les artistes" };
            if artists.len() > 6 && button(ui, label, Tone::Quiet).clicked() {
                self.all_artists = !self.all_artists;
            }
        });
        retry |= loaded(ui, &self.tracks, |ui, tracks| {
            if tracks.is_empty() {
                return;
            }
            heading(ui, "Titres");
            bar(ui, |ui| {
                if button(ui, "Lire", Tone::Main).clicked() {
                    cx.send(Command::PlayAll { tracks: Arc::from(tracks.as_slice()), context: None });
                }
                if button(ui, "Dans le désordre", Tone::Quiet).clicked() {
                    cx.send(Command::PlayShuffled { tracks: Arc::from(tracks.as_slice()), context: None });
                }
            });
            ui.add_space(6.0);
            list(ui, cx, "titres", tracks, None, false);
        });
        if retry {
            chosen = Some(self.period);
        }
        if let Some(period) = chosen {
            *self = Self::of(cx, period);
        }
    }
}
