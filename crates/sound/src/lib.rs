//! Ce que le son traverse entre le lecteur de Spotify et la carte son.
//!
//! Le navigateur déchiffre et décode ; ce code reçoit des échantillons par blocs de 128 et en rend autant.
//! Il ne garde jamais plus que les quelques secondes du fondu, en mémoire. Compilé en WebAssembly par
//! `crates/core/build.rs`, il tourne dans le fil audio du navigateur : ni allocation, ni verrou une fois lancé.

mod deck;
mod eq;
mod limiter;
mod loudness;
#[cfg(target_arch = "wasm32")]
mod wasm;

use deck::Deck;
pub use eq::BANDS;
use eq::Equalizer;
use limiter::Limiter;
pub use loudness::Loudness;

pub type Frame = [f32; 2];

/// Fondu le plus long que l'on propose, comme Spotify.
pub const LONGEST_FADE: f32 = 12.0;
/// Ce que met au plus le titre suivant à arriver après la fin du précédent.
pub const LOADING: f32 = 1.5;
/// Accélération la plus forte demandée au lecteur. Au-delà, l'aigu audible se perdrait en route.
pub const FASTEST: f32 = 1.08;
/// Volume supposé d'un titre jamais entendu, en LUFS.
const USUAL: f32 = -9.0;
/// Un titre passé à la main s'éteint en un souffle plutôt que net.
const CUT: f32 = 0.06;
const PAUSE: f32 = 0.012;

/// Avance à prendre pour que le titre suivant commence avant la fin de celui-ci.
fn wanted_lead(crossfade: f32, gapless: bool) -> f32 {
    if crossfade > 0.0 {
        crossfade + LOADING
    } else if gapless {
        LOADING
    } else {
        0.0
    }
}

/// Vitesse à demander au lecteur pour finir `left` secondes de musique avec l'avance voulue.
/// `Sound` la compense exactement : l'oreille entend la vitesse et la hauteur d'origine.
fn pace(left: f32, lead: f32, crossfade: f32, gapless: bool) -> f32 {
    let missing = wanted_lead(crossfade, gapless) - lead;
    // Trop court pour un fondu : on n'y touche pas.
    if missing <= 0.0 || left < 4.0 {
        return 1.0;
    }
    let useful = (left - missing).max(left / FASTEST);
    left / useful
}

fn decibels(gain: f32) -> f32 {
    10.0_f32.powf(gain / 20.0)
}

pub struct Sound {
    rate: f32,
    /// Celui qui reçoit le lecteur, puis celui qui finit.
    decks: [Deck; 2],
    writing: usize,
    crossfade: f32,
    gapless: bool,
    frozen: bool,
    /// 1 quand le son sort, 0 en pause ; entre les deux, le temps d'éviter un claquement.
    open: f32,
    volume: f32,
    heard_volume: f32,
    mono: bool,
    /// Volume visé pour tous les titres, en LUFS.
    level: Option<f32>,
    equalizer: Equalizer,
    limiter: Limiter,
}

impl Sound {
    pub fn new(rate: f32) -> Self {
        Self {
            rate,
            decks: [Deck::new(rate), Deck::new(rate)],
            writing: 0,
            crossfade: 0.0,
            gapless: false,
            frozen: false,
            open: 1.0,
            volume: 1.0,
            heard_volume: 1.0,
            mono: false,
            level: None,
            equalizer: Equalizer::new(rate),
            limiter: Limiter::new(rate),
        }
    }

    pub fn set_transition(&mut self, crossfade: f32, gapless: bool) {
        self.crossfade = crossfade.clamp(0.0, LONGEST_FADE);
        self.gapless = gapless;
    }

    pub fn set_equalizer(&mut self, on: bool, gains: [f32; BANDS]) {
        self.equalizer.set(if on { gains } else { [0.0; BANDS] });
    }

    pub fn set_mono(&mut self, mono: bool) {
        self.mono = mono;
    }

    pub fn set_level(&mut self, level: Option<f32>) {
        self.level = level;
    }

    pub fn set_volume(&mut self, volume: f32) {
        self.volume = volume.clamp(0.0, 1.0);
    }

    /// Pause ou reprise : ce qui attend dans la réserve attend aussi.
    pub fn freeze(&mut self, frozen: bool) {
        self.frozen = frozen;
    }

