use std::time::{Duration, Instant};

use eframe::egui::style::ScrollAnimation;
use eframe::egui::{Align, CursorIcon, Direction, Frame, Margin, Role, ScrollArea, Sense, Shape, Ui, WidgetInfo, vec2};
use unisson_core::model::Track;
use unisson_core::{Command, Line, Remote, Wanted};

use crate::cx::Cx;
use crate::icons;
use crate::theme::{SOFT, TEXT, icon, mix, music, title};
use crate::transport::Tint;
use crate::widgets::{empty, loaded, rows};

/// Une ligne s'allume un peu avant d'être chantée, le temps de la lire.
const LEAD: Duration = Duration::from_millis(200);
/// Après un défilement à la main, la page attend avant de reprendre le suivi.
const HANDS_OFF: f64 = 4.0;

#[derive(Default)]
pub struct Lyrics {
    lines: Option<(String, Remote<Vec<Line>>)>,
    /// Dernière ligne amenée au centre.
    followed: Option<usize>,
    scrolled_at: f64,
    tint: Tint,
}

/// De quoi trouver les paroles d'un titre.
pub fn wanted(track: &Track) -> Wanted {
    Wanted {
        name: track.name.clone(),
        artist: track.artists.first().map(|artist| artist.name.clone()).unwrap_or_default(),
        album: track.album.as_ref().map(|album| album.name.clone()).unwrap_or_default(),
        duration_ms: track.duration_ms,
    }
}

impl Lyrics {
    /// La page entière, sur la couleur de la pochette.
    pub fn page(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let panel = cx.look.panel;
        let tone = self.tint.follow(ui, cx, panel, 0.5);
        let area = ui.max_rect();
        ui.painter().add(Shape::gradient_rect(area, Direction::TopDown, [tone, mix(tone, panel, 0.6)]));
        self.ui(ui, cx);
    }

    pub fn ui(&mut self, ui: &mut Ui, cx: &mut Cx) {
        let state = std::sync::Arc::clone(&cx.state);
        let Some(track) = &state.player.track else {
            return empty(ui, "Lance un titre pour lire ses paroles", "");
        };
        if track.is_episode() {
            return empty(ui, "Pas de paroles pour un podcast", "");
        }
        if self.lines.as_ref().is_none_or(|(uri, _)| *uri != track.uri) {
            self.lines = Some((track.uri.clone(), cx.core.lyrics(wanted(track))));
            self.followed = None;
        }
        let Some((_, lines)) = &self.lines else { return };
        let (followed, scrolled_at) = (&mut self.followed, &mut self.scrolled_at);
        let retry = loaded(ui, lines, |ui, lines| {
            if lines.is_empty() {
                return empty(ui, "Pas de paroles pour ce titre", "Elles viennent de LRCLIB, une base remplie par ses utilisateurs.");
            }
            show(ui, cx, lines, followed, scrolled_at);
        });
        if retry {
            self.lines = None;
        }
    }
}

fn show(ui: &mut Ui, cx: &Cx, lines: &[Line], followed: &mut Option<usize>, scrolled_at: &mut f64) {
    let player = &cx.state.player;
    let timed = lines[0].at_ms.is_some();
    let position = player.position_at(Instant::now()) + LEAD;
    let starts = |line: &Line| Duration::from_millis(line.at_ms.unwrap_or(0));
    let active = if timed { lines.iter().rposition(|line| starts(line) <= position) } else { None };
    if timed && !player.paused {
        let next = lines.get(active.map_or(0, |index| index + 1));
        if let Some(wait) = next.map(|line| starts(line).saturating_sub(position)) {
            ui.ctx().request_repaint_after(wait.max(Duration::from_millis(8)));
        }
    }
    let now = ui.input(|input| input.time);
    if ui.rect_contains_pointer(ui.max_rect()) && ui.input(|input| input.smooth_scroll_delta() != vec2(0.0, 0.0)) {
        *scrolled_at = now;
    }
    let half = ui.available_height() / 2.0;
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        Frame::NONE.inner_margin(Margin::symmetric(36, 0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(if timed { half - 60.0 } else { 20.0 });
            for (index, line) in lines.iter().enumerate() {
                // Un passage sans paroles se montre par une note.
                let silent = line.text.is_empty() && timed;
                let (text, font) = match timed {
                    true if silent => (&String::from(icons::MUSIC), icon(24.0)),
                    true => (&line.text, title(27.0)),
                    false => (&line.text, title(20.0)),
                };
                let galley = rows(ui, text, font, eframe::egui::Color32::PLACEHOLDER, ui.available_width(), usize::MAX);
                let size = vec2(ui.available_width(), galley.size().y + if timed { 14.0 } else { 4.0 });
                let (rect, response) = ui.allocate_exact_size(size, if timed { Sense::click() } else { Sense::hover() });
                response.widget_info(|| WidgetInfo::labeled(Role::Button, timed, if silent { "Passage instrumental" } else { text }));
                let lit = ui.ctx().animate_bool_with_time(response.id.with("chantee"), active == Some(index), 0.25);
                let hover = ui.ctx().animate_bool_with_time(response.id.with("survol"), response.hovered() && timed, 0.12);
                let rest = if active.is_some_and(|active| index < active) { SOFT.gamma_multiply(0.55) } else { SOFT.gamma_multiply(0.85) };
                let color = if timed { mix(mix(rest, TEXT, hover * 0.7), music(), lit) } else { TEXT };
                ui.painter().galley_with_override_text_color(rect.left_center() - vec2(0.0, galley.size().y / 2.0), galley, color);
                if active == Some(index) && *followed != active && now - *scrolled_at > HANDS_OFF {
                    // La première fois, on arrive directement à la bonne ligne.
                    let animation = if followed.is_none() { ScrollAnimation::none() } else { ScrollAnimation::duration(0.45) };
                    ui.scroll_to_rect_animation(rect, Some(Align::Center), animation);
                    *followed = active;
                }
                if timed && response.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    cx.send(Command::Seek(starts(line)));
                    *scrolled_at = f64::NEG_INFINITY;
                }
            }
            ui.add_space(half);
        });
    });
}
