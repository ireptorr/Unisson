//! Panneau de droite : les amis, la file ou le titre en cours.

use eframe::egui::{
    CornerRadius, CursorIcon, DragAndDrop, Frame, Label, Popup, Rect, RichText, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2,
    vec2,
};
use unisson_core::model::{Card, Track};
use unisson_core::{ArtistMore, Command, Credit, FILES, LIKED, Line, Planned, Remote};

use crate::canvas::Canvas;
use crate::cards::card_route;
use crate::cx::{Ask, Cx};
use crate::dialogs::Dialog;
use crate::format;
use crate::icons;
use crate::pages::{Route, Target, target};
use crate::people::{HEAD, PAD};
use crate::pictures::Size;
use crate::theme::{SOFT, TEXT, WELL, body, mix, music, strong, title};
use crate::tracks::{ROW, Row, artist_routes, hidden, row, track_menu};
use crate::transport::{self, Tint};
use crate::widgets::{self, IconButton, Tone, button, chip, empty, loaded, menu, menu_item};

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

const LINE_HEIGHT: f32 = 56.0;

#[derive(Default)]
struct Queue {
    tracks: Option<(QueueOf, Tracks)>,
    /// Gardée à l'écran pendant que la suivante charge.
    shown: Option<Tracks>,
    history: Option<(QueueOf, Tracks)>,
    past: bool,
}

/// Élément de la file tenu à la souris.
struct Held(u64);

/// Le prochain titre connu de la file d'Unisson.
pub fn next_up(cx: &Cx) -> Option<Track> {
    cx.state.plan.iter().find(|planned| !planned.auto || cx.state.player.context.is_none()).map(|planned| planned.track.clone())
}

/// D'où vient la musique : une station, une playlist, un album…
fn source(cx: &Cx) -> Option<(String, Option<Route>)> {
    if let Some(station) = &cx.state.station {
        return Some((station.clone(), cx.state.dj.is_some().then_some(Route::Dj)));
    }
    let uri = cx.state.player.context.as_ref()?;
    if uri == LIKED {
        return Some(("Titres likés".to_owned(), Some(Route::Liked)));
    }
    if uri == FILES {
        return Some(("Fichiers locaux".to_owned(), Some(Route::Files)));
    }
    let card = cx.shelf.find(uri);
    let route = card.map(card_route).or_else(|| match target(uri)? {
        Target::Page(route) => Some(route),
        Target::Track(_) | Target::Episode(_) => None,
    });
    let name = card.map_or_else(
        || match &route {
            Some(Route::Album(_)) => cx.state.player.track.as_ref()?.album.as_ref().map(|album| album.name.clone()),
            Some(Route::Artist(_)) => Some("Artiste".to_owned()),
            Some(_) => Some("Playlist".to_owned()),
            None => None,
        },
        |card| Some(card.name.clone()),
    );
    Some((name?, route))
}

