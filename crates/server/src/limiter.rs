use std::time::Instant;

const BURST: f64 = 40.0;
const PER_SECOND: f64 = 8.0;

/// Seau à jetons : tolère une rafale, freine un client qui boucle.
pub struct Limiter {
    tokens: f64,
    refilled: Instant,
}

impl Limiter {
    pub fn new() -> Self {
        Self { tokens: BURST, refilled: Instant::now() }
    }

    pub fn allow(&mut self) -> bool {
        let now = Instant::now();
        let gained = now.duration_since(self.refilled).as_secs_f64() * PER_SECOND;
        self.tokens = (self.tokens + gained).min(BURST);
        self.refilled = now;
        if self.tokens < 1.0 {
            return false;
        }
        self.tokens -= 1.0;
        true
    }
}
