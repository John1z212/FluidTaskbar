//! The way of a window into its icon on the dock, and back out.

use crate::{geometry::Rect, spring::Spring};

choices! {
    Style {
        /// It becomes a drop of glass.
        Drop "drop" "Giọt kính" "Glass drop",
        /// It is drawn into the dock like a cloth.
        Pull "pull" "Hút vào dock" "Slide into the dock",
        /// It shrinks a little and fades.
        Fade "fade" "Mờ dần" "Fade out",
        /// Windows does it.
        Windows "windows" "Của Windows" "Same as Windows",
    }
}

/// What to draw at one moment, in screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
    /// 0 is the window's own corners, 1 a circle or a capsule.
    pub round: f32,
    /// From the picture to clear glass.
    pub glass: f32,
    pub alpha: f32,
}

/// `way` runs from 0, the window, to this at the icon.
const FULL: f32 = 100.0;
/// Close enough to the icon that nobody sees the rest.
const NEAR: f32 = 0.8;
/// The window can take over from its picture this early: what is left is a pixel or two.
const LANDED: f32 = 2.0;
/// Critically damped, so it never swings past an end.
const SPEED: f32 = 16.5;
/// It sets off with this part of the speed that would carry it past the end. From a stand
/// the first frames show next to nothing, which feels like a late answer.
const PUSH: f32 = 0.3;
/// The parts of its size a drop gains in length and loses in width as it falls.
const LONGER: f32 = 0.30;
const THINNER: f32 = 0.16;

/// One way for everything, so that turning around midway never jumps.
#[derive(Clone, Debug)]
pub struct Flight {
    pub window: Rect,
    icon: Rect,
    pub style: Style,
    way: Spring,
}

impl Flight {
    /// `opening` is out of the icon.
    pub fn new(window: Rect, icon: Rect, style: Style, opening: bool) -> Self {
        let (from, target) = if opening { (FULL, 0.0) } else { (0.0, FULL) };
        let v = (target - from) * SPEED * PUSH;
        Self { window, icon, style, way: Spring { x: from, v, target, k: SPEED * SPEED, c: 2.0 * SPEED } }
    }

    /// Moves on by `dt` seconds.
    pub fn step(&mut self, dt: f32) {
        self.step_fast(dt, 1.0);
    }

    /// The same, `fast` times as fast.
    pub fn step_fast(&mut self, dt: f32, fast: f32) {
        self.way.step_fast(dt, fast);
        self.way.x = self.way.x.clamp(0.0, FULL);
        if self.is_over() {
            self.way.snap(self.way.target);
        }
    }

    /// Back to where it came from.
    pub fn turn(&mut self) {
        self.way.target = FULL - self.way.target;
    }

    /// Whether the window is coming out.
    pub fn is_opening(&self) -> bool {
        self.way.target == 0.0
    }

    pub fn is_over(&self) -> bool {
        (self.way.x - self.way.target).abs() < if self.is_opening() { LANDED } else { NEAR }
    }