impl Queue {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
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
                rows(ui, cx, "jam", &tracks, None);
            }
            ui.vertical_centered(|ui| {
                if button(ui, "Voir le jam", Tone::Quiet).clicked() {
                    cx.go(Route::Jam);
                }
            });
            return;
        }
        let playing = cx.state.player.track.clone();
        if let Some(track) = &playing {
            label(ui, "En lecture");
            rows(ui, cx, "en-cours", std::slice::from_ref(track), cx.state.player.context.clone());
        }
        // Un titre masqué ne passera pas : il n'a rien à faire dans la suite.
        let plan: Vec<Planned> = cx.state.plan.iter().filter(|planned| !hidden(cx, &planned.track)).cloned().collect();
        let (auto, chosen): (Vec<&Planned>, Vec<&Planned>) = plan.iter().partition(|planned| planned.auto);
        if !chosen.is_empty() {
            if label_with(ui, "Ajoutés à la file", Some("Tout enlever")) {
                cx.send(Command::ClearQueue);
            }
            planned(ui, cx, "choisis", &chosen);
        }

        if cx.state.driven {
            // Unisson déroule lui-même cette liste : Spotify n'en sait rien.
            if auto.is_empty() && chosen.is_empty() {
                empty(ui, "Rien ensuite", "Ajoute des titres depuis leur menu, avec « Lire ensuite » ou « Ajouter à la file ».");
            } else if !auto.is_empty() {
                match source(cx) {
                    Some((name, route)) => from_line(ui, cx, &name, route.as_ref()),
                    None => label(ui, "Ensuite"),
                }
                planned(ui, cx, "auto", &auto);
            }
            save_queue(ui, cx, &playing, &plan, &[]);
            return ui.add_space(PAD);
        }
        if self.tracks.as_ref().is_none_or(|(known, _)| *known != of) {
            self.tracks = Some((of, cx.core.fetch(|api| async move { api.queue().await })));
        }
        if let Some((_, tracks)) = &self.tracks
            && (self.shown.is_none() || tracks.get().is_some())
        {
            self.shown = Some(tracks.clone());
        }
        let Some(shown) = &self.shown else { return };
        let from = source(cx);
        let mut spotify = Vec::new();
        let mut nothing = chosen.is_empty() && auto.is_empty();
        let retry = loaded(ui, shown, |ui, tracks| {
            // Spotify répète le titre en cours quand rien ne le suit, et connaît déjà ce qu'Unisson vient de lui confier.
            let sent = chosen.iter().filter(|planned| planned.sent).count();
            let current = playing.as_ref().map(|track| track.uri.as_str());
            let rest: Vec<Track> = tracks.iter().skip(sent).skip_while(|track| Some(track.uri.as_str()) == current).cloned().collect();
            if rest.is_empty() || (!auto.is_empty() && cx.state.player.context.is_none()) {
                return;
            }
            nothing = false;
            match &from {
                Some((name, route)) => from_line(ui, cx, name, route.as_ref()),
                None => label(ui, "Ensuite"),
            }
            rows(ui, cx, "file", &rest, cx.state.player.context.clone());
            spotify = rest;
        });
        if retry {
            self.tracks = None;
            self.shown = None;
        }
        if !auto.is_empty() {
            label(
                ui,
                if cx.state.dj.is_some() {
                    "La suite du DJ"
                } else if cx.state.station.is_some() {
                    "La suite de la radio"
                } else {
                    "Lecture automatique"
                },
            );
            planned(ui, cx, "auto", &auto);
        }
        if nothing && self.shown.as_ref().is_some_and(|shown| matches!(shown.get(), Some(Ok(_)))) {
            empty(ui, "Rien ensuite", "Ajoute des titres depuis leur menu, avec « Lire ensuite » ou « Ajouter à la file ».");
        }
        save_queue(ui, cx, &playing, &plan, &spotify);
        ui.add_space(PAD);
    }

    fn history(&mut self, ui: &mut Ui, cx: &mut Cx, of: QueueOf) {
        if self.history.as_ref().is_none_or(|(known, _)| *known != of) {
            self.history = Some((of, cx.core.fetch(|api| async move { api.history().await })));
        }
        let Some((_, tracks)) = &self.history else { return };
        let retry = loaded(ui, tracks, |ui, tracks| rows(ui, cx, "écoutés", tracks, None));
        if retry {
            self.history = None;
        }
    }
}

/// Garde la file comme playlist : le titre en cours, puis tout ce qui suit.
fn save_queue(ui: &mut Ui, cx: &mut Cx, playing: &Option<Track>, plan: &[Planned], spotify: &[Track]) {
    let (auto, chosen): (Vec<&Planned>, Vec<&Planned>) = plan.iter().partition(|planned| planned.auto);
    let tracks = |list: &[&Planned]| list.iter().map(|planned| planned.track.clone()).collect::<Vec<_>>();
    let all = playing.iter().cloned().chain(tracks(&chosen)).chain(spotify.iter().cloned()).chain(tracks(&auto));
    let all: Vec<Track> = all.filter(|track| !track.is_local() && !track.is_episode()).collect();
    if all.len() < 2 {
        return;
    }
    ui.add_space(10.0);
    ui.vertical_centered(|ui| {
        if button(ui, "Garder la file dans une playlist", Tone::Quiet).clicked() {
            let dialog = Dialog::pick_playlist(cx, all.into());
            cx.open(dialog);
        }
    });
}

fn label(ui: &mut Ui, text: &str) {
    label_with(ui, text, None);
}

