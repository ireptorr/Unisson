//! Pochettes et portraits : téléchargés et décodés ailleurs, montrés dès qu'ils arrivent.

use std::collections::HashMap;

use eframe::egui::{self, Color32, ColorImage, Pos2, Rect, TextureHandle, TextureId, TextureOptions, pos2};
use image::imageops::FilterType;
use unisson_core::{Core, Remote};

/// Envoyer trop d'images d'un coup à la carte graphique ferait sauter une image de l'interface.
const UPLOADS_PER_FRAME: usize = 3;
const FADE: f64 = 0.18;
/// Une image qui n'est pas venue est redemandée après ce délai, si on la voit encore.
const RETRY: f64 = 30.0;
/// Au-delà, les images qui n'ont pas servi depuis longtemps sont oubliées.
const KEPT: usize = 400;

/// Taille de l'image gardée, en pixels. Réduire une fois, proprement, évite le scintillement.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Size {
    Small = 96,
    Medium = 340,
    Large = 640,
    /// Bannières, sur toute la largeur d'une page.
    Huge = 1400,
}

pub struct Decoded {
    image: ColorImage,
    tone: Color32,
}

enum Entry {
    Loading(Remote<Decoded>),
    Ready { texture: TextureHandle, tone: Color32, since: f64 },
    Missing { since: f64 },
}

pub struct Shown {
    pub texture: TextureId,
    /// Partie carrée et centrée de l'image.
    pub uv: Rect,
    pub alpha: f32,
    pub tone: Color32,
    size: egui::Vec2,
}

#[derive(Default)]
pub struct Pictures {
    entries: HashMap<(String, Size), (Entry, f64)>,
    uploads: usize,
}

impl Pictures {
    pub fn begin_frame(&mut self) {
        self.uploads = 0;
        if self.entries.len() > KEPT {
            let mut uses: Vec<f64> = self.entries.values().map(|(_, used)| *used).collect();
            uses.sort_by(f64::total_cmp);
            let limit = uses[self.entries.len() - KEPT / 2];
            self.entries.retain(|_, (_, used)| *used >= limit);
        }
    }

    pub fn get(&mut self, ctx: &egui::Context, core: &Core, url: &str, size: Size) -> Option<Shown> {
        let now = ctx.input(|input| input.time);
        let key = (url.to_owned(), size);
        let (entry, used) =
            self.entries.entry(key).or_insert_with(|| (Entry::Loading(core.image(url, move |bytes| decode(bytes, size))), now));
        *used = now;
        if let Entry::Missing { since } = entry
            && now - *since > RETRY
        {
            *entry = Entry::Loading(core.image(url, move |bytes| decode(bytes, size)));
        }
        if let Entry::Loading(remote) = entry {
            match remote.get() {
                None => return None,
                Some(Err(_)) => *entry = Entry::Missing { since: now },
                Some(Ok(_)) if self.uploads >= UPLOADS_PER_FRAME => {
                    ctx.request_repaint();
                    return None;
                }
                Some(Ok(decoded)) => {
                    self.uploads += 1;
                    let texture = ctx.load_texture("pochette", decoded.image.clone(), TextureOptions::LINEAR);
                    *entry = Entry::Ready { texture, tone: decoded.tone, since: now };
                }
            }
        }
        let Entry::Ready { texture, tone, since } = entry else { return None };
        #[allow(clippy::cast_possible_truncation)]
        let alpha = ((now - *since) / FADE).min(1.0) as f32;
        if alpha < 1.0 {
            ctx.request_repaint();
        }
        let size = texture.resolution_vec2();
        Some(Shown { texture: texture.id(), uv: centered_square(size), alpha, tone: *tone, size })
    }

    /// L'image recadrée à ces proportions (largeur sur hauteur), un peu au-dessus du milieu.
    pub fn wide(&mut self, ctx: &egui::Context, core: &Core, url: &str, shape: f32) -> Option<Shown> {
        let shown = self.get(ctx, core, url, Size::Huge)?;
        Some(Shown { uv: cropped(shown.size, shape), ..shown })
    }
}

fn centered_square(size: egui::Vec2) -> Rect {
    let (x, y) = if size.x > size.y { ((1.0 - size.y / size.x) / 2.0, 0.0) } else { (0.0, (1.0 - size.x / size.y) / 2.0) };
    Rect::from_min_max(pos2(x, y), Pos2::new(1.0 - x, 1.0 - y))
}

fn cropped(size: egui::Vec2, shape: f32) -> Rect {
    if size.x / size.y > shape {
        let kept = size.y * shape / size.x;
        return Rect::from_min_max(pos2((1.0 - kept) / 2.0, 0.0), pos2(f32::midpoint(1.0, kept), 1.0));
    }
    let kept = size.x / shape / size.y;
    let top = (1.0 - kept) * 0.28;
    Rect::from_min_max(pos2(0.0, top), pos2(1.0, top + kept))
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn decode(bytes: &[u8], size: Size) -> Option<Decoded> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let picture = reader.decode().ok()?;
    let side = size as u32;
    let picture = if picture.width().max(picture.height()) > side { picture.resize(side, side, FilterType::Triangle) } else { picture };
    let pixels = picture.to_rgba8();
    let tone = tone(&pixels);
    let image = ColorImage::from_rgba_unmultiplied([pixels.width() as usize, pixels.height() as usize], pixels.as_raw());
    Some(Decoded { image, tone })
}

/// Teinte dominante : la moyenne des pixels, où les plus colorés comptent davantage.
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn tone(pixels: &image::RgbaImage) -> Color32 {
    let mut sum = [0.0_f32; 3];
    let mut weight = 0.0;
    for pixel in pixels.pixels().step_by(37) {
        let [r, g, b, _] = pixel.0.map(f32::from);
        let chroma = r.max(g).max(b) - r.min(g).min(b);
        let share = 1.0 + chroma * chroma / 60.0;
        for (total, value) in sum.iter_mut().zip([r, g, b]) {
            *total += value * share;
        }
        weight += share;
    }
    let [r, g, b] = sum.map(|total| (total / f32::max(weight, 1.0)).round() as u8);
    Color32::from_rgb(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reduit_et_recadre_les_pochettes() {
        let mut png = std::io::Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(400, 200, image::Rgba([200, 40, 40, 255])).write_to(&mut png, image::ImageFormat::Png).unwrap();
        let decoded = decode(png.get_ref(), Size::Small).unwrap();
        assert_eq!(decoded.image.resolution(), [96, 48]);
        assert_eq!(decoded.tone, Color32::from_rgb(200, 40, 40));
        assert_eq!(centered_square(egui::vec2(96.0, 48.0)), Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)));
        assert_eq!(cropped(egui::vec2(100.0, 100.0), 2.0).height(), 0.5);
        assert_eq!(cropped(egui::vec2(400.0, 100.0), 2.0), Rect::from_min_max(pos2(0.25, 0.0), pos2(0.75, 1.0)));
        assert!(decode(b"pas une image", Size::Small).is_none());
    }
}
