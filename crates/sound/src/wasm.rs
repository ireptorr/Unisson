//! Portes ouvertes au fil audio du navigateur. Tout y est nombre, donc rien à encoder.

use std::cell::RefCell;

use crate::{BANDS, Frame, Sound};

const BLOCK: usize = 128;

struct Room {
    sound: Sound,
    /// Gauche puis droite, comme le navigateur les range.
    input: [f32; BLOCK * 2],
    output: [f32; BLOCK * 2],
    gains: [f32; BANDS],
}

thread_local! {
    static ROOM: RefCell<Option<Room>> = const { RefCell::new(None) };
}

fn with<T: Default>(act: impl FnOnce(&mut Room) -> T) -> T {
    ROOM.with_borrow_mut(|room| room.as_mut().map(act).unwrap_or_default())
}

fn number(value: f32) -> Option<f32> {
    value.is_finite().then_some(value)
}

#[unsafe(no_mangle)]
extern "C" fn open(rate: f32) {
    let room = Room { sound: Sound::new(rate), input: [0.0; BLOCK * 2], output: [0.0; BLOCK * 2], gains: [0.0; BANDS] };
    ROOM.with_borrow_mut(|place| *place = Some(room));
}

#[unsafe(no_mangle)]
extern "C" fn input() -> usize {
    with(|room| room.input.as_ptr() as usize)
}

#[unsafe(no_mangle)]
extern "C" fn output() -> usize {
    with(|room| room.output.as_ptr() as usize)
}

#[unsafe(no_mangle)]
extern "C" fn process() {
    with(|room| {
        let input: [Frame; BLOCK] = std::array::from_fn(|at| [room.input[at], room.input[BLOCK + at]]);
        let mut output = [[0.0; 2]; BLOCK];
        room.sound.process(&input, &mut output);
        for (at, [left, right]) in output.into_iter().enumerate() {
            room.output[at] = left;
            room.output[BLOCK + at] = right;
        }
    });
}

#[unsafe(no_mangle)]
extern "C" fn transition(crossfade: f32, gapless: bool) {
    with(|room| room.sound.set_transition(crossfade, gapless));
}

#[unsafe(no_mangle)]
extern "C" fn band(index: usize, gain: f32) {
    with(|room| {
        if let Some(place) = room.gains.get_mut(index) {
            *place = gain;
        }
        room.sound.set_equalizer(true, room.gains);
    });
}

#[unsafe(no_mangle)]
extern "C" fn mono(on: bool) {
    with(|room| room.sound.set_mono(on));
}

/// `NaN` laisse chaque titre à son volume.
#[unsafe(no_mangle)]
extern "C" fn level(lufs: f32) {
    with(|room| room.sound.set_level(number(lufs)));
}

#[unsafe(no_mangle)]
extern "C" fn volume(volume: f32) {
    with(|room| room.sound.set_volume(volume));
}

#[unsafe(no_mangle)]
extern "C" fn freeze(on: bool) {
    with(|room| room.sound.freeze(on));
}

#[unsafe(no_mangle)]
extern "C" fn flow(on: bool) {
    with(|room| room.sound.flow(on));
}

#[unsafe(no_mangle)]
extern "C" fn end() {
    with(|room| room.sound.end());
}

#[unsafe(no_mangle)]
extern "C" fn cut() {
    with(|room| room.sound.cut());
}

#[unsafe(no_mangle)]
extern "C" fn begin(known: f32) {
    with(|room| room.sound.begin(number(known)));
}

/// Volume déjà mesuré du titre en cours.
#[unsafe(no_mangle)]
extern "C" fn known(lufs: f32) {
    with(|room| room.sound.set_known(lufs));
}

#[unsafe(no_mangle)]
extern "C" fn seek() {
    with(|room| room.sound.seek());
}

/// Vitesse à demander au lecteur pour les `left` secondes qui restent.
#[unsafe(no_mangle)]
extern "C" fn pace(left: f32) -> f32 {
    with(|room| room.sound.choose_pace(left))
}

#[unsafe(no_mangle)]
extern "C" fn lead() -> f32 {
    with(|room| room.sound.lead())
}

#[unsafe(no_mangle)]
extern "C" fn loudness() -> f32 {
    with(|room| room.sound.measured().0)
}

#[unsafe(no_mangle)]
extern "C" fn listened() -> f32 {
    with(|room| room.sound.measured().1)
}