/// Titre d'un groupe, avec une action à droite. Vrai si l'on a cliqué dessus.
fn label_with(ui: &mut Ui, text: &str, action: Option<&str>) -> bool {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 34.0));
    let y = rect.center().y + 2.0;
    ui.interact(rect, id, Sense::hover()).widget_info(|| WidgetInfo::labeled(Role::Heading, true, text));
    widgets::paint_line(ui, pos2(rect.left() + 10.0, y), text, strong(14.0), TEXT, rect.width() - 110.0);
    let Some(action) = action else { return false };
    let galley = ui.painter().layout_no_wrap(action.to_owned(), strong(12.5), SOFT);
    let place = Rect::from_min_size(pos2(rect.right() - 10.0 - galley.size().x, y - 10.0), vec2(galley.size().x, 20.0));
    let response = ui.interact(place, id.with(action), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, action));
    let color = if response.hovered() || response.has_focus() { TEXT } else { SOFT };
    ui.painter().galley_with_override_text_color(pos2(place.left(), y - galley.size().y / 2.0), galley, color);
    response.clicked()
}

/// « Ensuite, de Route de nuit », où le nom mène à la page.
fn from_line(ui: &mut Ui, cx: &mut Cx, name: &str, route: Option<&Route>) {
    let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 34.0));
    let y = rect.center().y + 2.0;
    let used = widgets::paint_line(ui, pos2(rect.left() + 10.0, y), "Ensuite, de ", strong(14.0), TEXT, 120.0);
    let left = pos2(rect.left() + 13.0 + used, y);
    widgets::links(ui, cx, left, rect.right() - left.x - 8.0, 14.0, id, &[(name, route.cloned())]);
}

/// `context` : la liste d'où viennent ces titres, qui continue après eux.
fn rows(ui: &mut Ui, cx: &mut Cx, salt: &str, tracks: &[Track], context: Option<String>) {
    let id = ui.scope_id().with(salt);
    widgets::visible_rows(ui, tracks.len(), ROW, |ui, index, rect| {
        let track = &tracks[index];
        if row(ui, cx, rect, id.with(index), &Row { track, number: None, note: None, entry: None, place: index, beside: false }) {
            // Sauter dans la file la rejoue à partir d'ici : l'API ne sait pas y avancer.
            cx.send(Command::Play { tracks: tracks.into(), start: index, context: context.clone() });
        }
    });
}

/// Titres de la file d'Unisson : ils se déplacent, se retirent et se lancent.
fn planned(ui: &mut Ui, cx: &mut Cx, salt: &str, list: &[&Planned]) {
    let base = ui.scope_id().with(salt);
    let top = ui.cursor().top();
    let area = ui.available_rect_before_wrap();
    widgets::visible_rows(ui, list.len(), LINE_HEIGHT, |ui, index, rect| {
        let planned = list[index];
        let track = &planned.track;
        let id = base.with(planned.id);
        let open = ui.interact(rect, id, Sense::click_and_drag());
        let hovered = open.contains_pointer();
        if hovered {
            ui.painter().rect_filled(rect, 8, eframe::egui::Color32::from_white_alpha(14));
        }
        let y = rect.center().y;
        let art = Rect::from_center_size(pos2(rect.left() + 30.0, y), vec2(40.0, 40.0));
        let play = ui.interact(art, id.with("lire"), Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        play.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("Lire {}", track.name)));
        widgets::cover(ui, cx, art, track.image.as_deref(), Size::Small, 6.0);
        if hovered || play.has_focus() {
            ui.painter().rect_filled(art, 6, eframe::egui::Color32::from_black_alpha(140));
            widgets::paint_icon(ui, art.center(), icons::PLAY_FILLED, 17.0, TEXT);
        }
        let left = art.right() + 12.0;
        let width = rect.right() - left - if hovered { 78.0 } else { 14.0 };
        let suggested = cx.state.smart.as_ref().is_some_and(|smart| smart.contains(&track.uri));
        let shift = if suggested { 20.0 } else { 0.0 };
        if suggested {
            // Glissé là par la lecture aléatoire intelligente.
            widgets::paint_icon(ui, pos2(left + 7.0, y - 9.5), icons::SPARKLES, 13.0, music());
        }
        widgets::paint_line(ui, pos2(left + shift, y - 9.5), &track.name, strong(14.5), TEXT, width - shift);
        widgets::links(ui, cx, pos2(left, y + 10.5), width, 13.0, id.with("artistes"), &artist_routes(&track.artists, track.is_episode()));
        let remove = pos2(rect.right() - 24.0, y);
        let gone = format!("Enlever {} de la file", track.name);
        if hovered {
            widgets::paint_icon(ui, pos2(rect.right() - 54.0, y), icons::GRIP_VERTICAL, 16.0, SOFT);
        }
        if (hovered || ui.memory(|memory| memory.has_focus(id.with("enlever"))))
            && IconButton::new(icons::X, &gone).size(16.0).show(ui, remove, id.with("enlever")).clicked()
        {
            cx.send(Command::Unqueue(planned.id));
        }
        if open.drag_started() {
            DragAndDrop::set_payload(ui.ctx(), Held(planned.id));
        }
        menu(Popup::context_menu(&open), |ui| {
            if menu_item(ui, icons::X, "Enlever de la file", false) {
                cx.send(Command::Unqueue(planned.id));
            }
            widgets::menu_separator(ui);
            track_menu(ui, cx, track);
        });
        if play.clicked() || open.double_clicked() {
            cx.send(Command::JumpTo(planned.id));
        }
    });
    #[allow(clippy::cast_precision_loss)]
    let area = Rect::from_min_size(pos2(area.left(), top), vec2(area.width(), LINE_HEIGHT * list.len() as f32));
    drop_planned(ui, cx, area, list);
}

