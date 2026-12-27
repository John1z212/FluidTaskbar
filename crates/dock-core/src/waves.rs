//! What is heard, as a few columns that dance to it. A column answers to what is new in its own
//! part of the tones: sound that goes on lets it stand low, a beat makes it jump.

use std::f32::consts::TAU;

/// How many columns, and how many samples make up one look: enough to tell deep tones apart.
pub const COLUMNS: usize = 9;
const WINDOW: usize = 4096;
/// The deepest and the highest tone that counts.
const TONES: (f32, f32) = (55.0, 9000.0);
/// So loud is nothing, in decibels.
const SILENCE: f32 = -58.0;
/// So far below the loudest part a part is not worth showing.
const DEEP: f32 = 26.0;
/// High tones have less in them than the ear makes of them.
const TILT: f32 = 1.0;
/// How high a column stands while its part goes on as it was.
const STEADY: f32 = 0.35;
/// So much louder than it was, in decibels, is a whole column more.
const JUMP: f32 = 15.0;
/// How many seconds make up what a part was like.
const LATELY: f32 = 1.2;
/// How long a column takes on its way up, in seconds, and how quickly it falls, in parts of its
/// height a second.
const RISES: f32 = 0.05;
const FALLS: f32 = 2.4;

pub struct Waves {
    /// The samples of the transform that belong to each column.
    parts: [(usize, usize); COLUMNS],
    /// How much each sample counts, and the turns of the transform.
    fade: Vec<f32>,
    turns: Vec<(f32, f32)>,
    /// The latest samples, as in a ring.
    heard: Vec<f32>,
    at: usize,
    /// How loud each part was lately, and for how many seconds that is known.
    usual: [f32; COLUMNS],
    known: f32,
    levels: [f32; COLUMNS],
}

impl Waves {
    pub fn new(rate: f32) -> Self {
        let edge = |n: usize| {
            let hertz = TONES.0 * (TONES.1 / TONES.0).powf(n as f32 / COLUMNS as f32);
            ((hertz * WINDOW as f32 / rate).round() as usize).clamp(1, WINDOW / 2 - 1)
        };
        let turn = |n: usize, count: usize| TAU * n as f32 / count as f32;
        Self {
            parts: std::array::from_fn(|n| (edge(n), edge(n + 1).max(edge(n) + 1))),
            fade: (0..WINDOW).map(|n| 0.5 - 0.5 * turn(n, WINDOW).cos()).collect(),
            turns: (0..WINDOW / 2).map(|n| (-turn(n, WINDOW)).sin_cos()).collect(),
            heard: vec![0.0; WINDOW],
            at: 0,
            usual: [SILENCE; COLUMNS],
            known: 0.0,
            levels: [0.0; COLUMNS],
        }
    }

    pub fn hear(&mut self, sample: f32) {
        self.heard[self.at] = sample;
        self.at = (self.at + 1) % WINDOW;
    }

    /// How high the columns stand now, from 0 to 1, `dt` seconds after the last time.
    pub fn levels(&mut self, dt: f32) -> [f32; COLUMNS] {
        let (new, old) = self.heard.split_at(self.at);
        let mut real: Vec<f32> = old.iter().chain(new).zip(&self.fade).map(|(sample, fade)| sample * fade).collect();
        let mut imaginary = vec![0.0; WINDOW];
        transform(&mut real, &mut imaginary, &self.turns);
        let loud: [f32; COLUMNS] = std::array::from_fn(|n| {
            let (from, to) = self.parts[n];
            let power: f32 = (from..to).map(|k| real[k] * real[k] + imaginary[k] * imaginary[k]).sum();
            // A pure tone as loud as can be comes to about one.
            let whole = power * (4.0 / WINDOW as f32).powi(2);
            (10.0 * whole.max(1e-12).log10() + TILT * n as f32).max(SILENCE)
        });
        // At first there is little to go by, and it counts for more.
        self.known = (self.known + dt).min(LATELY);
        for (usual, loud) in self.usual.iter_mut().zip(loud) {
            // Where a song sets in, everything is new: that must not last.
            *usual = (*usual + (loud - *usual) * (dt / self.known).min(1.0)).max(loud - JUMP);
        }
        let nothing = (self.usual.iter().copied().fold(SILENCE, f32::max) - DEEP).max(SILENCE);
        for (n, level) in self.levels.iter_mut().enumerate() {
            let there = ((loud[n] - nothing) / DEEP).clamp(0.0, 1.0);
            let now = (there * (STEADY + (loud[n] - self.usual[n]) / JUMP)).clamp(0.0, 1.0);
            // Up in no time, and down as if it had some weight.
            *level = if now > *level {
                *level + (now - *level) * (1.0 - (-dt / RISES).exp())
            } else {
                now.max(*level - FALLS * dt)
            };
        }
        self.levels
    }
}

