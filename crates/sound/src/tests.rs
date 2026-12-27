use std::f32::consts::TAU;

use super::*;

const RATE: f32 = 48_000.0;

/// Un lecteur de Spotify de laboratoire : une note par titre, jouée à la vitesse demandée.
struct Bench {
    sound: Sound,
    heard: Vec<Frame>,
}

impl Bench {
    fn new() -> Self {
        Self { sound: Sound::new(RATE), heard: Vec::new() }
    }

    fn blocks(&mut self, seconds: f32, mut note: impl FnMut(usize) -> f32) {
        let count = (seconds * RATE / 128.0).round() as usize;
        for block in 0..count {
            let input: Vec<Frame> = (0..128).map(|at| [note(block * 128 + at); 2]).collect();
            let mut output = [[0.0; 2]; 128];
            self.sound.process(&input, &mut output);
            self.heard.extend(output);
        }
    }

    /// Joue `seconds` de musique et rend l'avance prise.
    fn track(&mut self, frequency: f32, seconds: f32, pace: f32) {
        self.sound.begin(None);
        self.sound.set_pace(pace);
        self.sound.flow(true);
        self.blocks(seconds / pace, |at| 0.4 * (TAU * frequency * pace * at as f32 / RATE).sin());
        self.sound.end();
    }

    /// Force d'une note autour d'un instant.
    fn note(&self, frequency: f32, second: f32) -> f32 {
        let from = (second * RATE) as usize;
        let (mut real, mut imaginary) = (0.0, 0.0);
        for (at, frame) in self.heard[from..from + 4800].iter().enumerate() {
            let angle = TAU * frequency * at as f32 / RATE;
            real += frame[0] * angle.cos();
            imaginary += frame[0] * angle.sin();
        }
        (real * real + imaginary * imaginary).sqrt() / 2400.0
    }
}

#[test]
fn sans_reglage_le_son_ressort_intact() {
    let mut bench = Bench::new();
    bench.track(440.0, 2.0, 1.0);
    let expected = |at: usize| 0.4 * (TAU * 440.0 * at as f32 / RATE).sin();
    let late = (0.003 * RATE) as usize;
    // Le tout premier échantillon est nul : la musique démarre au suivant.
    let worst = (2000..90_000).map(|at| (bench.heard[at + late][0] - expected(at)).abs()).fold(0.0, f32::max);
    assert!(worst < 1e-3, "écart de {worst}");
    assert!(bench.sound.lead() < 0.01);
}

#[test]
fn l_avance_du_lecteur_ne_s_entend_pas() {
    let mut bench = Bench::new();
    bench.sound.set_transition(5.0, true);
    let pace = pace(100.0, 0.0, 5.0, true);
    assert!((1.06..1.08).contains(&pace), "{pace}");
    bench.track(1000.0, 100.0, pace);
    let lead = bench.sound.lead();
    assert!((lead - 6.5).abs() < 0.1, "avance de {lead}");
    // La note garde sa hauteur, et rien ne s'y ajoute.
    assert!((bench.note(1000.0, 50.0) - 0.4).abs() < 0.001);
    let power = bench.heard[2_400_000..2_404_800].iter().map(|frame| frame[0] * frame[0]).sum::<f32>() / 4800.0;
    assert!((power - 0.08).abs() < 0.0001, "{power}");
}

#[test]
fn deux_titres_se_croisent_vraiment() {
    let mut bench = Bench::new();
    bench.sound.set_transition(4.0, true);
    let pace = pace(80.0, 0.0, 4.0, true);
    bench.track(500.0, 80.0, pace);
    // Le second met une demi-seconde à charger.
    bench.blocks(0.5, |_| 0.0);
    bench.track(1500.0, 20.0, 1.0);
    let crossing = 80.0 - 4.0;
    assert!((bench.note(500.0, crossing - 0.5) - 0.4).abs() < 0.01 && bench.note(1500.0, crossing - 0.5) < 0.01);
    let middle = (bench.note(500.0, crossing + 2.0), bench.note(1500.0, crossing + 2.0));
    assert!((middle.0 - 0.283).abs() < 0.03 && (middle.1 - 0.283).abs() < 0.03, "{middle:?}");
    assert!(bench.note(500.0, crossing + 4.2) < 0.01 && (bench.note(1500.0, crossing + 4.2) - 0.4).abs() < 0.01);
}