/// Montre où tombera le titre tenu, puis l'y range.
fn drop_planned(ui: &Ui, cx: &Cx, area: Rect, list: &[&Planned]) {
    let Some(held) = DragAndDrop::payload::<Held>(ui.ctx()) else { return };
    let Some(pointer) = ui.input(|input| input.pointer.interact_pos()).filter(|pointer| area.expand(12.0).contains(*pointer)) else {
        return;
    };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let before = (((pointer.y - area.top()) / LINE_HEIGHT).round().max(0.0) as usize).min(list.len());
    #[allow(clippy::cast_precision_loss)]
    let y = area.top() + LINE_HEIGHT * before as f32;
    ui.painter().hline(area.x_range(), y, eframe::egui::Stroke::new(2.0, music()));
    if ui.input(|input| input.pointer.any_released()) {
        DragAndDrop::clear_payload(ui.ctx());
        cx.send(Command::MoveInQueue { id: held.0, before: list.get(before).map(|planned| planned.id) });
    }
}

// --- Titre en cours ------------------------------------------------------------

/// Tout ce qui entoure un titre, demandé quand il change et que le panneau est ouvert.
struct Around {
    uri: String,
    artist: Option<(Remote<Card>, Remote<ArtistMore>)>,
    credits: Remote<Vec<Credit>>,
    lyrics: Remote<Vec<Line>>,
}

#[derive(Default)]
struct Playing {
    canvas: Canvas,
    tint: Tint,
    around: Option<Around>,
}

impl Playing {
    fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        let panel = cx.look.panel;
        let tone = self.tint.follow(ui, cx, panel, 0.42);
        let end = area.top() + area.height() * 0.62;
        ui.painter().add(eframe::egui::Shape::gradient_rect(area.with_max_y(end), eframe::egui::Direction::TopDown, [tone, panel]));
        let from = source(cx).map(|(name, _)| name);
        head(ui, cx, from.as_deref().unwrap_or("Lecture en cours"), Side::Playing);
        let Some(track) = cx.state.player.track.clone() else {
            return empty(ui, "Rien en lecture", "Choisis un titre pour commencer.");
        };
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            let width = ui.available_width() - 2.0 * PAD;
            let moving = self.canvas.ready(cx);
            let height = if moving { (width * 16.0 / 9.0).min(area.height() * 0.68).max(width) } else { width };
            let (id, rect) = ui.allocate_space(vec2(ui.available_width(), height));
            let art = Rect::from_center_size(rect.center(), vec2(width, height));
            let shadow = eframe::egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: eframe::egui::Color32::from_black_alpha(110) };
            ui.painter().add(shadow.as_shape(art, 12));
            widgets::cover(ui, cx, art, track.image.as_deref(), Size::Large, 12.0);
            if moving {
                self.canvas.paint(ui, cx, art, 12.0);
            }
            transport::crew(ui, cx, art);
            ui.add_space(if cx.state.social.jam.is_some() { 26.0 } else { 14.0 });

            let name = widgets::rows(ui, &track.name, title(22.0), TEXT, width - 112.0, 3);
            let (_, line) = ui.allocate_space(vec2(ui.available_width(), name.size().y + 26.0));
            ui.painter().galley(pos2(line.left() + PAD, line.top()), name, TEXT);
            let left = pos2(line.left() + PAD, line.bottom() - 11.0);
            widgets::links(ui, cx, left, width, 14.5, id.with("artistes"), &artist_routes(&track.artists, track.is_episode()));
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
            ui.add_space(8.0);
            if !track.is_episode() {
                self.around(ui, cx, &track);
            }
            if let Some(next) = next_up(cx) {
                next_card(ui, cx, &next);
            }
            ui.add_space(PAD);
        });
    }

    fn around(&mut self, ui: &mut Ui, cx: &mut Cx, track: &Track) {
        if self.around.as_ref().is_none_or(|around| around.uri != track.uri) {
            let artist = track.artists.iter().find_map(|artist| artist.id.clone()).map(|id| {
                let more = id.clone();
                (
                    cx.core.fetch(|api| async move { api.artist(&id).await }),
                    cx.core.discover(|discover| async move { discover.artist(&more).await }),
                )
            });
            let wanted = track.clone();
            self.around = Some(Around {
                uri: track.uri.clone(),
                artist,
                credits: cx.core.discover(|discover| async move { discover.credits(&wanted).await }),
                lyrics: cx.core.lyrics(crate::pages::wanted(track)),
            });
        }
        let Some(around) = &self.around else { return };
        if let Some(Ok(lines)) = around.lyrics.get()
            && !lines.is_empty()
        {
            lyrics_card(ui, cx, &lines, self.tint.now());
        }
        if let Some((artist, more)) = &around.artist
            && let Some(Ok(artist)) = artist.get()
        {
            let more = more.get().and_then(Result::ok);
            artist_card(ui, cx, &artist, more.as_deref());
        }
        if let Some(Ok(credits)) = around.credits.get()
            && !credits.is_empty()
        {
            credits_card(ui, cx, track, &credits);
        }
    }
}