    pub fn shape(&self) -> Shape {
        let p = self.way.x / FULL;
        let (w, i) = (self.window.edges(), self.icon.edges());
        let shape = |[l, t, r, b]: [f32; 4], round, glass, alpha| Shape { l, t, r, b, round, glass, alpha };
        match self.style {
            Style::Drop => {
                // By factors, not by pixels: a drop that shrinks evenly to the eye.
                let small = smooth(0.0, 1.0, p).powf(1.35);
                let size = |from: f32, to: f32| from.max(1.0) * (to.max(1.0) / from.max(1.0)).powf(small);
                // Nothing at both ends, the most halfway down.
                let fall = (p * std::f32::consts::PI).sin() * smooth(0.25, 0.6, p);
                let wide = size(w[2] - w[0], i[2] - i[0]) * (1.0 - THINNER * fall);
                let high = size(w[3] - w[1], i[3] - i[1]) * (1.0 + LONGER * fall);
                // First sideways over the icon, then down into it.
                let x = mix(w[0] + w[2], i[0] + i[2], smooth(0.0, 0.85, p)) / 2.0;
                let y = mix(w[1] + w[3], i[1] + i[3], smooth(0.08, 1.0, p)) / 2.0;
                let rect = [x - wide / 2.0, y - high / 2.0, x + wide / 2.0, y + high / 2.0];
                shape(rect, smooth(0.0, 0.55, p), smooth(0.04, 0.7, p), 1.0 - smooth(0.88, 1.0, p))
            }
            Style::Pull => shape(w, 0.0, 0.0, 1.0),
            Style::Fade | Style::Windows => {
                let by = 0.14 * smooth(0.0, 1.0, p);
                let (x, y) = ((w[2] - w[0]) / 2.0 * by, (w[3] - w[1]) / 2.0 * by);
                // A little towards the dock.
                let down = (i[1] - w[3]).clamp(0.0, 400.0) * 0.12 * smooth(0.0, 1.0, p);
                let rect = [w[0] + x, w[1] + y + down, w[2] - x, w[3] - y + down];
                shape(rect, 0.0, 0.0, 1.0 - smooth(0.05, 0.9, p))
            }
        }
    }

    /// Left, right and height of the line that is `v` of the way down the picture.
    pub fn row(&self, v: f32) -> [f32; 3] {
        let Shape { l, t, r, b, .. } = self.shape();
        if self.style != Style::Pull {
            return [l, r, mix(t, b, v)];
        }
        let p = self.way.x / FULL;
        let i = self.icon.edges();
        let mouth = (i[1] + i[3]) / 2.0;
        // The lower edge reaches the icon first, then everything slides after it.
        let reach = smooth(0.0, 0.5, p);
        let y = mix(mix(t, mouth, smooth(0.18, 1.0, p)), mix(b, mouth, reach), v);
        // The way down narrows like a funnel.
        let deep = smooth(0.0, 1.0, (y - t) / (mouth - t).max(1.0)) * reach;
        [mix(l, i[0], deep), mix(r, i[2], deep), y]
    }

