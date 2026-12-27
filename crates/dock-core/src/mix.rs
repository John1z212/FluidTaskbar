//! Colours the user mixes: ten bits for each of red, green and blue, 1.07 billion in all.

use serde_json::{Value, json};

/// The largest value of a part.
pub const FULL: u16 = 1023;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Colour(pub [u16; 3]);

/// A colour as it is mixed: hue, how strong it is and how bright, each from 0 to 1.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Mix {
    pub hue: f32,
    pub strong: f32,
    pub bright: f32,
}

impl Colour {
    /// The nearest one, of parts from 0 to 1.
    pub fn near(parts: [f32; 3]) -> Self {
        Self(parts.map(|part| (part.clamp(0.0, 1.0) * f32::from(FULL)).round() as u16))
    }

    pub fn parts(self) -> [f32; 3] {
        self.0.map(|part| f32::from(part) / f32::from(FULL))
    }

    pub fn read(value: &Value) -> Option<Self> {
        let part = |n: usize| value.get(n)?.as_u64().filter(|part| *part <= FULL.into()).map(|part| part as u16);
        let colour = Self([part(0)?, part(1)?, part(2)?]);
        value.as_array().is_some_and(|all| all.len() == 3).then_some(colour)
    }

    pub fn write(self) -> Value {
        json!(self.0)
    }
}

impl Mix {
    /// A grey has no hue of its own, and gets this one.
    pub fn of([r, g, b]: [f32; 3], hue: f32) -> Self {
        let (most, least) = (r.max(g).max(b), r.min(g).min(b));
        let wide = most - least;
        let sixth = if wide <= 0.0 {
            return Self { hue, strong: 0.0, bright: most };
        } else if most == r {
            ((g - b) / wide).rem_euclid(6.0)
        } else if most == g {
            (b - r) / wide + 2.0
        } else {
            (r - g) / wide + 4.0
        };
        Self { hue: sixth / 6.0, strong: wide / most, bright: most }
    }

    pub fn parts(self) -> [f32; 3] {
        let part = |shift: f32| {
            let away = (self.hue * 6.0 + shift).rem_euclid(6.0);
            let pure = ((away - 3.0).abs() - 1.0).clamp(0.0, 1.0);
            self.bright * (1.0 + (pure - 1.0) * self.strong)
        };
        [part(0.0), part(4.0), part(2.0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_the_same_after_it_was_mixed_again() {
        for r in (0..=FULL).step_by(93) {
            for g in (0..=FULL).step_by(31) {
                for b in (0..=FULL).step_by(341) {
                    let colour = Colour([r, g, b]);
                    assert_eq!(Colour::near(Mix::of(colour.parts(), 0.3).parts()), colour);
                }
            }
        }
    }

    #[test]
    fn hues_go_from_red_over_green_and_blue_back_to_red() {
        let pure = |hue| Colour::near(Mix { hue, strong: 1.0, bright: 1.0 }.parts()).0;
        assert_eq!(
            [0.0, 1.0 / 3.0, 2.0 / 3.0, 1.0].map(pure),
            [[1023, 0, 0], [0, 1023, 0], [0, 0, 1023], [1023, 0, 0]]
        );
        assert_eq!(pure(1.0 / 6.0), [1023, 1023, 0]);
        assert_eq!(Mix::of([0.5; 3], 0.7), Mix { hue: 0.7, strong: 0.0, bright: 0.5 }, "a grey keeps the hue");
        assert_eq!(Mix::of([0.0; 3], 0.7).bright, 0.0);
    }

    #[test]
    fn only_whole_colours_are_read() {
        let colour = Colour([1, 512, 1023]);
        assert_eq!(Colour::read(&colour.write()), Some(colour));
        for bad in [
            json!([1, 2]),
            json!([1, 2, 3, 4]),
            json!([0, 0, 1024]),
            json!([-1, 0, 0]),
            json!("red"),
            json!([1.5, 0, 0]),
        ] {
            assert_eq!(Colour::read(&bad), None, "{bad}");
        }
    }
}
