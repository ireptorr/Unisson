//! La page d'un titre : ses paroles, des titres proches et ce que son artiste a de plus écouté.

use eframe::egui::{Label, RichText, Ui};
use unisson_core::model::{Card, Kind, Track};
use unisson_core::{ArtistMore, Command, Line, Remote};

use super::collections::Saved;
use crate::cards::page_head;
use crate::cx::Cx;
use crate::format::long_duration;
use crate::icons;
use crate::theme::{SOFT, TEXT, body};
use crate::tracks::{artist_routes, list, track_menu};
use crate::widgets::{self, Tone, button, heading, loaded, menu, round_button};

/// Lignes montrées avant « Voir plus ».
const SHORT: usize = 12;
const FEW: usize = 5;

pub struct Song {
    id: String,
    track: Remote<Track>,
    saved: Saved,
    lyrics: Option<Remote<Vec<Line>>>,
    near: Option<Remote<Vec<Track>>>,
    artist: Option<Remote<ArtistMore>>,
    whole: bool,
}

impl Song {
    pub fn new(cx: &Cx, id: &str) -> Self {
        let wanted = id.to_owned();
        Self {
            id: id.to_owned(),
            track: cx.core.fetch(|api| async move { api.track(&wanted).await }),
            saved: Saved::new(cx, format!("spotify:track:{id}")),
            lyrics: None,
            near: None,
            artist: None,
            whole: false,
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let Self { track, saved, lyrics, near, artist, whole, .. } = self;
        let retry = loaded(ui, track, |ui, track| {
            head(ui, cx, track, saved);
            ui.add_space(12.0);
            let lines = lyrics.get_or_insert_with(|| cx.core.lyrics(super::wanted(track)));
            if let Some(Ok(lines)) = lines.get()
                && !lines.is_empty()
            {
                words(ui, &lines, whole);
            }
            let radio = near.get_or_insert_with(|| {
                let (uri, first) = (track.uri.clone(), track.artists.first().cloned());
                cx.core.discover(|discover| async move { discover.radio(&uri, first.as_ref()).await })
            });
            if let Some(Ok(found)) = radio.get() {
                let few: Vec<Track> = found.iter().filter(|other| other.uri != track.uri).take(FEW).cloned().collect();
                if !few.is_empty() {
                    heading(ui, "Titres proches");
                    list(ui, cx, "proches", &few, None, false);
                }
            }
            let Some((id, name)) = track.artists.iter().find_map(|artist| Some((artist.id.clone()?, &artist.name))) else { return };
            let more = artist.get_or_insert_with(|| cx.core.discover(|discover| async move { discover.artist(&id).await }));
            if let Some(Ok(more)) = more.get()
                && !more.popular.is_empty()
            {
                heading(ui, &format!("Les plus écoutés de {name}"));
                let popular: Vec<Track> = more.popular.iter().take(FEW).map(|(track, _)| track.clone()).collect();
                list(ui, cx, "populaires", &popular, None, true);
            }
        });
        if retry {
            *self = Self::new(cx, &self.id);
        }
    }
}

fn head(ui: &mut Ui, cx: &mut Cx, track: &Track, saved: &mut Saved) {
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
    let playing = current && !cx.state.player.paused;
    let length = long_duration(std::time::Duration::from_millis(track.duration_ms));
    page_head(
        ui,
        cx,
        &card,
        if track.explicit { "Titre explicite" } else { "Titre" },
        |ui, cx| {
            let rect = ui.available_rect_before_wrap();
            let left = eframe::egui::pos2(rect.left(), rect.top() + 10.0);
            let id = ui.scope_id();
            let used = widgets::links(ui, cx, left, rect.width(), 14.5, id.with("artistes"), &artist_routes(&track.artists, false));
            let album = track.album.as_ref().map(|album| (album.name.as_str(), album.id.clone().map(super::Route::Album)));
            let next = left + eframe::egui::vec2(used + 14.0, 0.0);
            let more = album.map_or(0.0, |album| widgets::links(ui, cx, next, rect.right() - next.x, 14.5, id.with("album"), &[album]));
            let after = next + eframe::egui::vec2(more + 14.0, 0.0);
            widgets::paint_line(ui, after, &length, body(14.5), SOFT, 120.0);
        },
        |ui, cx| {
            let (id, rect) = ui.allocate_space(eframe::egui::vec2(58.0, 58.0));
            let label = if playing { "Mettre en pause" } else { "Lire" };
            if widgets::play_circle(ui, rect.center(), 27.0, id, label, playing).clicked() {
                cx.send(if current { Command::Toggle } else { Command::Play { tracks: [track.clone()].into(), start: 0, context: None } });
            }
            saved.like(ui, cx, &card);
            let more = round_button(ui, icons::ELLIPSIS, &format!("Options de {}", track.name), false, SOFT);
            menu(eframe::egui::Popup::menu(&more), |ui| track_menu(ui, cx, track));
        },
    );
}

fn words(ui: &mut Ui, lines: &[Line], whole: &mut bool) {
    heading(ui, "Paroles");
    let shown = if *whole { lines.len() } else { SHORT.min(lines.len()) };
    for line in &lines[..shown] {
        ui.add(Label::new(RichText::new(&line.text).font(body(16.0)).color(TEXT)).wrap());
    }
    if lines.len() > SHORT && button(ui, if *whole { "Voir moins" } else { "Voir plus" }, Tone::Quiet).clicked() {
        *whole = !*whole;
    }
}