    /// Vrai quand le lecteur joue. Faux, ses silences ne sont pas de la musique.
    pub fn flow(&mut self, flowing: bool) {
        self.decks[self.writing].flow(flowing);
    }

    /// Le titre en cours est allé à son terme : sa réserve finit de jouer.
    pub fn end(&mut self) {
        self.decks[self.writing].end();
    }

    /// L'utilisateur passe à autre chose.
    pub fn cut(&mut self) {
        for deck in &mut self.decks {
            // En pause, personne n'entendrait ce souffle avant la reprise.
            if self.open == 0.0 { deck.clear() } else { deck.fade_out(CUT * self.rate) }
        }
        self.decks[self.writing].end();
    }

    /// Un autre titre arrive. `known` est son volume s'il a déjà été mesuré.
    pub fn begin(&mut self, known: Option<f32>) {
        self.decks[self.writing].end();
        self.writing = 1 - self.writing;
        self.decks[self.writing].reset(known);
    }

    /// Déplacement dans le titre : la réserve ne vaut plus rien.
    pub fn seek(&mut self) {
        self.decks[1 - self.writing].clear();
        self.decks[self.writing].clear();
        self.decks[self.writing].start(PAUSE * self.rate);
    }

    /// Choisit la vitesse à demander au lecteur pour les `left` secondes de musique qui restent.
    pub fn choose_pace(&mut self, left: f32) -> f32 {
        // Ce que l'ancien titre fera encore attendre au nouveau est déjà de l'avance.
        let held = (self.decks[1 - self.writing].waiting() / self.rate - self.crossfade).max(0.0);
        let pace = pace(left, self.lead() + held, self.crossfade, self.gapless);
        self.set_pace(pace);
        pace
    }

    fn set_pace(&mut self, pace: f32) {
        self.decks[self.writing].set_step(1.0 / f64::from(pace.clamp(1.0, FASTEST)));
    }

    pub fn set_known(&mut self, lufs: f32) {
        self.decks[self.writing].loudness.set_known(lufs);
    }

    /// Musique du titre en cours reçue et pas encore entendue, en secondes.
    pub fn lead(&self) -> f32 {
        self.decks[self.writing].waiting() / self.rate
    }

    /// Volume mesuré du titre en cours, et sur combien de secondes.
    pub fn measured(&self) -> (f32, f32) {
        self.decks[self.writing].loudness.measured()
    }

    pub fn process(&mut self, input: &[Frame], output: &mut [Frame]) {
        self.decks[self.writing].write(input);
        let writing = self.writing;
        self.meet();
        for deck in &mut self.decks {
            let gain = self.level.map_or(0.0, |level| level - deck.loudness.known().unwrap_or(USUAL));
            deck.set_gain(decibels(gain.clamp(-18.0, 9.0)));
        }
        let step = 1.0 / (PAUSE * self.rate);
        for frame in output.iter_mut() {
            self.open = (self.open + if self.frozen { -step } else { step }).clamp(0.0, 1.0);
            if self.open == 0.0 {
                *frame = [0.0; 2];
                continue;
            }
            self.heard_volume += (self.volume - self.heard_volume) * 0.002;
            let mut sum = [0.0; 2];
            for deck in &mut self.decks {
                let heard = deck.read();
                sum[0] += heard[0];
                sum[1] += heard[1];
            }
            if self.mono {
                sum = [f32::midpoint(sum[0], sum[1]); 2];
            }
            let gain = self.open * self.heard_volume;
            let shaped = self.limiter.next(self.equalizer.next(sum));
            *frame = [shaped[0] * gain, shaped[1] * gain];
        }
        self.equalizer.settle();
        if self.decks[1 - writing].over() {
            self.decks[1 - writing].clear();
        }
    }

    /// Lance le nouveau titre au bon moment de la fin de l'ancien.
    fn meet(&mut self) {
        let (old, new) = (1 - self.writing, self.writing);
        if self.decks[new].started() || !self.decks[new].ready() {
            return;
        }
        let left = self.decks[old].waiting();
        if self.decks[old].over() || self.decks[old].fading() || left <= 0.0 {
            self.decks[new].start(0.0);
        } else if self.crossfade > 0.0 && left <= self.crossfade * self.rate {
            self.decks[new].start(left);
            self.decks[old].fade_out(left);
        }
    }
}

#[cfg(test)]
mod tests;
