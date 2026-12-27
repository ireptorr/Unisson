//! La vidéo en boucle du titre en cours, là où se trouverait sa pochette.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{Color32, ColorImage, CornerRadius, Rect, TextureHandle, TextureOptions, Ui, epaint::RectShape, pos2};
use unisson_core::{Canvas as Data, Command};

use crate::cx::Cx;
use crate::theme;
use crate::widgets::round;

const FADE: f64 = 0.35;

#[derive(Default)]
pub struct Canvas {
    shown: Option<Shown>,
}

struct Shown {
    data: Arc<Data>,
    texture: TextureHandle,
    frame: usize,
    since: f64,
}

fn decode(jpeg: &[u8]) -> Option<ColorImage> {
    let picture = image::load_from_memory(jpeg).ok()?.to_rgb8();
    Some(ColorImage::from_rgb([picture.width() as usize, picture.height() as usize], picture.as_raw()))
}

impl Canvas {
    /// Vrai si ce titre a une vidéo prête à être peinte. La demande la première fois.
    pub fn ready(&mut self, cx: &Cx) -> bool {
        let state = &cx.state;
        // Une vidéo en boucle est un mouvement de trop pour qui les a coupés.
        let wanted = state.session.preferences.canvas && !theme::calm();
        let Some(track) = state.player.track.as_ref().filter(|track| wanted && !track.is_episode()) else {
            self.shown = None;
            return false;
        };
        let known = state.canvas.as_ref().filter(|canvas| canvas.uri == track.uri);
        if known.is_none() {
            cx.send(Command::Canvas(track.uri.clone()));
        }
        let ready = known.is_some_and(|canvas| !canvas.frames.is_empty());
        if !ready {
            self.shown = None;
        }
        ready
    }

    /// Peint l'image du moment, recadrée pour remplir cette place.
    pub fn paint(&mut self, ui: &Ui, cx: &Cx, rect: Rect, radius: f32) {
        let Some(data) = &cx.state.canvas else { return };
        let (now, focused) = ui.input(|input| (input.time, input.focused));
        if self.shown.as_ref().is_none_or(|shown| !Arc::ptr_eq(&shown.data, data)) {
            let Some(first) = data.frames.first().and_then(|frame| decode(frame)) else { return };
            let texture = ui.ctx().load_texture("vidéo", first, TextureOptions::LINEAR);
            self.shown = Some(Shown { data: Arc::clone(data), texture, frame: 0, since: now });
        }
        let Some(shown) = &mut self.shown else { return };
        if data.frames.len() > 1 && !cx.state.player.paused {
            let step = data.step.max(Duration::from_millis(20));
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let wanted = ((now - shown.since) / step.as_secs_f64()) as usize % data.frames.len();
            if wanted != shown.frame
                && let Some(image) = decode(&data.frames[wanted])
            {
                shown.texture.set(image, TextureOptions::LINEAR);
                shown.frame = wanted;
            }
            // Fenêtre derrière une autre : une image par seconde suffit.
            ui.ctx().request_repaint_after(if focused { step } else { Duration::from_secs(1) });
        }
        #[allow(clippy::cast_possible_truncation)]
        let alpha = ((now - shown.since) / FADE).min(1.0) as f32;
        if alpha < 1.0 {
            ui.ctx().request_repaint();
        }
        let size = shown.texture.resolution_vec2();
        let (picture, place) = (size.x / size.y, rect.width() / rect.height());
        let (x, y) = if picture > place { ((1.0 - place / picture) / 2.0, 0.0) } else { (0.0, (1.0 - picture / place) / 2.0) };
        let uv = Rect::from_min_max(pos2(x, y), pos2(1.0 - x, 1.0 - y));
        let shape = RectShape::filled(rect, CornerRadius::same(round(radius)), Color32::from_white_alpha(round(alpha * 255.0)));
        ui.painter().add(shape.with_texture(shown.texture.id(), uv));
    }
}
