//! Plein écran et mini-lecteur : la musique, et presque rien d'autre.

use eframe::egui::{Color32, Direction, Id, Rect, Sense, Shape, Ui, UiBuilder, pos2, vec2};

use crate::canvas::Canvas;
use crate::caption::MINI_HANDLE;
use crate::cx::{Ask, Cx, Mode};
use crate::icons;
use crate::pages::Lyrics;
use crate::pictures::Size;
use crate::theme::{GROUND, SOFT, TEXT, body, strong, title};
use crate::transport::{self, Progress, Tint, Volume};
use crate::widgets::{self, IconButton};

/// Taille de la petite fenêtre, et la plus petite permise, sans la barre de titre.
pub const MINI: [f32; 2] = [330.0, 430.0];
pub const MINI_LEAST: [f32; 2] = [280.0, 130.0];

/// Hauteur des commandes en plein écran.
const CONTROLS: f32 = 150.0;

#[derive(Default)]
pub struct Stage {
    progress: Progress,
    volume: Volume,
    tint: Tint,
    canvas: Canvas,
    lyrics: Lyrics,
    with_lyrics: bool,
}

fn names(cx: &Cx) -> (String, String) {
    cx.state.player.track.as_ref().map_or_else(
        || ("Rien en lecture".to_owned(), "Choisis un titre pour commencer.".to_owned()),
        |track| (track.name.clone(), track.artist_names()),
    )
}

impl Stage {
    fn background(&mut self, ui: &Ui, cx: &mut Cx) {
        let area = ui.max_rect();
        let tone = self.tint.follow(ui, cx, GROUND, 0.55);
        ui.painter().rect_filled(area, 0, GROUND);
        ui.painter().add(Shape::gradient_rect(area, Direction::TopDown, [tone, GROUND]));
    }

    pub fn full(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.background(ui, cx);
        let area = ui.max_rect();
        let id = Id::unique("plein-écran");
        let image = cx.state.player.track.as_ref().and_then(|track| track.image.clone());
        let side = (area.height() - CONTROLS - 190.0).min(area.width() * 0.4).max(160.0);
        let x = if self.with_lyrics { area.left() + area.width() * 0.27 } else { area.center().x };
        let top = area.top() + (area.height() - CONTROLS - side - 90.0) / 2.0;
        let moving = self.canvas.ready(cx);
        let mut art = Rect::from_min_size(pos2(x - side / 2.0, top.max(40.0)), vec2(side, side));
        if moving {
            // Une vidéo est en hauteur : elle prend la place qu'il y a au-dessus.
            let height = side + top.max(40.0) - 40.0;
            art = Rect::from_min_size(pos2(x - height * 9.0 / 32.0, 40.0), vec2(height * 9.0 / 16.0, height));
        }
        let shadow = eframe::egui::Shadow { offset: [0, 18], blur: 60, spread: 0, color: Color32::from_black_alpha(110) };
        ui.painter().add(shadow.as_shape(art, 20));
        widgets::cover(ui, cx, art, image.as_deref(), Size::Large, 20.0);
        if moving {
            self.canvas.paint(ui, cx, art, 20.0);
        }
        let (name, artists) = names(cx);
        let center = |y: f32, text: &str, font, color| {
            let galley = widgets::line(ui, text, font, color, side * 1.2);
            ui.painter().galley(pos2(x - galley.size().x / 2.0, y), galley, color);
        };
        center(art.bottom() + 26.0, &name, title(32.0), TEXT);
        center(art.bottom() + 70.0, &artists, body(18.0), SOFT);

        if let Some(next) = crate::side::next_up(cx) {
            let text = format!("À suivre : {} · {}", next.name, next.artist_names());
            let galley = widgets::line(ui, &text, body(14.0), SOFT, area.width() * 0.5);
            ui.painter().galley(pos2(area.right() - 40.0 - galley.size().x, area.top() + 28.0), galley, SOFT);
        }

        if self.with_lyrics {
            let column = Rect::from_min_max(
                pos2(area.left() + area.width() * 0.52, area.top()),
                pos2(area.right() - 30.0, area.bottom() - CONTROLS),
            );
            let mut child = ui.new_child(UiBuilder::new().max_rect(column).id_salt("paroles"));
            child.set_clip_rect(column);
            self.lyrics.ui(&mut child, cx);
        }

        let y = area.bottom() - CONTROLS;
        let width = (area.width() - 260.0).min(860.0);
        self.progress.show(ui, cx, Rect::from_center_size(pos2(area.center().x, y + 24.0), vec2(width, 20.0)), false);
        transport::controls(ui, cx, pos2(area.center().x, y + 82.0), 300.0, 29.0);
        transport::heart(ui, cx, pos2(area.center().x - 200.0, y + 82.0), id.with("coeur"));
        transport::sleep_button(ui, cx, pos2(area.center().x + 200.0, y + 82.0), id.with("minuteur"));
        let volume = Rect::from_min_size(pos2(area.left() + 40.0, y + 66.0), vec2(170.0, 32.0));
        self.volume.show(ui, cx, volume);
        let right = area.right() - 52.0;
        if IconButton::new(icons::MINIMIZE, "Quitter le plein écran")
            .size(20.0)
            .show(ui, pos2(right, y + 82.0), id.with("quitter"))
            .clicked()
        {
            cx.asks.push(Ask::Mode(Mode::Window));
        }
        if IconButton::new(icons::MIC_VOCAL, "Paroles")
            .size(20.0)
            .lit(self.with_lyrics, crate::theme::music())
            .show(ui, pos2(right - 42.0, y + 82.0), id.with("paroles"))
            .clicked()
        {
            self.with_lyrics = !self.with_lyrics;
        }
    }

