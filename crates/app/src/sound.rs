//! Les réglages du son : qualité, volume égal, égaliseur, fondu.

use eframe::egui::{
    CursorIcon, Event, EventFilter, Key, Mesh, Popup, Pos2, Rect, Response, RichText, Sense, Shape, Stroke, Ui, WidgetInfo, lerp, pos2,
    remap, vec2,
};
use unisson_core::{BANDS, Level, Quality};

use crate::cx::Cx;
use crate::icons;
use crate::pages::settings::Lines;
use crate::theme::{GROUND, LINE, RAISED, SOFT, TEXT, body, mix, music, strong};
use crate::widgets::{self, Slider, menu, menu_item};

const QUALITIES: [(Quality, &str); 3] =
    [(Quality::Auto, "Automatique"), (Quality::Normal, "Normale · 128 kbit/s"), (Quality::VeryHigh, "Très élevée · 256 kbit/s")];
const LEVELS: [(Level, &str); 3] = [(Level::Loud, "Fort"), (Level::Normal, "Normal"), (Level::Quiet, "Calme")];
/// Vitesses de lecture d'un podcast, en centièmes.
const SPEEDS: [(u16, &str); 10] = [
    (50, "0,5×"),
    (80, "0,8×"),
    (100, "1×"),
    (120, "1,2×"),
    (150, "1,5×"),
    (180, "1,8×"),
    (200, "2×"),
    (250, "2,5×"),
    (300, "3×"),
    (350, "3,5×"),
];
const LONGEST_FADE: u8 = 12;

const BAND_NAMES: [&str; BANDS] = ["60 Hz", "150 Hz", "400 Hz", "1 kHz", "2,4 kHz", "15 kHz"];
/// Gain le plus fort, dans les deux sens.
const REACH: f32 = 12.0;
type Gains = [f32; BANDS];
const PRESETS: [(Gains, &str); 20] = [
    ([0.0; BANDS], "Neutre"),
    ([4.5, 3.5, 1.0, 1.5, 3.0, 2.5], "Acoustique"),
    ([6.0, 4.5, 1.5, 0.0, 0.0, 0.0], "Plus de basses"),
    ([-6.0, -4.5, -1.5, 0.0, 0.0, 0.0], "Moins de basses"),
    ([0.0, 0.0, 0.0, 0.0, 3.0, 5.0], "Plus d'aigus"),
    ([0.0, 0.0, 0.0, 0.0, -3.0, -5.0], "Moins d'aigus"),
    ([4.0, 3.0, -1.0, 0.0, 2.0, 3.5], "Classique"),
    ([5.0, 4.0, 0.0, 1.5, 3.0, 3.5], "Dance"),
    ([4.5, 3.0, 1.5, 1.0, -2.0, -4.0], "Profond"),
    ([4.5, 3.0, -1.0, 1.0, 2.0, 4.5], "Électronique"),
    ([5.0, 3.5, -0.5, -1.0, 1.0, 3.0], "Hip-hop"),
    ([3.5, 2.0, -1.0, -1.0, 1.0, 3.5], "Jazz"),
    ([4.0, 1.0, -1.5, -1.5, 0.5, 4.5], "Latino"),
    ([-2.0, 0.5, 3.5, 2.5, 0.0, -1.0], "Lounge"),
    ([2.5, 1.5, 1.5, 2.5, 3.0, 2.5], "Piano"),
    ([-1.5, 0.5, 3.5, 3.0, 0.0, -1.5], "Pop"),
    ([5.5, 4.5, -1.5, -1.0, 2.0, 3.0], "R&B"),
    ([4.5, 3.0, -0.5, -0.5, 2.5, 4.0], "Rock"),
    ([5.0, 3.5, 1.5, 0.0, -1.5, -3.5], "Petites enceintes"),
    ([-3.0, -1.0, 2.5, 4.0, 3.5, 0.0], "Voix"),
];

#[derive(Default)]
pub struct SoundSettings {
    /// Point de l'égaliseur tenu à la souris, et ses décibels.
    band: Option<(usize, f32)>,
    fade: Option<f32>,
}

