use std::f64::consts::PI;

use crate::loudness::Loudness;
use crate::{FASTEST, Frame, LOADING, LONGEST_FADE};

/// Points de la courbe d'interpolation de chaque côté d'un échantillon.
const REACH: usize = 16;
const PHASES: usize = 512;

/// La réserve d'un titre. Elle le rejoue à sa vitesse d'origine quand le lecteur a pris de l'avance.
pub struct Deck {
    ring: Vec<Frame>,
    /// Échantillons écrits, et place de la lecture, depuis le début du titre.
    written: u64,
    read: f64,
    step: f64,
    flowing: bool,
    /// Le premier son n'est pas encore arrivé.
    silent: bool,
    ended: bool,
    started: bool,
    fade: f32,
    fade_step: f32,
    gain: f32,
    wanted_gain: f32,
    rate: f32,
    curve: Vec<f32>,
    pub loudness: Loudness,
}

/// Sinus cardinal fenêtré, pour toutes les fractions d'échantillon.
fn curve() -> Vec<f32> {
    let mut curve = Vec::with_capacity((PHASES + 1) * REACH * 2);
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    for phase in 0..=PHASES {
        let fraction = phase as f64 / PHASES as f64;
        for tap in 0..REACH * 2 {
            let x = tap as f64 - (REACH as f64 - 1.0) - fraction;
            let window = 0.42 + 0.5 * (PI * x / REACH as f64).cos() + 0.08 * (2.0 * PI * x / REACH as f64).cos();
            let sinc = if x.abs() < 1e-9 { 1.0 } else { (PI * x).sin() / (PI * x) };
            curve.push((sinc * if x.abs() >= REACH as f64 { 0.0 } else { window }) as f32);
        }
    }
    curve
}

impl Deck {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    pub fn new(rate: f32) -> Self {
        let longest = (LONGEST_FADE + LOADING) * FASTEST + 2.0;
        Self {
            ring: vec![[0.0; 2]; ((longest * rate) as usize).next_power_of_two()],
            written: 0,
            read: 0.0,
            step: 1.0,
            flowing: false,
            silent: true,
            ended: true,
            started: false,
            fade: 1.0,
            fade_step: 0.0,
            gain: 1.0,
            wanted_gain: 1.0,
            rate,
            curve: curve(),
            loudness: Loudness::new(rate),
        }
    }

    pub fn reset(&mut self, known: Option<f32>) {
        self.clear();
        self.ended = false;
        self.started = false;
        self.flowing = false;
        self.silent = true;
        self.fade = 1.0;
        self.fade_step = 0.0;
        self.step = 1.0;
        self.gain = 0.0;
        self.loudness.reset(known);
    }

    pub fn clear(&mut self) {
        self.silent = true;
        self.written = 0;
        self.read = 0.0;
    }

    fn at(&self, index: i64) -> Frame {
        match u64::try_from(index) {
            #[allow(clippy::cast_possible_truncation)]
            Ok(index) if index < self.written => self.ring[index as usize & (self.ring.len() - 1)],
            _ => [0.0; 2],
        }
    }

    pub fn flow(&mut self, flowing: bool) {
        self.flowing = flowing;
        if flowing {
            self.silent = false;
            return;
        }
        // Entre l'arrêt du lecteur et sa nouvelle, il a rendu quelques blocs de silence.
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let floor = self.read.ceil() as u64;
        while self.written > floor && self.ring[(self.written - 1) as usize & (self.ring.len() - 1)] == [0.0; 2] {
            self.written -= 1;
        }
    }

    pub fn end(&mut self) {
        self.flow(false);
        self.ended = true;
    }

    pub fn write(&mut self, input: &[Frame]) {
        if self.ended || (!self.flowing || self.silent) && input.iter().all(|frame| *frame == [0.0; 2]) {
            return;
        }
        self.silent = false;
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, clippy::cast_sign_loss)]
        for frame in input {
            // Pleine, la réserve garde le plus ancien : c'est lui qui va s'entendre.
            if self.written - self.read as u64 >= self.ring.len() as u64 - REACH as u64 {
                break;
            }
            let mask = self.ring.len() - 1;
            self.ring[self.written as usize & mask] = *frame;
            self.written += 1;
        }
        self.loudness.hear(input);
    }

    pub fn set_step(&mut self, step: f64) {
        self.step = step;
    }

    pub fn set_gain(&mut self, gain: f32) {
        self.wanted_gain = gain;
        if self.gain == 0.0 {
            self.gain = gain;
        }
    }

    /// Ce qui reste à entendre, compté en échantillons de sortie.
    #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
    pub fn waiting(&self) -> f32 {
        ((self.written as f64 - self.read) / self.step).max(0.0) as f32
    }

    pub fn ready(&self) -> bool {
        self.written > 0 && (self.ended || self.step >= 1.0 || self.waiting() > 4.0 * 128.0)
    }

    pub fn started(&self) -> bool {
        self.started
    }

    pub fn fading(&self) -> bool {
        self.fade_step < 0.0
    }

    /// Il n'a plus rien à dire.
    pub fn over(&self) -> bool {
        self.fade <= 0.0 && self.fading() || self.ended && self.waiting() < 1.0
    }

    pub fn start(&mut self, fade_in: f32) {
        self.started = true;
        if fade_in >= 1.0 {
            self.fade = 0.0;
            self.fade_step = 1.0 / fade_in;
        }
    }

    pub fn fade_out(&mut self, length: f32) {
        self.fade_step = -1.0 / length.max(1.0);
    }

    pub fn read(&mut self) -> Frame {
        if !self.started {
            return [0.0; 2];
        }
        #[allow(clippy::cast_precision_loss)]
        let after = self.written as f64 - self.read;
        #[allow(clippy::cast_precision_loss)]
        let short = self.step < 1.0 && !self.ended && after <= REACH as f64;
        if after < 1.0 || short {
            return [0.0; 2];
        }
        let raw = self.sample();
        self.read += self.step;
        self.fade = (self.fade + self.fade_step).clamp(0.0, 1.0);
        if self.fade >= 1.0 && self.fade_step > 0.0 {
            self.fade_step = 0.0;
        }
        // Au plus 3 dB par seconde : une mesure qui se précise ne s'entend pas.
        let most = 1.0 + 0.35 / self.rate;
        self.gain = self.wanted_gain.clamp(self.gain / most, self.gain * most);
        // Puissance constante : le milieu du fondu ne creuse pas.
        let gain = self.gain * if self.fade >= 1.0 { 1.0 } else { (self.fade * std::f32::consts::FRAC_PI_2).sin() };
        [raw[0] * gain, raw[1] * gain]
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss, clippy::cast_sign_loss)]
    fn sample(&self) -> Frame {
        let whole = self.read.floor();
        let fraction = (self.read - whole) * PHASES as f64;
        let whole = whole as i64;
        if self.step >= 1.0 && fraction < 1e-6 {
            return self.at(whole);
        }
        let (phase, between) = (fraction as usize, fraction.fract() as f32);
        let width = REACH * 2;
        let (now, next) = (&self.curve[phase * width..][..width], &self.curve[(phase + 1) * width..][..width]);
        let mut sum = [0.0; 2];
        for (tap, (now, next)) in now.iter().zip(next).enumerate() {
            let weight = now + (next - now) * between;
            let frame = self.at(whole + tap as i64 - (REACH as i64 - 1));
            sum[0] += frame[0] * weight;
            sum[1] += frame[1] * weight;
        }
        sum
    }
}