    pub fn mini(&mut self, ui: &mut Ui, cx: &mut Cx) {
        self.background(ui, cx);
        let mut area = ui.max_rect();
        if cx.framed {
            area.min.y += MINI_HANDLE;
        }
        let id = Id::unique("mini");
        let image = cx.state.player.track.as_ref().and_then(|track| track.image.clone());
        let (name, artists) = names(cx);
        let back = |ui: &Ui, cx: &mut Cx, center| {
            if IconButton::new(icons::MAXIMIZE, "Revenir à la grande fenêtre").size(16.0).show(ui, center, id.with("revenir")).clicked() {
                cx.asks.push(Ask::Mode(Mode::Window));
            }
        };
        // Fenêtre écrasée : la pochette passe à gauche.
        if area.height() < 300.0 {
            let side = area.height() - 28.0;
            let art = Rect::from_min_size(area.min + vec2(14.0, 14.0), vec2(side.min(area.width() * 0.34), side.min(area.width() * 0.34)));
            widgets::cover(ui, cx, art, image.as_deref(), Size::Medium, 10.0);
            let left = art.right() + 14.0;
            let width = area.right() - left - 46.0;
            widgets::paint_line(ui, pos2(left, area.top() + 26.0), &name, strong(15.0), TEXT, width);
            widgets::paint_line(ui, pos2(left, area.top() + 46.0), &artists, body(13.0), SOFT, width);
            back(ui, cx, pos2(area.right() - 24.0, area.top() + 26.0));
            let middle = f32::midpoint(left, area.right() - 14.0);
            transport::controls(ui, cx, pos2(middle, area.top() + 80.0), (area.right() - 14.0 - left).min(200.0), 18.0);
            let line = Rect::from_min_max(pos2(left, area.bottom() - 22.0), pos2(area.right() - 16.0, area.bottom() - 6.0));
            if area.height() >= 122.0 {
                self.progress.show(ui, cx, line.with_min_x(left + 40.0).with_max_x(area.right() - 58.0), false);
            }
            return;
        }
        let below = 168.0;
        let side = (area.width() - 32.0).min(area.height() - below - 16.0);
        let art = Rect::from_min_size(pos2(area.center().x - side / 2.0, area.top() + 16.0), vec2(side, side));
        widgets::cover(ui, cx, art, image.as_deref(), Size::Large, 14.0);
        // Un double clic sur la pochette ramène aussi la grande fenêtre.
        if ui.interact(art, id.with("pochette"), Sense::click()).double_clicked() {
            cx.asks.push(Ask::Mode(Mode::Window));
        }
        let (left, right) = (area.left() + 18.0, area.right() - 18.0);
        let mut y = art.bottom() + 24.0;
        widgets::paint_line(ui, pos2(left, y), &name, strong(16.0), TEXT, right - left - 76.0);
        widgets::paint_line(ui, pos2(left, y + 21.0), &artists, body(13.5), SOFT, right - left - 76.0);
        transport::heart(ui, cx, pos2(right - 48.0, y + 10.0), id.with("coeur"));
        back(ui, cx, pos2(right - 12.0, y + 10.0));
        y += 42.0;
        self.progress.show(ui, cx, Rect::from_min_max(pos2(left, y), pos2(right, y + 18.0)), true);
        transport::controls(ui, cx, pos2(area.center().x, y + 62.0), (right - left).min(280.0), 23.0);
    }
}
