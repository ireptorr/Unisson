use eframe::egui::Ui;
use unisson_core::Remote;
use unisson_core::model::Card;

use super::home::intro;
use crate::cards::cards;
use crate::cx::Cx;
use crate::format::today;
use crate::widgets::{empty, heading, loaded, page_title};

/// Remplace le « Radar des sorties », que Spotify ne donne pas aux autres applications.
pub struct Releases(Remote<Vec<Card>>);

impl Releases {
    pub fn new(cx: &Cx) -> Self {
        Self(cx.core.fetch(|api| async move { api.releases().await }))
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Nouveautés de tes artistes");
        intro(ui, "Les dernières sorties des artistes que tu suis et que tu écoutes le plus.");
        let retry = loaded(ui, &self.0, |ui, releases| {
            if releases.is_empty() {
                return empty(ui, "Rien de neuf", "Suis quelques artistes pour voir leurs sorties ici.");
            }
            let month_ago = (today() - chrono::Days::new(30)).to_string();
            let split = releases.partition_point(|card| card.date >= month_ago);
            for (title, group) in [("Ce mois-ci", &releases[..split]), ("Avant", &releases[split..])] {
                if !group.is_empty() {
                    if group.len() < releases.len() {
                        heading(ui, title);
                        ui.add_space(4.0);
                    }
                    cards(ui, cx, title, group, false);
                }
            }
        });
        if retry {
            *self = Self::new(cx);
        }
    }
}
