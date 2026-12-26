//! Colonne de gauche : ce qui joue, et de quoi le commander.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CursorIcon, Popup, Rect, Role, Sense, Shape, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{Command, PlayerStatus, RepeatMode, State};

use crate::cx::Cx;
use crate::format::duration;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{MUSIC, ON_MUSIC, PANEL, PEOPLE, QUICK, SOFT, TEXT, body, mix, strong, title};
use crate::tracks::{artist_routes, track_menu};
use crate::widgets::{self, IconButton, Slider, Tone, button, paint_line};

const PAD: f32 = 20.0;
/// Hauteur de tout ce qui n'est pas la pochette.
const BELOW: f32 = 322.0;
const CREW: usize = 5;

pub struct Deck {
    /// Position tenue par le curseur, tant qu'il n'est pas relâché.
    held: Option<f32>,
    volume_before_mute: f32,
    tone: Color32,
}

impl Default for Deck {
    fn default() -> Self {
        Self { held: None, volume_before_mute: 0.6, tone: PANEL }
    }
}

/// Ce que montre le grand bouton : le jam l'emporte sur le lecteur, qui le rattrape avec un léger retard.
fn is_playing(state: &State) -> bool {
    match state.social.jam.as_ref().and_then(|jam| jam.playback.as_ref()) {
        Some(playback) if !state.social.detached => !playback.paused,
        _ => !state.player.paused,
    }
}

impl Deck {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        let state = std::sync::Arc::clone(&cx.state);
        let player = &state.player;
        let image = player.track.as_ref().and_then(|track| track.image.clone());
        self.paint_background(ui, cx, image.as_deref());

        let width = area.width() - 2.0 * PAD;
        let side = width.min((area.height() - BELOW).max(120.0));
        let art = Rect::from_center_size(pos2(area.center().x, area.top() + PAD + side / 2.0), vec2(side, side));
        let shadow = egui::Shadow { offset: [0, 10], blur: 34, spread: 0, color: Color32::from_black_alpha(90) };
        ui.painter().add(shadow.as_shape(art, 16));
        widgets::cover(ui, cx, art, image.as_deref(), Size::Large, 16.0);
        crew(ui, cx, art);

        let left = area.left() + PAD;
        let right = area.right() - PAD;
        let mut top = art.bottom() + 30.0;

        // Titre, artistes, cœur et menu.
        let text_width = width - if player.track.is_some() { 74.0 } else { 0.0 };
        let name = player.track.as_ref().map_or("Rien en lecture", |track| &track.name);
        let galley = widgets::rows(ui, name, title(20.0), TEXT, text_width, 2);
        let bottom = top + galley.size().y;
        ui.painter().galley(pos2(left, top), galley, TEXT);
        if let Some(track) = &player.track {
            widgets::links(
                ui,
                cx,
                pos2(left, bottom + 13.0),
                text_width,
                14.0,
                ui.scope_id().with("artistes"),
                &artist_routes(&track.artists),
            );
            let saved = player.saved == Some(true);
            let heart = if saved { icons::HEART_FILLED } else { icons::HEART };
            let label = if saved { "Retirer des titres likés" } else { "Ajouter aux titres likés" };
            if IconButton::new(heart, label)
                .lit(saved, MUSIC)
                .show(ui, pos2(right - 52.0, top + 14.0), ui.scope_id().with("coeur"))
                .clicked()
            {
                cx.send(Command::Save { uri: track.uri.clone(), name: track.name.clone(), saved: !saved });
            }
            let more = IconButton::new(icons::ELLIPSIS, "Options du titre").show(
                ui,
                pos2(right - 14.0, top + 14.0),
                ui.scope_id().with("options"),
            );
            widgets::menu(Popup::menu(&more), |ui| track_menu(ui, cx, track));
        } else {
            paint_line(ui, pos2(left, bottom + 13.0), "Choisis un titre pour commencer.", body(14.0), SOFT, width);
        }
        top = bottom + 38.0;

