//! La page d'un épisode : où l'écoute en est, et son texte entier.

use std::time::Duration;

use eframe::egui::Ui;
use unisson_core::model::{Card, Episode as Data, Kind};
use unisson_core::{Command, Remote};

use super::collections::Saved;
use super::shows::play;
use crate::cards::page_head;
use crate::cx::Cx;
use crate::format::long_duration;
use crate::icons;
use crate::side::{about, date, facts};
use crate::theme::SOFT;
use crate::tracks::track_menu;
use crate::widgets::{Tone, button, heading, loaded, menu, round_button, soft};

pub struct Episode {
    id: String,
    data: Remote<Data>,
    saved: Saved,
}

impl Episode {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            data: cx.core.fetch(|api| async move { api.whole_episode(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:episode:{id}")),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { data, saved, .. } = self;
        let retry = loaded(ui, data, |ui, episode| {
            let track = &episode.track;
            let card = Card {
                kind: Kind::Album,
                id: track.uri.clone(),
                uri: track.uri.clone(),
                name: track.name.clone(),
                detail: String::new(),
                image: track.image.clone(),
                date: String::new(),
            };
            let current = cx.state.player.is_current(&track.uri);
            let total = Duration::from_millis(track.duration_ms);
            let here = if current { cx.state.player.position } else { Duration::from_millis(episode.position_ms) };
            let left = if episode.finished {
                "Terminé".to_owned()
            } else if here.is_zero() {
                long_duration(total)
            } else {
                format!("encore {}", long_duration(total.saturating_sub(here)))
            };
            let meta = facts(&[track.artist_names(), date(&episode.date), left]);
            page_head(
                ui,
                cx,
                &card,
                "Épisode de podcast",
                |ui, _| soft(ui, &meta),
                |ui, cx| {
                    let label = match (current, cx.state.player.paused) {
                        (true, false) => "Mettre en pause",
                        (false, _) if here.is_zero() || episode.finished => "Lire",
                        _ => "Reprendre",
                    };
                    if button(ui, label, Tone::Main).clicked() {
                        if current {
                            cx.send(Command::Toggle);
                        } else {
                            play(cx, episode, None);
                        }
                    }
                    saved.keep(ui, cx, &card);
                    let more = round_button(ui, icons::ELLIPSIS, &format!("Options de {}", track.name), false, SOFT);
                    menu(eframe::egui::Popup::menu(&more), |ui| track_menu(ui, cx, track));
                },
            );
            heading(ui, "Description");
            about(ui, if episode.about.trim().is_empty() { "Cet épisode n'a pas de description." } else { episode.about.trim() });
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}