    /// Everything the way passes through.
    pub fn bounds(&self) -> Rect {
        let w = self.window;
        // Fading it stays about where it is.
        if self.style == Style::Fade { Rect { b: w.b + 50, ..w } } else { w.union(self.icon) }
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

/// 0 up to `from`, 1 after `to`, and soft in between.
fn smooth(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WINDOW: Rect = Rect { l: 200, t: 100, r: 1400, b: 800 };
    const ICON: Rect = Rect { l: 940, t: 1016, r: 980, b: 1056 };
    const DRAWN: [Style; 3] = [Style::Drop, Style::Pull, Style::Fade];
    const FRAME: f32 = 1.0 / 144.0;

    fn run(flight: &mut Flight, seconds: f32) {
        for _ in 0..(seconds / FRAME).round() as u32 {
            flight.step(FRAME);
        }
    }

    /// The outline: left, right and height of a few rows.
    fn outline(flight: &Flight) -> Vec<[f32; 3]> {
        (0..=8).map(|i| flight.row(i as f32 / 8.0)).collect()
    }

    fn furthest(a: &[[f32; 3]], b: &[[f32; 3]]) -> f32 {
        a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
    }

    #[test]
    fn it_starts_where_the_window_is() {
        for style in DRAWN {
            let flight = Flight::new(WINDOW, ICON, style, false);
            assert_eq!(flight.row(0.0), [200.0, 1400.0, 100.0], "{style:?}");
            assert_eq!(flight.row(1.0), [200.0, 1400.0, 800.0], "{style:?}");
            let shape = flight.shape();
            assert_eq!((shape.round, shape.glass, shape.alpha), (0.0, 0.0, 1.0), "{style:?}");
        }
    }

    #[test]
    fn it_ends_inside_the_icon() {
        for style in [Style::Drop, Style::Pull] {
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            run(&mut flight, 0.6);
            for [l, r, y] in outline(&flight) {
                assert!(l >= 939.0 && r <= 981.0 && (1015.0..=1057.0).contains(&y), "{style:?} {l} {r} {y}");
            }
        }
        let mut flight = Flight::new(WINDOW, ICON, Style::Fade, false);
        run(&mut flight, 0.6);
        assert!(flight.shape().alpha < 0.01);
    }

    #[test]
    fn opening_is_the_same_way_back() {
        for style in DRAWN {
            let mut flight = Flight::new(WINDOW, ICON, style, true);
            let [l, r, _] = flight.row(0.5);
            assert!(if style == Style::Fade { flight.shape().alpha < 0.01 } else { r - l < 42.0 }, "{style:?}");
            run(&mut flight, 0.6);
            let window = Flight::new(WINDOW, ICON, style, false);
            assert!(furthest(&outline(&flight), &outline(&window)) < 1.0, "{style:?}");
        }
    }

    #[test]
    fn turning_around_does_not_jump() {
        for style in DRAWN {
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            run(&mut flight, 0.12);
            let before = outline(&flight);
            flight.step(FRAME);
            let at = outline(&flight);
            flight.turn();
            assert_eq!(furthest(&at, &outline(&flight)), 0.0, "{style:?}");
            flight.step(FRAME);
            // The speed changes, but not at once.
            let (last, next) = (furthest(&before, &at), furthest(&at, &outline(&flight)));
            assert!(next <= last * 1.1, "{style:?}: {last} then {next}");
            run(&mut flight, 0.6);
            assert!(flight.is_over());
            assert!(furthest(&outline(&flight), &[[200.0, 1400.0, 100.0]; 1]) < 1.0);
        }
    }

    #[test]
    fn it_answers_at_once() {
        for style in DRAWN {
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            let before = outline(&flight);
            run(&mut flight, 0.035);
            let moved = furthest(&before, &outline(&flight));
            assert!(moved > if style == Style::Fade { 6.0 } else { 45.0 }, "{style:?} {moved}");
            // And yet it does not jump.
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            flight.step(FRAME);
            assert!(furthest(&before, &outline(&flight)) < 12.0, "{style:?}");
        }
    }

    #[test]
    fn it_is_over_within_half_a_second() {
        for style in DRAWN {
            for opening in [false, true] {
                let mut flight = Flight::new(WINDOW, ICON, style, opening);
                assert!(!flight.is_over());
                run(&mut flight, 0.3);
                assert!(!flight.is_over(), "{style:?} is too short to be seen");
                run(&mut flight, 0.2);
                assert!(flight.is_over(), "{style:?}");
            }
        }
    }

    #[test]
    fn a_window_takes_over_early_and_nobody_sees_it() {
        for style in DRAWN {
            let mut flight = Flight::new(WINDOW, ICON, style, true);
            let mut before = outline(&flight);
            let mut time = 0.0;
            while !flight.is_over() && time < 1.0 {
                before = outline(&flight);
                run(&mut flight, FRAME);
                time += FRAME;
            }
            assert!((0.2..0.38).contains(&time), "{style:?} {time}");
            let home = outline(&Flight::new(WINDOW, ICON, style, false));
            assert!(furthest(&before, &home) < 4.0, "{style:?} {}", furthest(&before, &home));
        }
    }

    #[test]
    fn long_frames_do_not_overshoot() {
        for style in DRAWN {
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            for _ in 0..30 {
                flight.step(0.5);
                for [l, r, y] in outline(&flight) {
                    assert!(l >= 199.0 && r <= 1401.0 && l <= r && (99.0..=1057.0).contains(&y), "{style:?}");
                }
            }
            assert!(flight.is_over());
        }
    }

    #[test]
    fn the_cloth_never_folds() {
        let mut flight = Flight::new(WINDOW, ICON, Style::Pull, false);
        for i in 0..72 {
            flight.step(FRAME);
            let rows = outline(&flight);
            assert!(i > 20 || rows[8][2] - rows[0][2] > 100.0, "{rows:?}");
            assert!(rows.windows(2).all(|w| w[0][2] <= w[1][2] + 0.01), "{rows:?}");
        }
    }
}
