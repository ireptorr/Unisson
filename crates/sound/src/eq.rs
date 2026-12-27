use crate::Frame;

/// Les six curseurs de l'appli Spotify.
pub const BANDS: usize = 6;
const FREQUENCIES: [f32; BANDS] = [60.0, 150.0, 400.0, 1000.0, 2400.0, 15_000.0];
const WIDTH: f32 = 0.9;

/// Filtre du second ordre, d'après les formules de Robert Bristow-Johnson.
#[derive(Clone, Copy, Default)]
pub struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    past: [[f64; 2]; 2],
}

impl Filter {
    pub fn new(b: [f64; 3], a: [f64; 3]) -> Self {
        Self { b: b.map(|value| value / a[0]), a: [a[1] / a[0], a[2] / a[0]], past: [[0.0; 2]; 2] }
    }

    fn tune(&mut self, other: Self) {
        (self.b, self.a) = (other.b, other.a);
    }

    pub fn next(&mut self, side: usize, x: f64) -> f64 {
        let past = &mut self.past[side];
        let y = self.b[0] * x + past[0];
        past[0] = self.b[1] * x - self.a[0] * y + past[1];
        past[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

fn band(index: usize, gain: f32, rate: f32) -> Filter {
    let a = 10.0_f64.powf(f64::from(gain) / 40.0);
    let w = std::f64::consts::TAU * f64::from(FREQUENCIES[index]) / f64::from(rate);
    let (sin, cos) = w.sin_cos();
    if index > 0 && index + 1 < BANDS {
        let alpha = sin / (2.0 * f64::from(WIDTH));
        return Filter::new([1.0 + alpha * a, -2.0 * cos, 1.0 - alpha * a], [1.0 + alpha / a, -2.0 * cos, 1.0 - alpha / a]);
    }
    // Aux deux bouts, une étagère : grave en bas, aigu en haut.
    let side = if index == 0 { 1.0 } else { -1.0 };
    let slope = sin * std::f64::consts::SQRT_2 * a.sqrt();
    let (up, down) = (a + 1.0, a - 1.0);
    Filter::new(
        [a * (up - side * down * cos + slope), side * 2.0 * a * (down - side * up * cos), a * (up - side * down * cos - slope)],
        [up + side * down * cos + slope, -side * 2.0 * (down + side * up * cos), up + side * down * cos - slope],
    )
}

pub struct Equalizer {
    rate: f32,
    wanted: [f32; BANDS],
    gains: [f32; BANDS],
    filters: [Filter; BANDS],
}

impl Equalizer {
    pub fn new(rate: f32) -> Self {
        Self { rate, wanted: [0.0; BANDS], gains: [0.0; BANDS], filters: std::array::from_fn(|index| band(index, 0.0, rate)) }
    }

    pub fn set(&mut self, gains: [f32; BANDS]) {
        self.wanted = gains.map(|gain| gain.clamp(-12.0, 12.0));
    }

    pub fn next(&mut self, frame: Frame) -> Frame {
        if self.gains == [0.0; BANDS] {
            return frame;
        }
        let mut both = frame.map(f64::from);
        for (filter, gain) in self.filters.iter_mut().zip(self.gains) {
            if gain != 0.0 {
                both = [filter.next(0, both[0]), filter.next(1, both[1])];
            }
        }
        #[allow(clippy::cast_possible_truncation)]
        both.map(|value| value as f32)
    }

    /// Une fois par bloc : les curseurs glissent vers leur nouvelle place.
    pub fn settle(&mut self) {
        for index in 0..BANDS {
            let (now, wanted) = (self.gains[index], self.wanted[index]);
            if now == wanted {
                continue;
            }
            self.gains[index] = if (wanted - now).abs() < 0.05 { wanted } else { now + (wanted - now) * 0.08 };
            self.filters[index].tune(band(index, self.gains[index], self.rate));
        }
    }
}
