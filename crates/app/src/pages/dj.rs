//! Le DJ de Spotify : il choisit la musique, et dit pourquoi.

use eframe::egui::{Direction, Label, Rect, RichText, Shape, Ui, pos2, vec2};
use unisson_core::Command;

use super::concerts::connected;
use super::home::connect_for;
use crate::cx::{Ask, Cx};
use crate::icons;
use crate::side::Side;
use crate::theme::{SOFT, TEXT, body, mix, music, strong, title};
use crate::widgets::{self, Tone, button, button_enabled, checkbox, soft};

/// Rayon du disque qui bat au milieu.
const DISC: f32 = 74.0;

pub fn ui(ui: &mut Ui, cx: &mut Cx) {
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), 250.0));
    let clip = ui.clip_rect();
    let light = Rect::from_min_max(pos2(clip.left(), rect.top() - 12.0), pos2(clip.right(), rect.bottom() + 90.0));
    let panel = cx.look.panel;
    ui.painter().add(Shape::gradient_rect(light, Direction::TopDown, [mix(panel, music(), 0.42), panel]));
    let dj = cx.state.dj.clone();
    let playing = dj.as_ref().is_some_and(|dj| !dj.looking) && !cx.state.player.paused;
    disc(ui, Rect::from_center_size(rect.center() + vec2(0.0, 14.0), vec2(2.0 * DISC, 2.0 * DISC)), playing);

    ui.vertical_centered(|ui| {
        ui.set_max_width(ui.available_width().min(620.0));
        let theme = dj.as_ref().map(|dj| dj.theme.as_str()).filter(|theme| !theme.is_empty()).unwrap_or("DJ");
        ui.add(Label::new(RichText::new(theme).font(title(32.0)).color(TEXT)).wrap());
        ui.add_space(6.0);
        let words = match &dj {
            Some(dj) if !dj.words.is_empty() => dj.words.as_str(),
            _ => "Spotify choisit la musique d'après tes goûts, et une voix te présente chaque série de titres.",
        };
        ui.add(Label::new(RichText::new(words).font(body(16.0)).color(SOFT)).wrap());
        ui.add_space(18.0);
        if !connected(cx) {
            return connect_for(ui, cx, icons::AUDIO_LINES, "Fais venir le DJ", "Spotify ne le donne qu'à la connexion des Jams.");
        }
        let Some(dj) = dj else {
            if button(ui, "Lancer le DJ", Tone::Main).clicked() {
                cx.send(Command::Dj);
            }
            ui.add_space(14.0);
            return voice(ui, cx);
        };
        let label = if dj.looking { "Il cherche…" } else { "Laisser le DJ choisir autre chose" };
        if button_enabled(ui, label, Tone::Main, !dj.looking).clicked() {
            cx.send(Command::Dj);
        }
        ui.add_space(14.0);
        voice(ui, cx);
        let track = cx.state.player.track.clone().filter(|_| !dj.looking);
        if let Some(track) = track {
            ui.add_space(26.0);
            ui.label(RichText::new("En ce moment").font(strong(13.5)).color(SOFT));
            ui.label(RichText::new(&track.name).font(strong(18.0)));
            soft(ui, &track.artist_names());
            ui.add_space(10.0);
            if button(ui, "Voir la suite", Tone::Quiet).clicked() {
                cx.asks.push(Ask::Side(Side::Queue));
            }
        }
    });
}

fn voice(ui: &mut Ui, cx: &Cx) {
    let on = cx.state.session.preferences.dj_voice;
    if checkbox(ui, on, "Écouter sa voix") {
        cx.prefer(|preferences| preferences.dj_voice = !on);
    }
}

/// Un disque de lumière, qui bat tant que la musique joue.
#[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
fn disc(ui: &Ui, rect: Rect, playing: bool) {
    let moving = playing && !crate::theme::calm();
    let time = ui.input(|input| input.time);
    if moving {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
    }
    let beat = |ring: usize| if moving { (time * 2.2 + ring as f64 * 0.9).sin() as f32 * 5.0 } else { 0.0 };
    for ring in 0..3 {
        let radius = DISC + 26.0 - 13.0 * ring as f32 + beat(ring);
        ui.painter().circle_filled(rect.center(), radius, music().gamma_multiply(0.10 + 0.08 * ring as f32));
    }
    ui.painter().circle_filled(rect.center(), DISC - 14.0, music());
    widgets::paint_icon(ui, rect.center(), icons::AUDIO_LINES, 52.0, crate::theme::GROUND);
}