        self.progress(ui, cx, Rect::from_min_size(pos2(left, top), vec2(width, 20.0)));
        controls(ui, cx, pos2(area.center().x, top + 72.0), width);
        self.volume(ui, cx, Rect::from_min_size(pos2(left, top + 114.0), vec2(width, 34.0)));
        notes(ui, cx, Rect::from_min_max(pos2(left, top + 158.0), pos2(right, area.bottom())));
    }

    /// Le fond prend doucement la couleur de la pochette.
    fn paint_background(&mut self, ui: &Ui, cx: &mut Cx, image: Option<&str>) {
        let wanted =
            image.and_then(|url| cx.pictures.get(ui.ctx(), cx.core, url, Size::Large)).map_or(PANEL, |shown| mix(PANEL, shown.tone, 0.3));
        if self.tone != wanted {
            let step = (ui.input(|input| input.stable_dt) * 5.0).min(1.0);
            let next = mix(self.tone, wanted, step);
            // Les entiers finissent par ne plus bouger : on termine d'un coup.
            self.tone = if next == self.tone { wanted } else { next };
            ui.ctx().request_repaint();
        }
        let area = ui.max_rect();
        let end = area.top() + area.height() * 0.72;
        ui.painter().rect_filled(area, 0, PANEL);
        ui.painter().add(Shape::gradient_rect(area.with_max_y(end), egui::Direction::TopDown, [self.tone, PANEL]));
    }

    fn progress(&mut self, ui: &Ui, cx: &Cx, rect: Rect) {
        let player = &cx.state.player;
        let total = player.duration;
        let position = player.position_at(Instant::now());
        let share = if total.is_zero() { 0.0 } else { position.as_secs_f32() / total.as_secs_f32() };
        let shown = self.held.unwrap_or(share);
        let time = total.mul_f32(shown.clamp(0.0, 1.0));
        let slid = Slider {
            label: "Position dans le titre",
            spoken: format!("{} sur {}", duration(time), duration(total)),
            value: shown,
            step: if total.is_zero() { 0.0 } else { 5.0 / total.as_secs_f32() },
            enabled: player.track.is_some() && cx.state.social.may_control(),
        }
        .show(ui, rect, ui.scope_id().with("position"));
        self.held = slid.value.filter(|_| !slid.done);
        if let Some(value) = slid.value.filter(|_| slid.done) {
            cx.send(Command::Seek(total.mul_f32(value)));
        }
        let y = rect.bottom() + 9.0;
        let digits = |x: f32, align: egui::Align2, text: String| ui.painter().text(pos2(x, y), align, text, body(12.5), SOFT);
        digits(rect.left(), egui::Align2::LEFT_CENTER, duration(time));
        digits(rect.right(), egui::Align2::RIGHT_CENTER, duration(total));
        if !player.paused && !total.is_zero() {
            // Le curseur avance d'un demi-pixel à la fois : fluide, sans redessiner pour rien.
            let step = total.as_secs_f32() / rect.width() / ui.ctx().pixels_per_point() / 2.0;
            ui.ctx().request_repaint_after(Duration::from_secs_f32(step.clamp(1.0 / 30.0, 0.25)));
        }
    }

    fn volume(&mut self, ui: &Ui, cx: &Cx, rect: Rect) {
        let volume = cx.state.player.volume;
        let icon = match volume {
            0.0 => icons::VOLUME_X,
            low if low < 0.45 => icons::VOLUME_1,
            _ => icons::VOLUME_2,
        };
        let label = if volume > 0.0 { "Couper le son" } else { "Remettre le son" };
        if IconButton::new(icon, label).show(ui, pos2(rect.left() + 9.0, rect.center().y), ui.scope_id().with("muet")).clicked() {
            if volume > 0.0 {
                self.volume_before_mute = volume;
            }
            cx.send(Command::Volume(if volume > 0.0 { 0.0 } else { self.volume_before_mute }));
        }
        let track = rect.with_min_x(rect.left() + 36.0);
        let slid = Slider { label: "Volume", spoken: format!("{:.0} %", volume * 100.0), value: volume, step: 0.05, enabled: true }.show(
            ui,
            track,
            ui.scope_id().with("volume"),
        );
        if let Some(value) = slid.value {
            cx.send(Command::Volume(value));
        }
        let wheel = ui.input(|input| {
            if input.pointer.hover_pos().is_some_and(|pointer| rect.contains(pointer)) { input.smooth_scroll_delta().y } else { 0.0 }
        });
        if wheel != 0.0 {
            cx.send(Command::Volume(volume + wheel / 600.0));
        }
    }
}

