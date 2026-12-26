//! Panneau de droite : les amis, la file ou le titre en cours.

use eframe::egui::{Align2, Label, Popup, Rect, RichText, ScrollArea, Ui, UiBuilder, pos2, vec2};
use unisson_core::model::{Card, Track};
use unisson_core::{Command, Remote};

use crate::cards::{card_route, picture};
use crate::cx::{Ask, Cx};
use crate::format;
use crate::icons;
use crate::pages::Route;
use crate::people::{HEAD, PAD};
use crate::pictures::Size;
use crate::theme::{GROUND, PANEL, SOFT, TEXT, body, mix, strong, title};
use crate::tracks::{ROW, Row, artist_routes, row, track_menu};
use crate::transport::{self, Tint};
use crate::widgets::{self, IconButton, Tone, button, chip, empty, loaded, menu};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    People,
    Queue,
    Playing,
}

#[derive(Default)]
pub struct Panels {
    queue: Queue,
    playing: Playing,
}

impl Panels {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, side: Side) {
        match side {
            Side::Queue => self.queue.ui(ui, cx),
            Side::Playing => self.playing.ui(ui, cx),
            Side::People => {}
        }
    }
}

fn head(ui: &mut Ui, cx: &mut Cx, text: &str, side: Side) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), HEAD));
    widgets::paint_line(ui, pos2(rect.left() + PAD + 4.0, rect.center().y), text, title(20.0), TEXT, rect.width() - 70.0);
    if IconButton::new(icons::X, "Fermer le panneau")
        .show(ui, pos2(rect.right() - PAD - 10.0, rect.center().y), id.with("fermer"))
        .clicked()
    {
        cx.asks.push(Ask::Side(side));
    }
}

// --- File --------------------------------------------------------------------

type Tracks = Remote<Vec<Track>>;

/// Ce qui rend la file périmée : le titre en cours et les ajouts.
type QueueOf = (Option<String>, u64);

#[derive(Default)]
struct Queue {
    tracks: Option<(QueueOf, Tracks)>,
    /// Gardée à l'écran pendant que la suivante charge.
    shown: Option<Tracks>,
    history: Option<(QueueOf, Tracks)>,
    past: bool,
}

impl Queue {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        ui.painter().rect_filled(ui.max_rect(), 0, PANEL);
        head(ui, cx, "À suivre", Side::Queue);
        ui.horizontal(|ui| {
            ui.add_space(PAD);
            if chip(ui, "File", !self.past).clicked() {
                self.past = false;
            }
            if chip(ui, "Écoutés", self.past).clicked() {
                self.past = true;
            }
        });
        ui.add_space(6.0);
        let playing = cx.state.player.track.as_ref().map(|track| track.uri.clone());
        let of = (playing, cx.state.queue);
        let body = ui.available_rect_before_wrap();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(body.shrink2(vec2(8.0, 0.0))).id_salt(self.past));
        ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut ui, |ui| if self.past { self.history(ui, cx, of) } else { self.next(ui, cx, of) });
    }

    fn next(&mut self, ui: &mut Ui, cx: &mut Cx, of: QueueOf) {
        if let Some(jam) = cx.state.social.jam.clone() {
            let tracks: Vec<Track> = jam.queue.iter().map(|entry| unisson_core::from_shared(&entry.track)).collect();
            if tracks.is_empty() {
                empty(ui, "La file du jam est vide", "Ajoute des titres depuis leur menu.");
            } else {
                rows(ui, cx, "jam", &tracks);
            }
            ui.vertical_centered(|ui| {
                if button(ui, "Voir le jam", Tone::Quiet).clicked() {
                    cx.go(Route::Jam);
                }
            });
            return;
        }
        if let Some(track) = cx.state.player.track.clone() {
            label(ui, "En lecture");
            rows(ui, cx, "en-cours", &[track]);
        }
        if self.tracks.as_ref().is_none_or(|(known, _)| *known != of) {
            self.tracks = Some((of, cx.core.fetch(|api| async move { api.queue().await })));
        }
        if let Some((_, tracks)) = &self.tracks
            && (self.shown.is_none() || tracks.get().is_some())
        {
            self.shown = Some(tracks.clone());
        }
        label(ui, "Ensuite");
        let Some(shown) = &self.shown else { return };
        let retry = loaded(ui, shown, |ui, tracks| {
            if tracks.is_empty() {
                empty(ui, "La file est vide", "Ajoute des titres depuis leur menu.");
            } else {
                rows(ui, cx, "file", tracks);
            }
        });
        if retry {
            self.tracks = None;
            self.shown = None;
        }
    }

    fn history(&mut self, ui: &mut Ui, cx: &mut Cx, of: QueueOf) {
        if self.history.as_ref().is_none_or(|(known, _)| *known != of) {
            self.history = Some((of, cx.core.fetch(|api| async move { api.history().await })));
        }
        let Some((_, tracks)) = &self.history else { return };
        let retry = loaded(ui, tracks, |ui, tracks| rows(ui, cx, "écoutés", tracks));
        if retry {
            self.history = None;
        }
    }
}

fn label(ui: &mut Ui, text: &str) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 30.0));
    ui.painter().text(pos2(rect.left() + 12.0, rect.center().y), Align2::LEFT_CENTER, text, strong(13.0), SOFT);
}

