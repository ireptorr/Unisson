//! Choix de l'image d'une playlist : un fichier déposé sur la fenêtre, ou choisi sous Windows.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};

use eframe::egui::Ui;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;

use crate::widgets::{Tone, button, hint};

/// Spotify accepte 256 Ko en base 64, soit 192 Ko d'image.
const MAX_BYTES: usize = 190 * 1024;
const SIDE: u32 = 640;

type Prepared = Option<Arc<[u8]>>;

#[derive(Default)]
pub struct CoverPicker {
    waiting: Option<Receiver<Prepared>>,
    problem: Option<&'static str>,
}

impl CoverPicker {
    /// Rend l'image une fois prête à partir.
    pub fn ui(&mut self, ui: &mut Ui) -> Prepared {
        let dropped = ui.input(|input| input.raw.dropped_files.first().map(|file| file.path().to_owned()));
        if let Some(path) = dropped {
            self.start(ui, move || Some(path));
        }
        #[cfg(windows)]
        if button(ui, "Choisir une image", Tone::Quiet).clicked() {
            self.start(ui, || rfd::FileDialog::new().add_filter("Images", &["jpg", "jpeg", "png", "webp"]).pick_file());
        }
        #[cfg(not(windows))]
        let _ = (button, Tone::Quiet);
        hint(ui, self.problem.unwrap_or("Tu peux aussi déposer une image ici."));

        let received = self.waiting.as_ref().map(Receiver::try_recv)?;
        if matches!(received, Err(TryRecvError::Empty)) {
            return None;
        }
        self.waiting = None;
        let prepared = received.ok()?;
        self.problem = prepared.is_none().then_some("Cette image ne peut pas être lue.");
        prepared
    }

    /// Le choix et la réduction prennent du temps : ils se font hors du fil de l'interface.
    fn start(&mut self, ui: &Ui, choose: impl FnOnce() -> Option<PathBuf> + Send + 'static) {
        let (sender, receiver) = channel();
        self.waiting = Some(receiver);
        self.problem = None;
        let ctx = ui.ctx().clone();
        std::thread::spawn(move || {
            if let Some(path) = choose() {
                // La boîte a pu être fermée entre-temps : personne n'attend plus.
                let _ = sender.send(std::fs::read(path).ok().and_then(|bytes| prepare(&bytes)));
            }
            drop(sender);
            ctx.request_repaint();
        });
    }
}

/// Carré centré de 640 pixels, assez compressé pour passer.
fn prepare(bytes: &[u8]) -> Prepared {
    let picture = image::load_from_memory(bytes).ok()?;
    let side = picture.width().min(picture.height());
    let square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    let small = square.resize_exact(SIDE.min(side), SIDE.min(side), FilterType::Lanczos3).to_rgb8();
    [90, 80, 65, 50, 35].into_iter().find_map(|quality| {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, quality).encode_image(&small).ok()?;
        (jpeg.len() <= MAX_BYTES).then(|| jpeg.into())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepare_une_image_que_spotify_accepte() {
        // Du bruit : ce qui se compresse le plus mal.
        let mut seed = 7_u32;
        let noise = image::RgbImage::from_fn(1200, 800, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            image::Rgb([(seed >> 24) as u8, (seed >> 16) as u8, (seed >> 8) as u8])
        });
        let mut png = std::io::Cursor::new(Vec::new());
        noise.write_to(&mut png, image::ImageFormat::Png).unwrap();
        let jpeg = prepare(png.get_ref()).unwrap();
        assert!(jpeg.len() <= MAX_BYTES);
        assert_eq!(image::load_from_memory(&jpeg).unwrap().width(), SIDE);
        assert!(prepare(b"rien").is_none());
    }
}