impl SoundSettings {
    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx, lines: &Lines) {
        let now = cx.state.session.preferences.sound;
        lines.heading(ui, "Son");
        let detail = "Sur cet ordinateur, à partir du titre suivant. Spotify réserve le sans perte à ses propres applications.";
        lines.choice(ui, "Qualité audio", detail, now.quality, &QUALITIES, |quality| cx.prefer(|all| all.sound.quality = quality));
        if cx.state.player.sound_failed {
            let detail = "Ils n'ont pas pu se brancher sur le lecteur de cet ordinateur. Relancer Unisson peut suffire.";
            return lines.line(ui, "Égaliseur, fondu, volume égal et mono", detail, |ui| {
                ui.label(RichText::new("Indisponibles").font(strong(13.5)).color(SOFT));
            });
        }
        lines.switch(ui, "Même volume pour tous les titres", "Baisse les titres trop forts et relève les autres.", now.normalize, || {
            cx.prefer(|all| all.sound.normalize = !now.normalize)
        });
        if now.normalize {
            let detail = "« Fort » pour un endroit bruyant, « Calme » pour garder tout le relief.";
            lines.choice(ui, "Niveau", detail, now.level, &LEVELS, |level| cx.prefer(|all| all.sound.level = level));
        }
        lines.switch(ui, "Égaliseur", "Renforce ou adoucit les graves, les voix et les aigus.", now.equalizer, || {
            cx.prefer(|all| all.sound.equalizer = !now.equalizer)
        });
        if now.equalizer {
            lines.choice(ui, "Préréglage de l'égaliseur", "", now.gains, &PRESETS, |gains| cx.prefer(|all| all.sound.gains = gains));
            if lines.concerns("égaliseur") {
                self.equalizer(ui, cx, now.gains);
            }
        }
        let detail = "La fin d'un titre se mêle au début du suivant. Coupé pendant un jam, pour rester ensemble.";
        lines.line(ui, "Fondu enchaîné", detail, |ui| self.crossfade(ui, cx, now.crossfade));
        lines.switch(ui, "Enchaînement sans blanc", "Pour les albums en direct ou mixés d'une traite.", now.gapless, || {
            cx.prefer(|all| all.sound.gapless = !now.gapless)
        });
        lines.switch(ui, "Son mono", "La même chose dans les deux oreilles.", now.mono, || cx.prefer(|all| all.sound.mono = !now.mono));
        lines.choice(ui, "Vitesse des podcasts", "", hundredths(now.podcast_speed), &SPEEDS, |speed| set_speed(cx, speed));
    }

    fn crossfade(&mut self, ui: &mut Ui, cx: &Cx, now: u8) {
        let shown = self.fade.unwrap_or_else(|| f32::from(now) / f32::from(LONGEST_FADE));
        let seconds = seconds(shown);
        let text = if seconds == 0 { "Aucun".to_owned() } else { format!("{seconds} s") };
        let (id, rect) = ui.allocate_space(vec2(230.0, 34.0));
        widgets::paint_line(ui, pos2(rect.right() - 48.0, rect.center().y), &text, strong(13.5), TEXT, 48.0);
        let track = rect.with_max_x(rect.right() - 62.0);
        let slider = Slider { label: "Fondu enchaîné", spoken: text, value: shown, step: 1.0 / f32::from(LONGEST_FADE), enabled: true };
        let slid = slider.show(ui, track, id);
        self.fade = slid.value.filter(|_| !slid.done);
        if let Some(chosen) = slid.value.filter(|_| slid.done).map(self::seconds).filter(|chosen| *chosen != now) {
            cx.prefer(|all| all.sound.crossfade = chosen);
        }
    }

    /// Une courbe à six points : à la souris, ou au clavier avec les flèches.
    fn equalizer(&mut self, ui: &mut Ui, cx: &Cx, saved: Gains) {
        let width = ui.available_width().min(780.0);
        let (id, area) = ui.allocate_space(vec2(width, 232.0));
        ui.painter().rect_filled(area, 12, RAISED.gamma_multiply(0.55));
        let plot = Rect::from_min_max(area.min + vec2(64.0, 24.0), area.max - vec2(32.0, 46.0));
        for (gain, text) in [(REACH, "+12 dB"), (0.0, "0 dB"), (-REACH, "−12 dB")] {
            let y = height(plot, gain);
            ui.painter().hline(plot.x_range(), y, Stroke::new(1.0, LINE.gamma_multiply(if gain == 0.0 { 1.0 } else { 0.6 })));
            widgets::paint_line(ui, pos2(area.left() + 14.0, y), text, body(12.0), SOFT, 48.0);
        }

        let mut gains = saved;
        let mut held = None;
        let mut points = Vec::with_capacity(BANDS);
        for (index, name) in BAND_NAMES.into_iter().enumerate() {
            #[allow(clippy::cast_precision_loss)]
            let x = lerp(plot.x_range(), index as f32 / (BANDS - 1) as f32);
            let column = Rect::from_center_size(pos2(x, plot.center().y), vec2(plot.width() / 6.5, plot.height() + 30.0));
            let response = ui.interact(column, id.with(index), Sense::click_and_drag());
            if let Some((_, gain)) = self.band.filter(|(band, _)| *band == index) {
                gains[index] = gain;
            }
            let wished = wished(ui, &response, plot, gains[index]);
            if let Some(gain) = wished {
                gains[index] = gain;
            }
            if response.dragged() || response.is_pointer_button_down_on() {
                held = Some((index, gains[index]));
            }
            response.widget_info(|| {
                let mut info = WidgetInfo::slider(true, f64::from(gains[index]), name);
                info.current_text_value = Some(decibels(gains[index]));
                info
            });
            let active = response.hovered() || response.has_focus() || held.is_some_and(|(band, _)| band == index);
            points.push((pos2(x, height(plot, gains[index])), active));
            let ink = if active { TEXT } else { SOFT };
            let text = if active { decibels(gains[index]) } else { name.to_owned() };
            let label = widgets::line(ui, &text, body(12.5), ink, 80.0);
            ui.painter().galley(pos2(x - label.size().x / 2.0, area.bottom() - 28.0), label, ink);
            response.on_hover_cursor(CursorIcon::ResizeVertical);
        }
        self.band = held;
        curve(ui, plot, &points.iter().map(|(point, _)| *point).collect::<Vec<_>>());
        for (point, active) in points {
            ui.painter().circle(point, if active { 8.5 } else { 6.5 }, if active { TEXT } else { music() }, Stroke::new(2.5, GROUND));
        }
        #[allow(clippy::float_cmp)]
        if gains != saved {
            cx.prefer(|all| all.sound.gains = gains);
        }
    }
}

