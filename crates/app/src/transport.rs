//! Commandes de lecture, communes à la barre du bas, au plein écran et au mini-lecteur.

use std::time::{Duration, Instant};

use eframe::egui::{self, Color32, CursorIcon, Popup, Pos2, Rect, Role, Sense, Ui, WidgetInfo, pos2, vec2};
use unisson_core::{Command, RepeatMode, Sleep, SleepIn, State};

use crate::cx::Cx;
use crate::format::duration;
use crate::icons;
use crate::pages::Route;
use crate::pictures::Size;
use crate::theme::{ON_MUSIC, PANEL, PEOPLE, SOFT, TEXT, body, mix, music, quick, strong};
use crate::widgets::{self, IconButton, Slider, menu, menu_item};

const CREW: usize = 5;

/// Ce que montre le grand bouton : le jam l'emporte sur le lecteur, qui le rattrape avec un léger retard.
fn is_playing(state: &State) -> bool {
    match state.social.jam.as_ref().and_then(|jam| jam.playback.as_ref()) {
        Some(playback) if !state.social.detached => !playback.paused,
        _ => !state.player.paused,
    }
}

/// Curseur de position. Il retient ce que tient la souris.
#[derive(Default)]
pub struct Progress {
    held: Option<f32>,
}

impl Progress {
    /// Les deux temps se placent de part et d'autre du curseur, ou dessous avec `below`.
    pub fn show(&mut self, ui: &Ui, cx: &Cx, rect: Rect, below: bool) {
        let id = ui.scope_id().with("position");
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
        .show(ui, rect, id);
        self.held = slid.value.filter(|_| !slid.done);
        if let Some(value) = slid.value.filter(|_| slid.done) {
            cx.send(Command::Seek(total.mul_f32(value)));
        }
        let digits =
            |x: f32, y: f32, align: egui::Align2, time: Duration| ui.painter().text(pos2(x, y), align, duration(time), body(12.5), SOFT);
        if below {
            digits(rect.left(), rect.bottom() + 9.0, egui::Align2::LEFT_CENTER, time);
            Self::end(ui, cx, pos2(rect.right(), rect.bottom() + 9.0), true, total, time);
        } else {
            digits(rect.left() - 10.0, rect.center().y, egui::Align2::RIGHT_CENTER, time);
            Self::end(ui, cx, pos2(rect.right() + 10.0, rect.center().y), false, total, time);
        }
        if !player.paused && !total.is_zero() {
            // Le curseur avance d'un demi-pixel à la fois : fluide, sans redessiner pour rien.
            let step = total.as_secs_f32() / rect.width() / ui.ctx().pixels_per_point() / 2.0;
            ui.ctx().request_repaint_after(Duration::from_secs_f32(step.clamp(1.0 / 30.0, 0.25)));
        }
    }

    /// Durée du titre, ou temps restant : un clic passe de l'un à l'autre.
    fn end(ui: &Ui, cx: &Cx, at: Pos2, to_the_right: bool, total: Duration, time: Duration) {
        let remaining = cx.state.session.preferences.remaining_time;
        let text = if remaining { format!("-{}", duration(total.saturating_sub(time))) } else { duration(total) };
        let galley = ui.painter().layout_no_wrap(text, body(12.5), SOFT);
        let left = if to_the_right { at.x - galley.size().x } else { at.x };
        let rect = Rect::from_min_size(pos2(left, at.y - galley.size().y / 2.0), galley.size());
        let response = ui.interact(rect.expand(3.0), ui.scope_id().with("durée"), Sense::click());
        let label = if remaining { "Montrer la durée" } else { "Montrer le temps restant" };
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        let color = if response.hovered() || response.has_focus() { TEXT } else { SOFT };
        ui.painter().galley_with_override_text_color(rect.min, galley, color);
        if response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(label).clicked() {
            cx.prefer(|preferences| preferences.remaining_time = !remaining);
        }
    }
}

/// Curseur de volume. Il retient le niveau d'avant la coupure du son.
pub struct Volume {
    before_mute: f32,
}

impl Default for Volume {
    fn default() -> Self {
        Self { before_mute: 0.6 }
    }
}

impl Volume {
    pub fn toggle(&mut self, cx: &Cx) {
        let Some(volume) = cx.state.volume() else { return };
        if volume > 0.0 {
            self.before_mute = volume;
        }
        cx.send(Command::Volume(if volume > 0.0 { 0.0 } else { self.before_mute }));
    }

