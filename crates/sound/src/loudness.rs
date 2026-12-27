use crate::Frame;
use crate::eq::Filter;

/// Un dixième de LU par case, de -70 à +10 LUFS.
const BINS: usize = 800;
/// Blocs de 400 ms qui se recouvrent aux trois quarts, comme le veut la norme UIT-R BS.1770.
const HOP: f32 = 0.1;
/// Assez entendu pour s'y fier.
const ENOUGH: f32 = 3.0;

/// Volume ressenti d'un titre, en LUFS.
pub struct Loudness {
    shelf: Filter,
    low_cut: Filter,
    rate: f32,
    sum: f64,
    count: f32,
    last: [f64; 4],
    blocks: usize,
    bins: Vec<u32>,
    stored: Option<f32>,
    now: Option<f32>,
}

impl Loudness {
    pub fn new(rate: f32) -> Self {
        // Les deux filtres de la norme, recalculés pour la fréquence de la carte son.
        let k = (std::f64::consts::PI * 1_681.974_450_955_53 / f64::from(rate)).tan();
        let (vh, q) = (10.0_f64.powf(3.999_843_853_973_35 / 20.0), 0.707_175_236_955_42);
        let vb = vh.powf(0.499_666_774_154_542);
        let shelf = Filter::new(
            [vh + vb * k / q + k * k, 2.0 * (k * k - vh), vh - vb * k / q + k * k],
            [1.0 + k / q + k * k, 2.0 * (k * k - 1.0), 1.0 - k / q + k * k],
        );
        let k = (std::f64::consts::PI * 38.135_470_876_024_4 / f64::from(rate)).tan();
        let q = 0.500_327_037_323_877;
        let a = [1.0 + k / q + k * k, 2.0 * (k * k - 1.0), 1.0 - k / q + k * k];
        let low_cut = Filter::new([a[0], -2.0 * a[0], a[0]], a);
        Self { shelf, low_cut, rate, sum: 0.0, count: 0.0, last: [0.0; 4], blocks: 0, bins: vec![0; BINS], stored: None, now: None }
    }

    pub fn reset(&mut self, stored: Option<f32>) {
        *self = Self {
            shelf: self.shelf,
            low_cut: self.low_cut,
            rate: self.rate,
            sum: 0.0,
            count: 0.0,
            last: [0.0; 4],
            blocks: 0,
            bins: std::mem::take(&mut self.bins),
            stored,
            now: None,
        };
        self.bins.fill(0);
    }

    pub fn set_known(&mut self, lufs: f32) {
        self.stored = Some(lufs);
    }

    pub fn hear(&mut self, input: &[Frame]) {
        for frame in input {
            for (side, value) in frame.iter().enumerate() {
                let shaped = self.shelf.next(side, f64::from(*value));
                let shaped = self.low_cut.next(side, shaped);
                self.sum += shaped * shaped;
            }
            self.count += 1.0;
            if self.count >= HOP * self.rate {
                self.block();
            }
        }
    }

    fn block(&mut self) {
        self.last[self.blocks % 4] = self.sum / f64::from(self.count);
        (self.sum, self.count) = (0.0, 0.0);
        self.blocks += 1;
        if self.blocks < 4 {
            return;
        }
        let power = self.last.iter().sum::<f64>() / 4.0;
        let level = -0.691 + 10.0 * power.max(1e-12).log10();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        if level >= -70.0 {
            self.bins[(((level + 70.0) * 10.0) as usize).min(BINS - 1)] += 1;
        }
        if self.blocks.is_multiple_of(10) {
            self.now = self.integrated();
        }
    }

    /// Moyenne des puissances au-dessus d'un seuil, en LUFS.
    #[allow(clippy::cast_precision_loss)]
    fn above(&self, floor: f64) -> Option<f64> {
        let (mut power, mut count) = (0.0, 0.0);
        for (bin, times) in self.bins.iter().enumerate() {
            let level = (bin as f64 + 0.5) / 10.0 - 70.0;
            if *times > 0 && level >= floor {
                power += f64::from(*times) * 10.0_f64.powf((level + 0.691) / 10.0);
                count += f64::from(*times);
            }
        }
        (count > 0.0).then(|| -0.691 + 10.0 * (power / count).log10())
    }

    fn integrated(&self) -> Option<f32> {
        let first = self.above(-70.0)?;
        #[allow(clippy::cast_possible_truncation)]
        self.above(first - 10.0).map(|level| level as f32)
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn measured(&self) -> (f32, f32) {
        (self.now.unwrap_or(f32::NAN), self.blocks as f32 * HOP)
    }

    /// Volume à retenir pour ce titre : celui d'une écoute passée, sinon ce qui s'est entendu jusqu'ici.
    pub fn known(&self) -> Option<f32> {
        self.stored.or(self.now.filter(|_| self.measured().1 >= ENOUGH))
    }
}
