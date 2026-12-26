//! Les pictogrammes des boutons, dessinés à la taille exacte demandée par Windows.

/// Points testés par côté de pixel, pour des bords lisses.
const SAMPLES: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Glyph {
    Previous,
    Play,
    Pause,
    Next,
}

impl Glyph {
    /// Coordonnées de 0 à 1, depuis le coin en haut à gauche.
    fn covers(self, x: f32, y: f32) -> bool {
        let bar = |left: f32, right: f32| (left..right).contains(&x) && (0.16..0.84).contains(&y);
        // Un triangle pointé vers la droite, de sa base à sa pointe.
        let triangle = |base: f32, tip: f32, x: f32| x >= base && (y - 0.5).abs() <= 0.36 * (tip - x) / (tip - base);
        match self {
            Self::Play => triangle(0.24, 0.88, x),
            Self::Pause => bar(0.22, 0.41) || bar(0.59, 0.78),
            Self::Next => triangle(0.16, 0.72, x) || bar(0.72, 0.84),
            Self::Previous => triangle(0.16, 0.72, 1.0 - x) || bar(0.16, 0.28),
        }
    }

    /// Opacité de chaque pixel, ligne par ligne.
    pub fn draw(self, side: usize) -> Vec<u8> {
        #[allow(clippy::cast_precision_loss)]
        let at = |pixel: usize, sample: usize| (pixel as f32 + (sample as f32 + 0.5) / SAMPLES as f32) / side as f32;
        let mut alpha = Vec::with_capacity(side * side);
        for y in 0..side {
            for x in 0..side {
                let points = (0..SAMPLES * SAMPLES).filter(|point| self.covers(at(x, point % SAMPLES), at(y, point / SAMPLES))).count();
                alpha.push(u8::try_from(points * 255 / (SAMPLES * SAMPLES)).unwrap_or(u8::MAX));
            }
        }
        alpha
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suivant_est_le_reflet_de_precedent() {
        let side = 20;
        let (next, previous) = (Glyph::Next.draw(side), Glyph::Previous.draw(side));
        for (next, previous) in next.chunks(side).zip(previous.chunks(side)) {
            assert!(next.iter().eq(previous.iter().rev()));
        }
    }

    #[test]
    fn lecture_pointe_vers_la_droite() {
        let side = 16;
        let filled = |column: usize| Glyph::Play.draw(side).chunks(side).filter(|line| line[column] > 0).count();
        assert!(filled(4) > filled(8) && filled(8) > filled(12) && filled(12) > 0);
    }

    #[test]
    fn la_pause_laisse_un_vide_entre_ses_barres() {
        let side = 16;
        let middle = &Glyph::Pause.draw(side)[side * side / 2..][..side];
        assert_eq!(middle[side / 2], 0);
        assert_eq!(middle[side * 3 / 10], u8::MAX);
        assert_eq!(middle[0], 0);
    }
}