/// Encart du panneau. Rend sa zone intérieure à `content`.
fn card(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    framed(ui, CornerRadius::same(12), content);
}

fn framed(ui: &mut Ui, corners: CornerRadius, content: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.add_space(PAD);
        let width = ui.available_width() - PAD;
        Frame::NONE.fill(WELL).corner_radius(corners).inner_margin(16).show(ui, |ui| {
            ui.set_width(width - 32.0);
            ui.vertical(content);
        });
    });
    ui.add_space(10.0);
}

/// Les trois lignes chantées en ce moment, dans la couleur de la pochette.
fn lyrics_card(ui: &mut Ui, cx: &mut Cx, lines: &[Line], tone: eframe::egui::Color32) {
    let position = cx.state.player.position_at(std::time::Instant::now());
    let timed = lines[0].at_ms.is_some();
    let starts = |line: &Line| std::time::Duration::from_millis(line.at_ms.unwrap_or(0));
    let active = if timed { lines.iter().rposition(|line| starts(line) <= position).unwrap_or(0) } else { 0 };
    if timed
        && !cx.state.player.paused
        && let Some(next) = lines.get(active + 1)
    {
        ui.ctx().request_repaint_after(starts(next).saturating_sub(position).max(std::time::Duration::from_millis(50)));
    }
    let (id, space) = ui.allocate_space(vec2(ui.available_width(), 168.0));
    let rect = space.shrink2(vec2(PAD, 0.0)).with_max_y(space.bottom() - 10.0);
    let open = ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Voir les paroles"));
    let fill = mix(tone, crate::theme::music(), 0.16);
    ui.painter().rect_filled(rect, 12, mix(fill, TEXT, if open.hovered() { 0.06 } else { 0.0 }));
    widgets::focus_ring(ui, &open, rect, 12);
    widgets::paint_line(ui, rect.min + vec2(16.0, 21.0), "Paroles", strong(13.5), TEXT, 120.0);
    widgets::paint_icon(ui, pos2(rect.right() - 20.0, rect.top() + 21.0), icons::MAXIMIZE, 14.0, TEXT);
    let mut y = rect.top() + 42.0;
    for (index, line) in lines.iter().enumerate().skip(active).filter(|(_, line)| !line.text.is_empty()).take(3) {
        let color = if index == active || !timed { TEXT } else { TEXT.gamma_multiply(0.55) };
        let galley = widgets::rows(ui, &line.text, title(17.0), color, rect.width() - 32.0, 2);
        if y + galley.size().y > rect.bottom() - 8.0 {
            break;
        }
        let height = galley.size().y;
        ui.painter().galley(pos2(rect.left() + 16.0, y), galley, color);
        y += height + 7.0;
    }
    if open.clicked() {
        cx.go(Route::Lyrics);
    }
}