#[test]
fn sans_fondu_deux_titres_s_enchainent_sans_blanc() {
    let mut bench = Bench::new();
    bench.sound.set_transition(0.0, true);
    bench.track(500.0, 40.0, pace(40.0, 0.0, 0.0, true));
    bench.blocks(0.7, |_| 0.0);
    bench.track(500.0, 5.0, 1.0);
    let quiet = bench.heard[4800..43 * 48_000].chunks(480).filter(|part| part.iter().all(|frame| frame[0].abs() < 0.2)).count();
    assert_eq!(quiet, 0, "un blanc entre les deux");
    // L'avance reste acquise pour la suite.
    assert!(bench.sound.lead() > 0.5);
}

#[test]
fn la_pause_garde_la_suite_et_le_saut_l_oublie() {
    let mut bench = Bench::new();
    bench.sound.set_transition(6.0, true);
    bench.track(700.0, 60.0, 1.05);
    let lead = bench.sound.lead();
    bench.sound.freeze(true);
    bench.blocks(3.0, |_| 0.0);
    assert!((bench.sound.lead() - lead).abs() < 0.05);
    assert_eq!(bench.heard.last().unwrap(), &[0.0; 2]);
    bench.sound.freeze(false);
    bench.blocks(0.5, |_| 0.0);
    let now = bench.heard.len() as f32 / RATE;
    assert!((bench.note(700.0, now - 0.2) - 0.4).abs() < 0.01);
    bench.sound.cut();
    bench.blocks(0.3, |_| 0.0);
    assert!(bench.note(700.0, now + 0.15) < 0.001);
}

#[test]
fn l_egaliseur_suit_ses_curseurs() {
    let level = |gains: [f32; BANDS], frequency: f32| {
        let mut bench = Bench::new();
        bench.sound.set_equalizer(true, gains);
        bench.sound.begin(None);
        bench.sound.flow(true);
        bench.blocks(1.5, |at| 0.1 * (TAU * frequency * at as f32 / RATE).sin());
        20.0 * (bench.note(frequency, 1.2) / 0.1).log10()
    };
    assert!((level([0.0, 0.0, 0.0, 12.0, 0.0, 0.0], 1000.0) - 12.0).abs() < 0.1);
    assert!((level([-12.0, 0.0, 0.0, 0.0, 0.0, 0.0], 20.0) + 12.0).abs() < 1.0);
    assert!((level([0.0, 0.0, 0.0, 0.0, 0.0, 8.0], 20_000.0) - 8.0).abs() < 2.0);
    assert!(level([12.0, 0.0, 0.0, 0.0, 0.0, 0.0], 5000.0).abs() < 0.2);
}

#[test]
fn un_son_pousse_a_fond_ne_sature_pas() {
    let mut bench = Bench::new();
    bench.sound.set_equalizer(true, [12.0; BANDS]);
    bench.sound.begin(None);
    bench.sound.flow(true);
    bench.blocks(2.0, |at| 0.9 * (TAU * 1000.0 * at as f32 / RATE).sin());
    let peak = bench.heard[48_000..].iter().map(|frame| frame[0].abs()).fold(0.0, f32::max);
    assert!((0.9..=1.0).contains(&peak), "{peak}");
}

#[test]
fn deux_titres_finissent_au_meme_volume() {
    let mut meter = Loudness::new(RATE);
    // Référence de la norme : cette note vaut -23 LUFS.
    let note: Vec<Frame> = (0..48_000 * 5).map(|at| [0.0708 * (TAU * 997.0 * at as f32 / RATE).sin(); 2]).collect();
    meter.hear(&note);
    assert!((meter.measured().0 + 23.0).abs() < 0.2, "{:?}", meter.measured());

    let settled = |loud: f32| {
        let mut bench = Bench::new();
        bench.sound.set_level(Some(-14.0));
        bench.sound.begin(None);
        bench.sound.flow(true);
        bench.blocks(12.0, |at| loud * (TAU * 997.0 * at as f32 / RATE).sin());
        bench.note(997.0, 11.0)
    };
    let (quiet, loud) = (settled(0.1), settled(0.6));
    assert!((quiet - loud).abs() < 0.01 && (loud - 0.2).abs() < 0.02, "{quiet} {loud}");
}
