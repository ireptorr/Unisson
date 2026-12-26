const BURST: f64 = 40.0;
const PER_MS: f64 = 8.0 / 1000.0;

/// Seau à jetons : tolère une rafale, freine un client qui boucle.
pub struct Limiter {
    tokens: f64,
    refilled: u64,
}

impl Limiter {
    pub fn new(now: u64) -> Self {
        Self { tokens: BURST, refilled: now }
    }

    #[allow(clippy::cast_precision_loss)]
    pub fn allow(&mut self, now: u64) -> bool {
        let gained = now.saturating_sub(self.refilled) as f64 * PER_MS;
        self.tokens = (self.tokens + gained).min(BURST);
        self.refilled = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}