    pub fn show(&mut self, ui: &Ui, cx: &Cx, rect: Rect) {
        let known = cx.state.volume();
        let volume = known.unwrap_or(1.0);
        let icon = match volume {
            0.0 => icons::VOLUME_X,
            low if low < 0.45 => icons::VOLUME_1,
            _ => icons::VOLUME_2,
        };
        let label = if volume > 0.0 { "Couper le son" } else { "Remettre le son" };
        if IconButton::new(icon, label)
            .enabled(known.is_some())
            .show(ui, pos2(rect.left() + 9.0, rect.center().y), ui.scope_id().with("muet"))
            .clicked()
        {
            self.toggle(cx);
        }
        let track = rect.with_min_x(rect.left() + 36.0);
        let slid =
            Slider { label: "Volume", spoken: format!("{:.0} %", volume * 100.0), value: volume, step: 0.05, enabled: known.is_some() }
                .show(ui, track, ui.scope_id().with("volume"));
        if let Some(value) = slid.value {
            cx.send(Command::Volume(value));
        }
        let wheel = ui.input(|input| {
            if input.pointer.hover_pos().is_some_and(|pointer| rect.contains(pointer)) { input.smooth_scroll_delta().y } else { 0.0 }
        });
        if wheel != 0.0 && known.is_some() {
            cx.send(Command::Volume(volume + wheel / 600.0));
        }
    }
}

/// Les membres du jam, assis au bord de la pochette.
pub fn crew(ui: &Ui, cx: &mut Cx, art: Rect) {
    let Some(jam) = cx.state.social.jam.clone() else { return };
    let shown = jam.members.len().min(CREW);
    #[allow(clippy::cast_precision_loss)]
    let width = 34.0 + 25.0 * (shown.saturating_sub(1)) as f32;
    let extra = jam.members.len() - shown;
    let rect = Rect::from_min_size(pos2(art.left() + 10.0, art.bottom() - 17.0), vec2(width + if extra > 0 { 34.0 } else { 0.0 }, 34.0));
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

/// Aléatoire, précédent, lecture, suivant et répétition. `size` est le rayon du grand bouton.
pub fn controls(ui: &Ui, cx: &Cx, center: Pos2, width: f32, size: f32) {
    let state = &cx.state;
    let jam = state.social.jam.as_ref();
    let (free, control) = (jam.is_none(), state.social.may_control());
    let id = ui.scope_id();
    let far = width / 2.0 - 15.0;
    let near = far * 0.52 + size * 0.14;
    let spot = |x: f32| pos2(center.x + x, center.y);

    let smart = state.smart.is_some();
    let shuffled = match (state.player.shuffle, smart) {
        (_, true) => "Arrêter la lecture aléatoire intelligente",
        (true, false) if state.session.preferences.smart_shuffle => "Ajouter des suggestions à la lecture aléatoire",
        (true, false) => "Arrêter la lecture aléatoire",
        (false, false) => "Lecture aléatoire",
    };
    // Un podcast se règle autrement : sa vitesse, et des petits sauts.
    let episode = state.player.track.as_ref().is_some_and(unisson_core::model::Track::is_episode);
    if episode {
        crate::sound::speed_button(ui, cx, spot(-far), id.with("vitesse"), free && state.devices.remote.is_none());
        for (x, text, label, forward) in [(-near, "−15", "Reculer de 15 secondes", false), (near, "+15", "Avancer de 15 secondes", true)]
        {
            if widgets::text_icon(ui, spot(x), id.with(label), text, label, false, control).clicked() {
                let now = state.player.position_at(Instant::now());
                let step = Duration::from_secs(15);
                cx.send(Command::Seek(if forward { now + step } else { now.saturating_sub(step) }));
            }
        }
    } else if IconButton::new(if smart { icons::SPARKLES } else { icons::SHUFFLE }, shuffled)
        .lit(state.player.shuffle || smart, music())
        .enabled(free)
        .show(ui, spot(-far), id.with("aleatoire"))
        .clicked()
    {
        cx.send(Command::Shuffle);
    }
    if !episode
        && IconButton::new(icons::SKIP_BACK_FILLED, "Titre précédent")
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
        .show(ui, spot(if episode { far } else { near }), id.with("suivant"))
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
    if !episode
        && IconButton::new(icon, label)
            .lit(repeat != RepeatMode::Off, music())
            .enabled(free)
            .show(ui, spot(far), id.with("repeter"))
            .clicked()
    {
        cx.send(Command::Repeat);
    }

    let enabled = state.player.track.is_some() || jam.is_some_and(|jam| jam.playback.is_some());
    let playing = is_playing(state);
    let label = if playing { "Pause" } else { "Lecture" };
    let rect = Rect::from_center_size(center, vec2(2.0 * size, 2.0 * size));
    let response = ui.interact(rect, id.with("lecture"), if enabled { Sense::click() } else { Sense::hover() });
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, label));
    let hover = ui.ctx().animate_bool_with_time(id.with("lecture-survol"), response.hovered() && enabled, quick());
    let press = if response.is_pointer_button_down_on() { 0.94 } else { 1.0 };
    let fade = if enabled { 1.0 } else { 0.45 };
    ui.painter().circle_filled(center, (size + hover) * press, mix(music(), Color32::WHITE, 0.25 * hover).gamma_multiply(fade));
    if state.player.starting {
        #[allow(clippy::cast_possible_truncation)]
        let turn = (ui.input(|input| input.time) * 5.0 % std::f64::consts::TAU) as f32;
        let points = (0..=20u8).map(|step| center + 0.45 * size * egui::Vec2::angled(turn + f32::from(step) * 0.22)).collect();
        ui.painter().line(points, egui::Stroke::new(3.0, ON_MUSIC));
        ui.ctx().request_repaint();
    } else {
        widgets::paint_icon(
            ui,
            center,
            if playing { icons::PAUSE_FILLED } else { icons::PLAY_FILLED },
            0.86 * size * press,
            ON_MUSIC.gamma_multiply(fade),
        );
    }
    widgets::focus_ring(ui, &response, rect, 40);
    if enabled && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
        cx.send(Command::Toggle);
    }
}