/// The Fourier transform, in place. The length is a power of two, `turns` half as many.
fn transform(real: &mut [f32], imaginary: &mut [f32], turns: &[(f32, f32)]) {
    let count = real.len();
    let bits = count.trailing_zeros();
    for n in 0..count {
        let other = n.reverse_bits() >> (usize::BITS - bits);
        if other > n {
            real.swap(n, other);
            imaginary.swap(n, other);
        }
    }
    let mut half = 1;
    while half < count {
        for start in (0..count).step_by(2 * half) {
            for k in 0..half {
                let (sin, cos) = turns[k * (turns.len() / half)];
                let (a, b) = (start + k, start + k + half);
                let (r, i) = (real[b] * cos - imaginary[b] * sin, real[b] * sin + imaginary[b] * cos);
                (real[b], imaginary[b]) = (real[a] - r, imaginary[a] - i);
                (real[a], imaginary[a]) = (real[a] + r, imaginary[a] + i);
            }
        }
        half *= 2;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(hertz: f32, loud: f32) -> [f32; COLUMNS] {
        let mut waves = Waves::new(48_000.0);
        (0..4800).for_each(|n| waves.hear(loud * (TAU * hertz * n as f32 / 48_000.0).sin()));
        waves.levels(0.03)
    }

    /// The columns 30 times a second while `sound` plays, given the second and the number of a sample.
    fn play(seconds: f32, mut sound: impl FnMut(f32, usize) -> f32) -> Vec<[f32; COLUMNS]> {
        let mut waves = Waves::new(48_000.0);
        let look = |n: usize| {
            (n * 1600..(n + 1) * 1600).for_each(|n| waves.hear(sound(n as f32 / 48_000.0, n)));
            waves.levels(1.0 / 30.0)
        };
        (0..(seconds * 30.0) as usize).map(look).collect()
    }

    /// Noise as even as it gets, the same on every run.
    fn noise() -> impl FnMut() -> f32 {
        let mut seed = 0x9E37_79B9_u32;
        move || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            seed as f32 / u32::MAX as f32 * 2.0 - 1.0
        }
    }

    #[test]
    fn a_tone_lifts_its_own_column_only() {
        for (hertz, column) in [(75.0, 0), (400.0, 3), (7000.0, 8)] {
            let levels = tone(hertz, 0.2);
            let highest = (0..COLUMNS).max_by(|a, b| levels[*a].total_cmp(&levels[*b])).unwrap();
            assert!(highest == column && levels[highest] > 0.1, "{hertz}: {levels:?}");
            let far = (0..COLUMNS).filter(|n| n.abs_diff(column) > 1).map(|n| levels[n]).fold(0.0, f32::max);
            assert_eq!(far, 0.0, "{hertz}: {levels:?}");
        }
    }

    #[test]
    fn a_beat_moves_its_own_columns_and_leaves_the_others() {
        // A deep drum twice a second under a steady chord in the middle.
        let sound = |t: f32, _| {
            let beat = t % 0.5;
            let chord: f32 = [440.0, 660.0, 1100.0].iter().map(|hertz| 0.1 * (TAU * hertz * t).sin()).sum();
            0.5 * (TAU * 70.0 * beat).sin() * (-beat * 14.0).exp() + chord
        };
        let all = play(6.0, sound).split_off(90);
        let swing = |n: usize| {
            let column = all.iter().map(|levels| levels[n]);
            column.clone().fold(0.0, f32::max) - column.fold(1.0, f32::min)
        };
        assert!(swing(0) > 0.5, "{}", swing(0));
        assert!((3..COLUMNS).all(|n| swing(n) < 0.15), "{:?}", (0..COLUMNS).map(swing).collect::<Vec<_>>());
    }

    #[test]
    fn sound_everywhere_does_not_lift_everything() {
        let mut noise = noise();
        let all = play(6.0, |_, _| 0.4 * noise());
        // Not even where it begins, but for a moment.
        let high = |levels: &&[f32; COLUMNS]| levels.iter().filter(|level| **level > 0.5).count() > COLUMNS / 2;
        assert!(all.iter().filter(high).count() < 15, "{}", all.iter().filter(high).count());
        assert!(all.last().unwrap().iter().all(|level| *level < 0.6), "{:?}", all.last());
    }

    #[test]
    fn louder_is_no_reason_to_dance_more() {
        let song = |loud: f32| play(5.0, move |t, _| loud * (TAU * 400.0 * t).sin() * (-(t % 0.5) * 9.0).exp());
        let mean = |all: Vec<[f32; COLUMNS]>| all[60..].iter().map(|levels| levels[3]).sum::<f32>() / 90.0;
        let (soft, loud) = (mean(song(0.1)), mean(song(0.8)));
        assert!((soft - loud).abs() < 0.05 && loud > 0.1, "{soft} {loud}");
    }

    #[test]
    fn silence_is_flat() {
        assert_eq!(tone(400.0, 0.0), [0.0; COLUMNS]);
        assert_eq!(tone(400.0, 0.0002), [0.0; COLUMNS]);
    }

    #[test]
    fn a_column_falls_slowly_and_to_nothing() {
        let mut waves = Waves::new(48_000.0);
        (0..WINDOW).for_each(|n| waves.hear(0.5 * (TAU * 400.0 * n as f32 / 48_000.0).sin()));
        let high = (0..9).map(|_| waves.levels(0.03)[3]).last().unwrap();
        (0..WINDOW).for_each(|_| waves.hear(0.0));
        let next = waves.levels(0.03)[3];
        assert!(next < high && next > high - 0.1, "{high} {next}");
        assert_eq!(waves.levels(1.0), [0.0; COLUMNS]);
    }
}