fn artist_card(ui: &mut Ui, cx: &mut Cx, artist: &Card, more: Option<&ArtistMore>) {
    let (id, space) = ui.allocate_space(vec2(ui.available_width(), 178.0));
    let photo = space.shrink2(vec2(PAD, 0.0));
    let open = ui.interact(photo, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
    open.widget_info(|| WidgetInfo::labeled(Role::Button, true, format!("À propos de {}", artist.name)));
    let image = more.and_then(|more| more.banner.as_deref()).or(artist.image.as_deref());
    widgets::banner(ui, cx, photo, image, CornerRadius { nw: 12, ne: 12, sw: 0, se: 0 });
    let shade = Rect::from_min_max(pos2(photo.left(), photo.bottom() - 100.0), photo.max);
    let dark = [eframe::egui::Color32::TRANSPARENT, eframe::egui::Color32::from_black_alpha(190)];
    ui.painter().add(eframe::egui::Shape::gradient_rect(shade, eframe::egui::Direction::TopDown, dark));
    widgets::paint_line(ui, photo.min + vec2(16.0, 21.0), "À propos de l'artiste", strong(13.5), TEXT, photo.width() - 32.0);
    let y = photo.bottom() - 26.0;
    widgets::paint_line(ui, pos2(photo.left() + 16.0, y), &artist.name, title(21.0), TEXT, photo.width() - 32.0);
    if open.clicked() {
        cx.go(card_route(artist));
    }
    // La photo et le texte ne font qu'un encart.
    ui.add_space(-ui.spacing().item_spacing.y);
    framed(ui, CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, |ui| {
        if let Some(more) = more {
            let numbers: Vec<String> = [
                more.listeners.map(|many| format!("{} auditeurs par mois", format::big(many))),
                more.followers.filter(|_| more.listeners.is_none()).map(|many| format!("{} abonnés", format::big(many))),
            ]
            .into_iter()
            .flatten()
            .collect();
            if !numbers.is_empty() {
                ui.label(RichText::new(numbers.join(" · ")).font(strong(13.5)));
                ui.add_space(4.0);
            }
            if !more.about.is_empty() {
                let words = widgets::rows(ui, &more.about, body(13.5), SOFT, ui.available_width(), 4);
                ui.add(Label::new(words));
                ui.add_space(6.0);
            }
        }
        let followed = cx.shelf.find(&artist.uri).is_some();
        if button(ui, if followed { "Ne plus suivre" } else { "Suivre" }, Tone::Quiet).clicked() {
            cx.send(Command::Save { uri: artist.uri.clone(), name: artist.name.clone(), saved: !followed });
        }
    });
}

fn credits_card(ui: &mut Ui, cx: &mut Cx, track: &Track, credits: &[Credit]) {
    card(ui, |ui| {
        ui.label(RichText::new("Crédits").font(strong(14.0)));
        ui.add_space(4.0);
        for credit in credits.iter().take(4) {
            let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 40.0));
            let names: Vec<_> = credit.people.iter().map(|one| (one.name.as_str(), one.id.clone().map(Route::Artist))).collect();
            widgets::links(ui, cx, pos2(rect.left(), rect.top() + 11.0), rect.width(), 14.0, id, &names);
            widgets::paint_line(ui, pos2(rect.left(), rect.top() + 29.0), &credit.role, body(12.5), SOFT, rect.width());
        }
        if button(ui, "Tous les crédits", Tone::Quiet).clicked() {
            let dialog = Dialog::credits(cx, track);
            cx.open(dialog);
        }
    });
}

fn next_card(ui: &mut Ui, cx: &mut Cx, next: &Track) {
    card(ui, |ui| {
        if label_with(ui, "Ensuite", Some("Ouvrir la file")) {
            cx.asks.push(Ask::Side(Side::Queue));
        }
        let (id, rect) = ui.allocate_space(vec2(ui.available_width(), 48.0));
        let art = Rect::from_center_size(pos2(rect.left() + 20.0, rect.center().y), vec2(40.0, 40.0));
        widgets::cover(ui, cx, art, next.image.as_deref(), Size::Small, 6.0);
        let (left, room) = (art.right() + 12.0, rect.right() - art.right() - 16.0);
        widgets::paint_line(ui, pos2(left, rect.center().y - 9.5), &next.name, strong(14.0), TEXT, room);
        let artists = artist_routes(&next.artists, next.is_episode());
        widgets::links(ui, cx, pos2(left, rect.center().y + 10.0), room, 13.0, id, &artists);
    });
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