/// Gain demandé par la souris ou le clavier, au demi-décibel près.
fn wished(ui: &Ui, response: &Response, plot: Rect, now: f32) -> Option<f32> {
    let round = |gain: f32| (gain.clamp(-REACH, REACH) * 2.0).round() / 2.0;
    if response.double_clicked() {
        return Some(0.0);
    }
    if response.dragged() || response.clicked() {
        response.request_focus();
        let pointer = response.interact_pointer_pos()?;
        return Some(round(remap(pointer.y, plot.bottom()..=plot.top(), -REACH..=REACH)));
    }
    if !response.has_focus() {
        return None;
    }
    ui.memory_mut(|memory| memory.set_focus_lock_filter(response.id, EventFilter { vertical_arrows: true, ..Default::default() }));
    let pressed = |wanted: Key| {
        ui.input(|input| input.events.iter().any(|event| matches!(event, Event::Key { key, pressed: true, .. } if *key == wanted)))
    };
    let step = f32::from(i8::from(pressed(Key::ArrowUp)) - i8::from(pressed(Key::ArrowDown)));
    (step != 0.0).then(|| round(now + step))
}

fn height(plot: Rect, gain: f32) -> f32 {
    remap(gain, -REACH..=REACH, plot.bottom()..=plot.top())
}

/// La courbe passe par chaque point sans jamais le dépasser, et sa teinte s'éteint vers le bas.
fn curve(ui: &Ui, plot: Rect, points: &[Pos2]) {
    let mut line = Vec::with_capacity(points.len() * 16);
    for pair in points.windows(2) {
        line.extend((0..16u8).map(|step| {
            let t = f32::from(step) / 16.0;
            pos2(lerp(pair[0].x..=pair[1].x, t), lerp(pair[0].y..=pair[1].y, t * t * (3.0 - 2.0 * t)))
        }));
    }
    line.extend(points.last());
    let mut fill = Mesh::default();
    let (top, bottom) = (music().gamma_multiply(0.34), music().gamma_multiply(0.0));
    for (index, point) in (0u32..).zip(&line) {
        fill.colored_vertex(*point, mix(bottom, top, 0.35 + 0.65 * (plot.bottom() - point.y) / plot.height()));
        fill.colored_vertex(pos2(point.x, plot.bottom()), bottom);
        if index > 0 {
            let at = 2 * index;
            fill.add_triangle(at - 2, at - 1, at);
            fill.add_triangle(at - 1, at, at + 1);
        }
    }
    ui.painter().add(Shape::mesh(fill));
    ui.painter().line(line, Stroke::new(2.5, music()));
}

fn decibels(gain: f32) -> String {
    let text = format!("{:.1}", gain.abs()).replace('.', ",");
    let text = text.strip_suffix(",0").unwrap_or(&text);
    match gain {
        gain if gain > 0.0 => format!("+{text} dB"),
        gain if gain < 0.0 => format!("−{text} dB"),
        _ => "0 dB".to_owned(),
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn seconds(slid: f32) -> u8 {
    (slid * f32::from(LONGEST_FADE)).round() as u8
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn hundredths(speed: f32) -> u16 {
    (speed * 100.0).round() as u16
}

fn set_speed(cx: &Cx, hundredths: u16) {
    cx.prefer(|all| all.sound.podcast_speed = f32::from(hundredths) / 100.0);
}

/// Vitesse du podcast en cours, et la liste des autres.
pub fn speed_button(ui: &Ui, cx: &Cx, center: Pos2, id: eframe::egui::Id, enabled: bool) {
    let now = hundredths(cx.state.session.preferences.sound.podcast_speed);
    let text = SPEEDS.iter().find(|(speed, _)| *speed == now).map_or("Vitesse", |(_, text)| text);
    let button = widgets::text_icon(ui, center, id, text, "Vitesse de lecture", now != 100, enabled);
    menu(Popup::menu(&button), |ui| {
        for (speed, text) in SPEEDS {
            if menu_item(ui, if speed == now { icons::CHECK } else { ' ' }, text, false) {
                set_speed(cx, speed);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn les_decibels_se_lisent_en_francais() {
        assert_eq!([3.5, -2.0, 0.0].map(decibels), ["+3,5 dB", "−2 dB", "0 dB"]);
    }
}
