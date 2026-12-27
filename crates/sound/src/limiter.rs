use crate::Frame;

/// Empêche un son renforcé de saturer. Sous le plafond, il ne change rien.
pub struct Limiter {
    line: Vec<Frame>,
    peaks: Vec<f32>,
    at: usize,
    gain: f32,
    attack: f32,
    release: f32,
}

const CEILING: f32 = 0.99;
const AHEAD: f32 = 0.003;

impl Limiter {
    pub fn new(rate: f32) -> Self {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let length = (AHEAD * rate) as usize;
        #[allow(clippy::cast_precision_loss)]
        let attack = 1.0 - (-6.0 / length as f32).exp();
        Self {
            line: vec![[0.0; 2]; length],
            peaks: vec![0.0; length],
            at: 0,
            gain: 1.0,
            attack,
            release: 1.0 - (-1.0 / (0.12 * rate)).exp(),
        }
    }

    pub fn next(&mut self, frame: Frame) -> Frame {
        let late = std::mem::replace(&mut self.line[self.at], frame);
        self.peaks[self.at] = frame[0].abs().max(frame[1].abs());
        self.at = (self.at + 1) % self.line.len();
        // La musique ordinaire frôle 1 : le lecteur la laisse passer, nous aussi.
        let peak = self.peaks.iter().copied().fold(0.0, f32::max);
        let wanted = if peak > 1.0 { CEILING / peak } else { 1.0 };
        self.gain += (wanted - self.gain) * if wanted < self.gain { self.attack } else { self.release };
        if self.gain > 0.9999 {
            return late;
        }
        late.map(|value| (value * self.gain).clamp(-1.0, 1.0))
    }
}
