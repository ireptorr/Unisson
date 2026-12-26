use eframe::egui::Ui;
use unisson_core::{Remote, Section, SpotifyJamStep};

use super::home::{connect, intro};
use crate::cards::cards;
use crate::cx::Cx;
use crate::widgets::{empty, heading, loaded, page_title};

const TITLE: &str = "Conçu pour toi";

/// Playlists et radios que Spotify compose pour ce compte.
pub struct Mixes {
    sections: Remote<Vec<Section>>,
    sources: u64,
}

impl Mixes {
    pub fn new(cx: &Cx) -> Self {
        Self { sections: cx.core.discover(|discover| async move { discover.home().await }), sources: cx.state.sources }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        if self.sources != cx.state.sources {
            *self = Self::new(cx);
        }
        page_title(ui, TITLE);
        intro(ui, "Tes mixes et tes radios, composés par Spotify à partir de tes écoutes.");
        if !matches!(cx.state.spotify_jam.step, SpotifyJamStep::Ready | SpotifyJamStep::Busy) {
            ui.add_space(14.0);
            return connect(ui, cx);
        }
        let retry = loaded(ui, &self.sections, |ui, sections| {
            if sections.is_empty() {
                return empty(ui, "Pas encore de mix", "Spotify les compose après quelques jours d'écoute.");
            }
            for section in sections {
                if section.title != TITLE {
                    heading(ui, &section.title);
                }
                cards(ui, cx, &section.title, &section.cards, false);
            }
        });
        if retry {
            *self = Self::new(cx);
        }
    }
}