fn rows(ui: &mut Ui, cx: &mut Cx, salt: &str, tracks: &[Track]) {
    let id = ui.scope_id().with(salt);
    widgets::visible_rows(ui, tracks.len(), ROW, |ui, index, rect| {
        let track = &tracks[index];
        if row(ui, cx, rect, id.with(index), &Row { track, number: None, note: None, entry: None, place: index }) {
            // Sauter dans la file la rejoue à partir d'ici : l'API ne sait pas y avancer.
            cx.send(Command::Play { tracks: tracks.into(), start: index, context: None });
        }
    });
}

// --- Titre en cours ------------------------------------------------------------

#[derive(Default)]
struct Playing {
    tint: Tint,
    artist: Option<(String, Remote<Card>)>,
}

impl Playing {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        let tone = self.tint.follow(ui, cx, PANEL, 0.3);
        ui.painter().rect_filled(area, 0, PANEL);
        let end = area.top() + area.height() * 0.6;
        ui.painter().add(eframe::egui::Shape::gradient_rect(area.with_max_y(end), eframe::egui::Direction::TopDown, [tone, PANEL]));
        head(ui, cx, "Lecture en cours", Side::Playing);
        let Some(track) = cx.state.player.track.clone() else {
            return empty(ui, "Rien en lecture", "Choisis un titre pour commencer.");
        };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width() - 2.0 * PAD;
            let (id, rect) = ui.allocate_space(vec2(ui.available_width(), width));
            let art = Rect::from_center_size(rect.center(), vec2(width, width));
            widgets::cover(ui, cx, art, track.image.as_deref(), Size::Large, 14.0);
            transport::crew(ui, cx, art);
            ui.add_space(if cx.state.social.jam.is_some() { 26.0 } else { 14.0 });

            let name = widgets::rows(ui, &track.name, title(20.0), TEXT, width - 112.0, 3);
            let (_, line) = ui.allocate_space(vec2(ui.available_width(), name.size().y + 26.0));
            ui.painter().galley(pos2(line.left() + PAD, line.top()), name, TEXT);
            let left = pos2(line.left() + PAD, line.bottom() - 11.0);
            widgets::links(ui, cx, left, width, 14.0, id.with("artistes"), &artist_routes(&track.artists, track.is_episode()));
            let right = line.right() - PAD;
            transport::sleep_button(ui, cx, pos2(right - 84.0, line.top() + 14.0), id.with("minuteur"));
            transport::heart(ui, cx, pos2(right - 49.0, line.top() + 14.0), id.with("coeur"));
            let more =
                IconButton::new(icons::ELLIPSIS, "Options du titre").show(ui, pos2(right - 14.0, line.top() + 14.0), id.with("options"));
            menu(Popup::menu(&more), |ui| track_menu(ui, cx, &track));

            // Pour un épisode, la ligne du dessus nomme déjà le podcast.
            if let Some(album) = track.album.as_ref().filter(|_| !track.is_episode()) {
                let (_, below) = ui.allocate_space(vec2(ui.available_width(), 26.0));
                let route = album.id.clone().map(Route::Album);
                widgets::links(ui, cx, pos2(below.left() + PAD, below.center().y), width, 13.0, id.with("album"), &[(&album.name, route)]);
            }
            if !track.is_episode() {
                self.about_artist(ui, cx, &track, width);
            }
            ui.add_space(PAD);
        });
    }

    fn about_artist(&mut self, ui: &mut Ui, cx: &mut Cx, track: &Track, width: f32) {
        let Some(id) = track.artists.iter().find_map(|artist| artist.id.clone()) else { return };
        if self.artist.as_ref().is_none_or(|(known, _)| *known != id) {
            let wanted = id.clone();
            self.artist = Some((id, cx.core.fetch(|api| async move { api.artist(&wanted).await })));
        }
        let Some(Ok(artist)) = self.artist.as_ref().and_then(|(_, artist)| artist.get()) else { return };
        ui.add_space(6.0);
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 96.0));
        let frame = Rect::from_center_size(rect.center(), vec2(width, 96.0));
        ui.painter().rect_filled(frame, 14, mix(PANEL, GROUND, 0.7));
        let face = Rect::from_center_size(pos2(frame.left() + 46.0, frame.center().y), vec2(64.0, 64.0));
        picture(ui, cx, face, &artist, Size::Medium, 32.0);
        let left = pos2(face.right() + 14.0, frame.center().y - 16.0);
        let room = frame.right() - left.x - 12.0;
        widgets::links(ui, cx, left, room, 15.0, id, &[(&artist.name, Some(card_route(&artist)))]);
        let followed = cx.shelf.find(&artist.uri).is_some();
        let mut below = ui.new_child(UiBuilder::new().max_rect(Rect::from_min_size(left + vec2(0.0, 13.0), vec2(room, 36.0))));
        if button(&mut below, if followed { "Suivi" } else { "Suivre" }, Tone::Quiet).clicked() {
            cx.send(Command::Save { uri: artist.uri.clone(), name: artist.name.clone(), saved: !followed });
        }
    }
}

/// Texte de présentation d'un podcast, d'un livre ou d'une playlist.
pub fn about(ui: &mut Ui, text: &str) {
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(760.0));
        ui.add(Label::new(RichText::new(text).font(body(14.5)).line_height(Some(21.0)).color(SOFT)).wrap());
    });
}

/// « 12 mars · 48 min ».
pub fn facts(parts: &[String]) -> String {
    parts.iter().filter(|part| !part.is_empty()).cloned().collect::<Vec<_>>().join(" · ")
}

pub fn date(text: &str) -> String {
    if text.is_empty() { String::new() } else { format::iso_date(text) }
}
