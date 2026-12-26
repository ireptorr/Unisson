//! Historique d'écoute, jour par jour.

use std::sync::Arc;

use eframe::egui::Ui;
use unisson_core::Remote;
use unisson_core::model::Track;

use super::home::intro;
use crate::cx::Cx;
use crate::format::{clock, date_of, day, iso_date, today};
use crate::tracks::{List, Origin};
use crate::widgets::{bar, chip, empty, heading, loaded, page_title};

/// Au-delà, la page servirait surtout à défiler.
const KEPT: usize = 600;

/// Un jour d'écoute : son nom, ses titres et l'heure de chacun.
struct Day {
    name: String,
    tracks: Vec<Track>,
    notes: Vec<String>,
}

pub struct Recents {
    spotify: Remote<Vec<Track>>,
    /// Écoutes faites dans Unisson, ou les 50 dernières de tous les appareils.
    here: bool,
    days: Vec<Day>,
    seen: Option<u64>,
}

impl Recents {
    pub fn new(cx: &Cx) -> Self {
        Self { spotify: cx.core.fetch(|api| async move { api.history().await }), here: false, days: Vec::new(), seen: None }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        page_title(ui, "Écoutés récemment");
        bar(ui, |ui| {
            for (here, label) in [(false, "Tous tes appareils"), (true, "Dans Unisson")] {
                if chip(ui, label, self.here == here).clicked() {
                    self.here = here;
                }
            }
        });
        if !self.here {
            intro(ui, "Les 50 derniers titres que Spotify a comptés.");
            let retry = loaded(ui, &self.spotify, |ui, tracks| show(ui, cx, &by_day(tracks)));
            if retry {
                *self = Self::new(cx);
            }
            return;
        }
        if self.seen != Some(cx.state.listened) {
            self.seen = Some(cx.state.listened);
            self.days = local_days(cx);
        }
        intro(ui, "Gardé sur ton ordinateur seulement, à effacer quand tu veux dans les réglages.");
        show(ui, cx, &self.days);
    }
}

fn show(ui: &mut Ui, cx: &mut Cx, days: &[Day]) {
    if days.is_empty() {
        return empty(ui, "Rien pour l'instant", "Un titre rejoint l'historique après 30 secondes d'écoute.");
    }
    for day in days {
        heading(ui, &day.name);
        let list = List {
            salt: &day.name,
            tracks: &day.tracks,
            context: None,
            numbered: false,
            origin: Origin::Elsewhere,
            sortable: false,
            revision: day.tracks.len() as u64,
            notes: (!day.notes.is_empty()).then_some(day.notes.as_slice()),
        };
        list.show(ui, cx);
    }
}

fn by_day(tracks: &[Track]) -> Vec<Day> {
    let mut days: Vec<Day> = Vec::new();
    for track in tracks {
        let name = track.added.as_deref().map(iso_date).unwrap_or_default();
        let track = Track { added: None, ..track.clone() };
        match days.last_mut().filter(|day| day.name == name) {
            Some(day) => day.tracks.push(track),
            None => days.push(Day { name, tracks: vec![track], notes: Vec::new() }),
        }
    }
    days
}

fn local_days(cx: &Cx) -> Vec<Day> {
    let listens = Arc::clone(&cx.core.listens());
    let mut days: Vec<Day> = Vec::new();
    for listen in listens.iter().rev().take(KEPT) {
        let name = date_of(listen.at).map(|date| day(date, today())).unwrap_or_default();
        let time = format!("Écouté à {}", clock(listen.at));
        match days.last_mut().filter(|day| day.name == name) {
            Some(day) => {
                day.tracks.push(listen.track());
                day.notes.push(time);
            }
            None => days.push(Day { name, tracks: vec![listen.track()], notes: vec![time] }),
        }
    }
    days
}