/// Bouton du minuteur, allumé tant qu'il court.
pub fn sleep_button(ui: &Ui, cx: &mut Cx, center: Pos2, id: egui::Id) {
    let label = match cx.state.sleep {
        None => "Minuteur de veille".to_owned(),
        Some(Sleep::EndOfTrack) => "Pause à la fin du titre".to_owned(),
        Some(Sleep::At(at)) => {
            ui.ctx().request_repaint_after(Duration::from_secs(1));
            format!("Pause dans {}", duration(at.saturating_duration_since(Instant::now())))
        }
    };
    let button = IconButton::new(icons::TIMER, &label).lit(cx.state.sleep.is_some(), music()).show(ui, center, id);
    menu(Popup::menu(&button), |ui| {
        for minutes in [5, 15, 30, 45, 60, 120] {
            let text = if minutes < 60 { format!("{minutes} minutes") } else { format!("{} h", minutes / 60) };
            if menu_item(ui, icons::CLOCK, &text, false) {
                cx.send(Command::Sleep(Some(SleepIn::Minutes(minutes))));
            }
        }
        if menu_item(ui, icons::MUSIC, "Fin du titre", false) {
            cx.send(Command::Sleep(Some(SleepIn::EndOfTrack)));
        }
        if cx.state.sleep.is_some() && menu_item(ui, icons::X, "Arrêter le minuteur", false) {
            cx.send(Command::Sleep(None));
        }
    });
}

/// Cœur du titre en cours, ou marque d'un épisode gardé.
pub fn heart(ui: &Ui, cx: &Cx, center: Pos2, id: egui::Id) {
    // Spotify ne garde pas un fichier de cet ordinateur.
    let Some(track) = cx.state.player.track.as_ref().filter(|track| !track.is_local()) else { return };
    let saved = cx.state.player.saved == Some(true);
    let (icon, label) = match (track.is_episode(), saved) {
        (false, true) => (icons::HEART_FILLED, "Retirer des titres likés"),
        (false, false) => (icons::HEART, "Ajouter aux titres likés"),
        (true, true) => (icons::CIRCLE_CHECK, "Retirer des épisodes gardés"),
        (true, false) => (icons::PLUS, "Garder l'épisode"),
    };
    if IconButton::new(icon, label).lit(saved, music()).show(ui, center, id).clicked() {
        cx.send(Command::Save { uri: track.uri.clone(), name: track.name.clone(), saved: !saved });
    }
}

/// Une teinte qui rejoint doucement celle de la pochette.
pub struct Tint(Color32);

impl Default for Tint {
    fn default() -> Self {
        Self(PANEL)
    }
}

impl Tint {
    pub fn follow(&mut self, ui: &Ui, cx: &mut Cx, behind: Color32, amount: f32) -> Color32 {
        let image = cx.state.player.track.as_ref().and_then(|track| track.image.clone());
        let wanted = image
            .and_then(|url| cx.pictures.get(ui.ctx(), cx.core, &url, Size::Large))
            .map_or(behind, |shown| mix(behind, shown.tone, amount));
        self.toward(ui, wanted)
    }

    pub fn now(&self) -> Color32 {
        self.0
    }

    pub fn toward(&mut self, ui: &Ui, wanted: Color32) -> Color32 {
        if self.0 != wanted {
            let step = if crate::theme::calm() { 1.0 } else { (ui.input(|input| input.stable_dt) * 5.0).min(1.0) };
            let next = mix(self.0, wanted, step);
            // Les entiers finissent par ne plus bouger : on termine d'un coup.
            self.0 = if next == self.0 { wanted } else { next };
            ui.ctx().request_repaint();
        }
        self.0
    }
}