/// Les membres du jam, assis au bord de la pochette.
fn crew(ui: &Ui, cx: &mut Cx, art: Rect) {
    let Some(jam) = cx.state.social.jam.clone() else { return };
    let shown = jam.members.len().min(CREW);
    #[allow(clippy::cast_precision_loss)]
    let width = 34.0 + 25.0 * (shown.saturating_sub(1)) as f32;
    let extra = jam.members.len() - shown;
    let rect = Rect::from_min_size(pos2(art.left() + 12.0, art.bottom() - 17.0), vec2(width + if extra > 0 { 34.0 } else { 0.0 }, 34.0));
    let response = ui.interact(rect, ui.scope_id().with("equipe"), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Voir le jam"));
    for (index, member) in jam.members.iter().take(shown).enumerate() {
        #[allow(clippy::cast_precision_loss)]
        let center = pos2(rect.left() + 17.0 + 25.0 * index as f32, rect.center().y);
        let grown = ui.ctx().animate_bool_with_time(ui.scope_id().with(("membre", &member.id)), true, 0.25);
        ui.painter().circle_filled(center, 19.5 * grown, PANEL);
        ui.painter().circle_filled(center, 17.0 * grown, PEOPLE);
        widgets::avatar(ui, cx, center, 30.0 * grown, member, false, PANEL);
    }
    if extra > 0 {
        ui.painter().text(
            pos2(rect.left() + width + 8.0, rect.center().y + 9.0),
            egui::Align2::LEFT_CENTER,
            format!("+{extra}"),
            strong(13.0),
            TEXT,
        );
    }
    widgets::focus_ring(ui, &response, rect, 17);
    if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text("Voir le jam").clicked() {
        cx.go(Route::Jam);
    }
}

fn controls(ui: &Ui, cx: &Cx, center: egui::Pos2, width: f32) {
    let state = &cx.state;
    let jam = state.social.jam.as_ref();
    let (free, control) = (jam.is_none(), state.social.may_control());
    let id = ui.scope_id();
    let far = width / 2.0 - 15.0;
    let near = far * 0.52 + 4.0;
    let spot = |x: f32| pos2(center.x + x, center.y);

    if IconButton::new(icons::SHUFFLE, "Lecture aléatoire")
        .lit(state.player.shuffle, MUSIC)
        .enabled(free)
        .show(ui, spot(-far), id.with("aleatoire"))
        .clicked()
    {
        cx.send(Command::Shuffle);
    }
    if IconButton::new(icons::SKIP_BACK_FILLED, "Titre précédent")
        .size(21.0)
        .lit(control, TEXT)
        .enabled(control)
        .show(ui, spot(-near), id.with("precedent"))
        .clicked()
    {
        cx.send(Command::Previous);
    }
    if IconButton::new(icons::SKIP_FORWARD_FILLED, "Titre suivant")
        .size(21.0)
        .lit(control, TEXT)
        .enabled(control)
        .show(ui, spot(near), id.with("suivant"))
        .clicked()
    {
        cx.send(Command::Next);
    }
    let repeat = state.player.repeat;
    let (icon, label) = match repeat {
        RepeatMode::Off => (icons::REPEAT, "Répéter"),
        RepeatMode::Context => (icons::REPEAT, "Répéter le titre"),
        RepeatMode::Track => (icons::REPEAT_1, "Ne plus répéter"),
    };
    if IconButton::new(icon, label).lit(repeat != RepeatMode::Off, MUSIC).enabled(free).show(ui, spot(far), id.with("repeter")).clicked() {
        cx.send(Command::Repeat);
    }

    let enabled = state.player.track.is_some() || jam.is_some_and(|jam| jam.playback.is_some());
    let playing = is_playing(state);
    let label = if playing { "Pause" } else { "Lecture" };
    let rect = Rect::from_center_size(center, vec2(58.0, 58.0));
    let response = ui.interact(rect, id.with("lecture"), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let hover = ui.ctx().animate_bool_with_time(id.with("lecture-survol"), response.hovered() && enabled, QUICK);
    let press = if response.is_pointer_button_down_on() { 0.94 } else { 1.0 };
    let fade = if enabled { 1.0 } else { 0.45 };
    ui.painter().circle_filled(center, (29.0 + hover) * press, mix(MUSIC, Color32::WHITE, 0.25 * hover).gamma_multiply(fade));
    if state.player.starting {
        #[allow(clippy::cast_possible_truncation)]
        let turn = (ui.input(|input| input.time) * 5.0 % std::f64::consts::TAU) as f32;
        let points = (0..=20u8).map(|step| center + 13.0 * egui::Vec2::angled(turn + f32::from(step) * 0.22)).collect();
        ui.painter().line(points, egui::Stroke::new(3.0, ON_MUSIC));
        ui.ctx().request_repaint();
    } else {
        widgets::paint_icon(
            ui,
            center,
            if playing { icons::PAUSE_FILLED } else { icons::PLAY_FILLED },
            25.0 * press,
            ON_MUSIC.gamma_multiply(fade),
        );
    }
    widgets::focus_ring(ui, &response, rect, 29);
    if enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        cx.send(Command::Toggle);
    }
}

fn notes(ui: &mut Ui, cx: &Cx, rect: Rect) {
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(rect));
    let note = |ui: &mut Ui, text: &str| {
        ui.add(egui::Label::new(egui::RichText::new(text).font(body(13.0)).color(SOFT)).wrap());
    };
    if cx.state.social.detached {
        note(&mut ui, "En pause pour toi seulement. Lecture te ramène dans le jam.");
    }
    match &cx.state.player.status {
        PlayerStatus::Lost => note(&mut ui, "Le lecteur a perdu Spotify, il se reconnecte."),
        PlayerStatus::Failed(problem) => {
            note(&mut ui, problem);
            if button(&mut ui, "Réessayer", Tone::Quiet).clicked() {
                cx.send(Command::RetryPlayer);
            }
        }
        PlayerStatus::Loading | PlayerStatus::Ready => {}
    }
}
