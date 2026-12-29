//! Windows as cards in the air, in one of the ways Alt+Tab shows them: a fan, a ring, a film and
//! so on. Where each one is, how it is turned, and what of that is seen on the screen.

use std::f32::consts::{PI, TAU};

use crate::{config::AltTab, geometry::Rect};

/// The space the cards are laid out in, whatever the screen: from the top down to the dock.
pub const SPACE: (f32, f32) = (1600.0, 826.0);
/// A window fits into this there.
pub const CARD: (f32, f32) = (760.0, 475.0);
/// The springs of the cards: how they come, how they go on from one to the next, how all of them
/// come at once, how one is chosen, and the planet that comes to the middle.
pub const OPENS: (f32, f32) = (210.0, 23.0);
pub const TURNS: (f32, f32) = (190.0, 22.0);
pub const SPREADS: (f32, f32) = (150.0, 21.0);
pub const PICKS: (f32, f32) = (260.0, 25.0);
pub const LANDS: (f32, f32) = (90.0, 18.0);
/// How far away the eye is.
pub const EYE: f32 = 1700.0;
/// More than so many are not seen at once: next to each other, in a ring, behind each other, in a
/// row of drops, on a film, on a wheel, on two wings.
const FAN: usize = 9;
const RING: usize = 9;
const STACK: usize = 8;
const DROPS: usize = 11;
const FILM: usize = 5;
const WHEEL: usize = 12;
const WINGS: usize = 11;

/// One card: its middle and its size on the screen, and how it is turned.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pose {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    /// Around the axis from the top to the bottom, and around the one towards the eye.
    pub turned: f32,
    pub tilted: f32,
    /// Around the one from left to right, as something on a table.
    pub tipped: f32,
    /// Where the eye looks, counted from the middle of the card. Cards that share a space look
    /// at one point.
    pub eye: [f32; 2],
    pub alpha: f32,
    /// How much it is the chosen one.
    pub near: f32,
    /// What has more of it lies above.
    pub depth: f32,
}

impl Pose {
    /// Flat at this place.
    pub fn flat(at: Rect) -> Self {
        let [l, t, r, b] = at.edges();
        Self { x: (l + r) / 2.0, y: (t + b) / 2.0, w: r - l, h: b - t, alpha: 1.0, ..Self::default() }
    }

    /// Between this and `to`. The depth stays the one of `to`.
    pub fn mix(self, to: Self, t: f32) -> Self {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        Self {
            x: mix(self.x, to.x),
            y: mix(self.y, to.y),
            // A spring goes a little too far.
            w: mix(self.w, to.w).max(1.0),
            h: mix(self.h, to.h).max(1.0),
            turned: mix(self.turned, to.turned),
            tilted: mix(self.tilted, to.tilted),
            tipped: mix(self.tipped, to.tipped),
            eye: [0, 1].map(|n| mix(self.eye[n], to.eye[n])),
            alpha: mix(self.alpha, to.alpha).clamp(0.0, 1.0),
            near: mix(self.near, to.near).clamp(0.0, 1.0),
            depth: to.depth,
        }
    }

    /// Takes a point of the card, counted from its middle, to the screen: `x / w` and `y / w`.
    /// Rows of the matrix. `unit`: pixels for each point of the space.
    pub fn matrix(&self, unit: f32) -> [[f32; 3]; 3] {
        let ((st, ct), (sz, cz)) = (self.turned.sin_cos(), self.tilted.sin_cos());
        let (sx, cx) = self.tipped.sin_cos();
        // What is turned away from the eye gets smaller.
        let away = [cx * st - sx * ct * sz, -sx * cz].map(|by| by / (EYE * unit));
        let (x, y) = (self.x + self.eye[0], self.y + self.eye[1]);
        [
            [ct * cz + x * away[0], -sz + x * away[1], self.x],
            [cx * ct * sz + sx * st + y * away[0], cx * cz + y * away[1], self.y],
            [away[0], away[1], 1.0],
        ]
    }

    /// Where the corners are, with so much around the card: left top, right top, left bottom,
    /// right bottom.
    pub fn corners(&self, unit: f32, around: f32) -> [[f32; 2]; 4] {
        let (m, w, h) = (self.matrix(unit), self.w / 2.0 + around, self.h / 2.0 + around);
        [(-w, -h), (w, -h), (-w, h), (w, h)].map(|(x, y)| {
            let [x, y, w] = m.map(|row| row[0] * x + row[1] * y + row[2]);
            [x / w, y / w]
        })
    }

    /// Where a point of the card is seen, counted from its middle.
    pub fn seen_at(&self, unit: f32, (x, y): (f32, f32)) -> (f32, f32) {
        let [x, y, w] = self.matrix(unit).map(|row| row[0] * x + row[1] * y + row[2]);
        (x / w, y / w)
    }

    /// The same with a line above the picture that is `tall`: it stays as high as it was, and gets
    /// so narrow that the picture keeps its shape.
    pub fn with_head(self, tall: f32) -> Self {
        Self { w: self.w * (1.0 - tall / self.h.max(1.0)).max(0.0), ..self }
    }

    /// Whether this point of the screen lies on the card.
    pub fn is_at(&self, unit: f32, (x, y): (f32, f32)) -> bool {
        let [a, b, c, d] = self.corners(unit, 0.0);
        let side = |from: [f32; 2], to: [f32; 2]| (to[0] - from[0]) * (y - from[1]) - (to[1] - from[1]) * (x - from[0]);
        [side(a, b), side(b, d), side(d, c), side(c, a)].iter().all(|side| *side >= 0.0)
    }
}

/// How high the line with the name of a card is at 96 dpi, and of the card at most.
pub const HEAD: f32 = 30.0;
const HEAD_MOST: f32 = 0.22;

/// The line above the picture of a card that says what it is. All lengths are pixels of the card,
/// counted from its middle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Head {
    pub tall: f32,
    /// Where the name may begin, and where it ends.
    pub start: f32,
    pub end: f32,
    /// The middle of the button that closes the window.
    pub cross: f32,
}

/// How high that line is on a card of this height.
pub fn head_of(high: f32, scale: f32) -> f32 {
    (HEAD * scale).min(high * HEAD_MOST)
}

impl Head {
    /// `closes`: how much of the button is there, which the name gives way to.
    pub fn of(wide: f32, corner: f32, tall: f32, closes: f32) -> Self {
        // Round corners leave less room.
        let away = (corner - tall / 2.0).max(0.0);
        let inside = corner - (corner * corner - away * away).max(0.0).sqrt() + tall * 0.28;
        let (start, end) = (inside - wide / 2.0, wide / 2.0 - inside);
        if end - start < tall * 1.7 {
            // Only the icon, or the button in place of it.
            return Self { tall, start: -tall * 0.29, end: tall * (0.33 - 0.7 * closes), cross: 0.0 };
        }
        Self { tall, start, end: end - tall * 0.95 * closes, cross: end - tall * 0.34 }
    }
}

/// Pixels for each point of the space when the cards have all of `room`.
pub fn unit(room: Rect) -> f32 {
    (room.width() as f32 / SPACE.0).min(room.height() as f32 / SPACE.1).max(0.1)
}

/// How large a window of this size is as a card, never larger than it is.
pub fn card(size: (f32, f32), room: Rect) -> (f32, f32) {
    let unit = unit(room);
    let fit = (CARD.0 * unit / size.0.max(1.0)).min(CARD.1 * unit / size.1.max(1.0)).min(1.0);
    (size.0 * fit, size.1 * fit)
}

/// The shortest way from one to another of so many. Half around it goes on, not back.
pub fn way(from: usize, to: usize, count: usize) -> f32 {
    let (from, to, count) = (from as isize, to as isize, count.max(1) as isize);
    let on = (to - from).rem_euclid(count);
    (if on * 2 > count { on - count } else { on }) as f32
}

/// From one to another, `t` from 0 to 1.
pub fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn clear(by: f32) -> f32 {
    by.clamp(0.0, 1.0)
}

/// Begins and ends slowly.
pub fn soft(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// A place in the space, counted from its middle, and what a card looks like there.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Spot {
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub turned: f32,
    pub tilted: f32,
    pub tipped: f32,
    /// How much it is seen from the middle of the space, and not from right in front of it.
    pub shared: f32,
    pub alpha: f32,
    pub near: f32,
    pub depth: f32,
}

impl Default for Spot {
    fn default() -> Self {
        let none = 0.0;
        Self {
            x: none,
            y: none,
            scale: 1.0,
            turned: none,
            tilted: none,
            tipped: none,
            shared: none,
            alpha: 1.0,
            near: none,
            depth: none,
        }
    }
}

impl Spot {
    /// A card of this size there.
    pub fn pose(self, (w, h): (f32, f32), room: Rect) -> Pose {
        let (u, [l, t, r, b]) = (unit(room), room.edges());
        let Self { turned, tilted, tipped, alpha, near, depth, .. } = self;
        Pose {
            x: (l + r) / 2.0 + self.x * u,
            y: (t + b) / 2.0 + self.y * u,
            w: w * self.scale,
            h: h * self.scale,
            turned,
            tilted,
            tipped,
            eye: [-self.x * u * self.shared, -self.y * u * self.shared],
            alpha,
            near,
            depth,
        }
    }
}

/// All cards at one moment.
#[derive(Clone, Copy, Debug)]
pub struct Round {
    pub style: AltTab,
    pub count: usize,
    /// So many steps were made.
    pub turn: f32,
    /// In seconds, for what never stands still.
    pub time: f32,
    pub room: Rect,
}

/// The middle of the face of the clock, and how far the cards are from it. Also of the flower and
/// the hole.
pub const FACE: ((f32, f32), (f32, f32)) = ((0.0, -43.0), (565.0, 262.0));
/// The axle of the wheel, and how far the cards hang from it.
pub const AXLE: ((f32, f32), (f32, f32)) = ((0.0, -68.0), (585.0, 236.0));

impl Round {
    /// How far the `n`th one is from the chosen one. While it goes around it leaves at one end
    /// and comes back at the other.
    pub fn steps(&self, n: usize) -> f32 {
        let count = self.count.max(1);
        let one_way = matches!(self.style, AltTab::Stack | AltTab::Tunnel);
        let first = if one_way { -0.6 } else { -(((count - 1) / 2) as f32) - 0.5 };
        (n as f32 - self.turn - first).rem_euclid(count as f32) + first
    }

    /// The angle of a card `r` steps from the chosen one on something that is round, where at
    /// most so many are seen. Its neighbours are never nearer than `first`, as it is larger.
    fn around(&self, r: f32, most: usize, first: f32) -> f32 {
        let half = self.count.min(most) as f32 / 2.0;
        if half <= 1.0 {
            return r * PI / half.max(0.5);
        }
        let first = first.max(PI / half);
        let far = r.abs();
        r.signum() * (first * far.min(1.0) + (PI - first) * (far - 1.0).max(0.0) / (half - 1.0))
    }

    /// Where the others are around the chosen one in the middle, which has no place there: from
    /// 0 to 1 all the way around.
    fn slot(&self, r: f32) -> f32 {
        let others = self.count.saturating_sub(1).max(1) as f32;
        (r.rem_euclid(self.count.max(1) as f32).clamp(1.0, others) - 1.0) / others
    }

    /// Where a card of this size is, `r` steps from the chosen one.
    pub fn lay(&self, r: f32, size: (f32, f32)) -> Pose {
        let count = self.count;
        // The other way around may be shorter.
        let mut near = (1.0 - r.abs().min((count.max(1) as f32 - r.abs()).abs())).max(0.0);
        let e = soft(near);
        let half = |most: usize| count.min(most) as f32 / 2.0;
        // Of an even number one more is on the right.
        let end = |most: usize| if r > 0.0 { half(most).floor() + 0.5 } else { (half(most) - 0.5).floor() + 0.5 };
        let ends = |most: usize| clear((end(most) - r.abs()) * 2.5);
        // Around a wheel nothing ends, unless there are more than fit.
        let round = |most: usize| if count > most { ends(most) } else { 1.0 };
        // Many need smaller cards.
        let less = |fit: f32| (fit / count.max(1) as f32).min(1.0);
        let sway = (self.time * 1.2 + r * 2.0).sin();
        let (mut turned, mut tilted, mut shared) = (0.0, 0.0, 0.0);
        // x and y are counted from the middle of the space.
        let (x, y, scale, alpha, depth) = match self.style {
            AltTab::Tray | AltTab::Windows | AltTab::Fan => {
                let (a, far) = ((r * 10.0).to_radians(), 1230.0 + 34.0 * near);
                tilted = a;
                (a.sin() * far, 1247.0 - a.cos() * far, 0.74 + 0.12 * near, ends(FAN), -r.abs())
            }
            AltTab::Ring => {
                let a = r * TAU / count.clamp(1, RING) as f32;
                let z = (a.cos() - 1.0) * 760.0;
                let q = EYE / (EYE - z);
                turned = -a.sin() * 38f32.to_radians();
                (a.sin() * 760.0 * q, 7.0 + z * 0.1, 0.9 * q, round(RING), z)
            }
            AltTab::Stack => {
                let z = -r * 210.0;
                let q = EYE / (EYE - z);
                turned = -26f32.to_radians();
                // The one in front flies off towards the eye.
                let alpha =
                    if r < 0.0 { clear(1.0 + r * 1.9) } else { clear((count.min(STACK) as f32 - 0.6 - r) * 2.5) };
                (r * 150.0 * q - 130.0, 42.0 - r * 62.0 * q, 0.92 * q, alpha, z)
            }
            AltTab::Cover => {
                let (side, far, more) = (r.signum(), r.abs(), (half(FAN).floor() - 1.0).max(0.0));
                let (small, large) = (0.58 - 0.03 * more, 0.72 - 0.025 * more);
                // From right beside the chosen one to the edge of the screen.
                let (first, last) = (CARD.0 * (large * 0.52 + small * 0.235), 770.0 - CARD.0 * small * 0.275);
                let step = ((last - first) / more.max(1.0)).min(190.0);
                let x = side * (far.min(1.0) * first + (far - 1.0).max(0.0) * step);
                turned = -side * far.min(1.0) * 62f32.to_radians();
                shared = 0.35;
                (x, -25.0, mix(small, large, near), ends(FAN), -far)
            }
            AltTab::Drops => {
                let step = (780.0 / (half(DROPS).floor() + 0.45)).min(200.0);
                let scale = mix(0.215 * step / 200.0, 0.80, e);
                (r * step, mix(250.0, -108.0, e), scale, ends(DROPS), e * 20.0 - r.abs())
            }
            AltTab::Tunnel => {
                // The chosen one is in front, low; the others go around towards the far end.
                let last = count.min(WHEEL) as f32;
                let alpha = if r < 0.0 { clear(1.0 + r * 1.9) } else { clear((last - 0.6 - r) * 2.5) };
                let step = 232f32.to_radians() / (last - 2.0).max(3.0);
                let a = (r - 1.0).max(0.0) * step - 116f32.to_radians();
                let q = 1.0 / (1.0 + 0.085 * (r - 1.0).max(0.0));
                let (x, y) = (a.sin() * 575.0 * q, -a.cos() * 268.0 * q - 40.0);
                if r < 0.0 {
                    // It flies past the eye.
                    (0.0, 105.0 - r * 260.0, 0.60 * (1.0 - r * 1.3), alpha, 1.0 - r)
                } else {
                    let scale = 0.36 * q * less(9.0);
                    (mix(x, 0.0, e), mix(y, 105.0, e), mix(scale, 0.60, e), alpha, -r)
                }
            }
            AltTab::Spiral => {
                let c = (3.0 / (half(FAN) - 0.5).max(1.0)).min(1.0);
                let a = r * 62f32.to_radians() * c;
                let z = (a.cos() - 1.0) * 527.0;
                let q = EYE / (EYE - z);
                turned = -a * 0.55;
                shared = 0.6;
                // Those behind rise above the others, or sink below them.
                let rise = soft(clear(r.abs() * c / 3.0)) * if r > 0.0 { -282.0 } else { 250.0 };
                (a.sin() * 660.0 * q, rise - 13.0, mix(0.62, 0.74, e) * q, ends(FAN), z)
            }
            AltTab::Wheel => {
                let a = self.around(r, WHEEL, 50f32.to_radians());
                let ((x, y), (wide, tall)) = AXLE;
                tilted = sway * 0.014;
                let y = mix(y + a.cos() * tall, 150.0, e);
                (x + a.sin() * wide, y, mix(0.31 * less(8.0), 0.64, e), round(WHEEL), e * 20.0 + a.cos())
            }
            AltTab::Film => {
                let (x, y) = film(r);
                tilted = (e - 1.0) * FILM_TILT;
                (x, y, mix(0.315, 0.62, e), ends(FILM), e * 20.0 - r.abs())
            }
            AltTab::Waves => {
                let a = self.around(r, WHEEL, 50f32.to_radians());
                let far = (1.0 - a.cos()) / 2.0;
                tilted = (self.time * 1.2 + r * 2.0).cos() * mix(0.06, 0.02, e);
                let y = mix(mix(150.0, -300.0, far), -28.0, e) + sway * mix(9.0, 5.0, e);
                let scale = mix(mix(0.35, 0.25, far) * less(8.0), 0.62, e);
                (a.sin() * 610.0, y, scale, round(WHEEL), e * 20.0 - far)
            }
            AltTab::Clock => {
                // The cards stay, and the hand goes around.
                let a = (r + self.turn) * TAU / count.max(1) as f32;
                let on = soft(clear(1.0 - r.abs()));
                near = on;
                let ((x, y), (wide, tall)) = FACE;
                let (wide, tall) = (wide - 60.0 * on, tall - 40.0 * on);
                let scale = (0.34 * less(8.0)).max(0.1);
                (x + a.sin() * wide, y - a.cos() * tall, scale * (1.0 + 0.36 * on), 1.0, on * 20.0)
            }
            AltTab::Flower | AltTab::Hole => {
                let hole = self.style == AltTab::Hole;
                let slot = self.slot(r);
                let a = slot * TAU - PI / 2.0 + if hole { self.time * 0.1 } else { 0.0 };
                let ((x, y), (wide, tall)) = FACE;
                // Those that come next are the largest.
                let scale = if hole { 0.34 - slot * 0.09 } else { 0.35 } * less(6.5);
                tilted = a.cos() * mix(if hole { -0.1 } else { 0.2 }, 0.0, e);
                let breath = 1.0 + 0.012 * sway;
                let (dx, dy) = (a.cos() * wide * breath, a.sin() * tall);
                (mix(x + dx, x, e), mix(y + dy, y, e), mix(scale, 0.56, e), 1.0, e * 20.0 - slot)
            }
            AltTab::Wings => {
                // One or two on each side hang in the middle of the wing.
                let (side, long) = (r.signum(), half(WINGS).floor().max(1.0));
                let (first, step) = if long < 3.0 { (0.5 / long, 1.0 / long) } else { (0.0, 1.0 / (long - 1.0)) };
                let up = first + (r.abs() - 1.0).max(0.0) * step;
                let (x, y) = self.wing(side, up);
                tilted = side * mix(0.10, -0.26, up) * (1.0 - e);
                (mix(x, 0.0, e), mix(y, -30.0, e), mix(1.22 / long.max(4.0), 0.62, e), ends(WINGS), e * 20.0 - r.abs())
            }
        };
        Spot { x, y, scale, turned, tilted, tipped: 0.0, shared, alpha, near, depth }.pose(size, self.room)
    }
}

impl Round {
    /// A place on one of the two wings, `up` from 0 to 1 from its foot to its tip. They beat once
    /// with every step.
    pub fn wing(&self, side: f32, up: f32) -> (f32, f32) {
        let beat = (self.turn * PI).sin().powi(2) * 46.0 + (self.time * 1.5).sin() * 7.0;
        (side * (385.0 + 235.0 * (up * PI / 2.0).sin()), 205.0 - 480.0 * up + beat * up)
    }
}

/// The film runs down to the left at this angle.
pub const FILM_TILT: f32 = 13.0 * PI / 180.0;

/// Where the film is, `r` pictures from the chosen one.
pub fn film(r: f32) -> (f32, f32) {
    let x = r * 300.0 + r.signum() * r.abs().min(1.0) * 75.0;
    (x * 0.9, -18.0 - r * 88.0 + (r * 1.3).sin() * 50.0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) const ROOM: Rect = Rect { l: 0, t: 0, r: 3200, b: 1652 };

    #[test]
    fn a_name_has_its_place_on_every_card() {
        for (wide, corner, tall) in [(900.0, 20.0, 52.0), (140.0, 42.0, 19.0), (60.0, 28.0, 13.0), (30.0, 4.0, 13.0)] {
            for closes in [0.0, 1.0] {
                let head = Head::of(wide, corner, tall, closes);
                assert!(head.start >= -wide / 2.0 && head.end <= wide / 2.0, "{head:?}");
                assert!(head.end - head.start > tall * 0.5 || closes > 0.0, "{head:?}");
                assert!(head.end <= head.cross - tall * 0.3 || closes == 0.0, "{head:?}");
            }
        }
        // The picture keeps its shape.
        let card = Pose { w: 800.0, h: 500.0, ..Pose::default() };
        let tall = head_of(card.h, 1.0);
        let with = card.with_head(tall);
        assert!((with.w / (with.h - tall) - 1.6).abs() < 1e-3 && with.h == card.h);
        assert!(head_of(60.0, 1.75) < 14.0);
        // Turned any way the middle of a card is where it is.
        let turned = Pose { x: 40.0, y: 70.0, turned: 0.6, ..card };
        assert_eq!(turned.seen_at(1.0, (0.0, 0.0)), (40.0, 70.0));
    }

    fn styles() -> impl Iterator<Item = AltTab> {
        AltTab::ALL.iter().copied().filter(|style| !matches!(style, AltTab::Tray | AltTab::Windows))
    }

    fn at(style: AltTab, n: usize, count: usize, turn: f32) -> Pose {
        let round = Round { style, count, turn, time: 0.0, room: ROOM };
        round.lay(round.steps(n), card((3200.0, 2000.0), ROOM))
    }

    #[test]
    fn every_window_can_be_seen_and_the_chosen_one_lies_on_top() {
        for style in styles() {
            for count in 1..=8 {
                for turn in 0..count {
                    let all: Vec<_> = (0..count).map(|n| at(style, n, count, turn as f32)).collect();
                    let seen = all.iter().filter(|pose| pose.alpha > 0.999).count();
                    let most = if style == AltTab::Film { FILM } else { 8 };
                    assert_eq!(seen, count.min(most), "{style:?} {count} {turn} {all:?}");
                    let top = all[turn];
                    assert_eq!(top.near, 1.0);
                    let below = all.iter().enumerate().filter(|(n, _)| *n != turn);
                    assert!(below.clone().all(|(_, pose)| pose.depth < top.depth && pose.near < 0.001));
                }
            }
        }
    }

    /// How much of each card is not covered by others.
    pub(crate) fn shares(all: &[Pose]) -> Vec<f32> {
        let mut found = vec![(0.0, 0.0); all.len()];
        for y in (0..826).step_by(17) {
            for x in (0..1600).step_by(17) {
                let point = (x as f32 * 2.0, y as f32 * 2.0);
                let mut top = None;
                for (n, pose) in all.iter().enumerate().filter(|(_, pose)| pose.alpha > 0.5) {
                    if pose.is_at(2.0, point) {
                        found[n].0 += 1.0;
                        top = top.filter(|top: &usize| all[*top].depth > pose.depth).or(Some(n));
                    }
                }
                if let Some(top) = top {
                    found[top].1 += 1.0;
                }
            }
        }
        found.into_iter().map(|(all, free)| if all > 0.0 { free / all } else { 1.0 }).collect()
    }

    /// Nobody can choose what cannot be seen.
    #[test]
    fn much_of_every_card_is_free() {
        let new = |style: &AltTab| !matches!(style, AltTab::Fan | AltTab::Ring | AltTab::Stack);
        for style in styles().filter(new) {
            for count in [1, 2, 3, 5, 6, 8, 11] {
                let all: Vec<_> = (0..count).map(|n| at(style, n, count, 1.0)).collect();
                let least = shares(&all).into_iter().fold(1.0, f32::min);
                let wanted = match (style, count) {
                    (AltTab::Cover, 0..=5) => 0.8,
                    (AltTab::Cover, _) => 0.5,
                    (AltTab::Spiral, 0..=6) => 0.55,
                    (AltTab::Spiral, _) => 0.25,
                    _ => 0.8,
                };
                assert!(least > wanted, "{style:?} {count}: {least}");
                for [x, y] in all.iter().filter(|pose| pose.alpha > 0.5).flat_map(|pose| pose.corners(2.0, 0.0)) {
                    let (x, y) = (x / 2.0, y / 2.0);
                    assert!((0.0..1600.0).contains(&x) && (0.0..770.0).contains(&y), "{style:?} {count}: {x} {y}");
                }
            }
        }
    }

    #[test]
    fn a_turn_never_jumps_where_it_can_be_seen() {
        for style in styles() {
            for count in [1, 2, 3, 4, 5, 9, 12, 30] {
                let mut last: Vec<_> = (0..count).map(|n| at(style, n, count, 0.0)).collect();
                for step in 1..=200 {
                    for (n, was) in last.iter_mut().enumerate() {
                        let now = at(style, n, count, step as f32 / 100.0);
                        let far = (now.x - was.x).abs().max((now.y - was.y).abs()).max((now.w - was.w).abs());
                        // Around a small ring it is quick, but goes all the way.
                        assert!(
                            was.alpha.min(now.alpha) < 0.06 || far < 120.0,
                            "{style:?} {count} {n} at {step}: {was:?} {now:?}"
                        );
                        *was = now;
                    }
                }
            }
        }
    }

    #[test]
    fn it_goes_the_short_way_around() {
        assert_eq!([way(0, 1, 5), way(4, 0, 5), way(0, 4, 5), way(1, 3, 5)], [1.0, 1.0, -1.0, 2.0]);
        assert_eq!([way(0, 1, 2), way(1, 0, 2), way(0, 0, 1), way(0, 0, 0)], [1.0, 1.0, 0.0, 0.0]);
    }

    #[test]
    fn a_card_begins_as_the_window_and_fits_into_its_space() {
        let window = Rect { l: 100, t: 80, r: 900, b: 580 };
        let flat = Pose::flat(window);
        assert_eq!(flat.corners(2.0, 0.0), [[100.0, 80.0], [900.0, 80.0], [100.0, 580.0], [900.0, 580.0]]);
        assert_eq!(flat.mix(at(AltTab::Fan, 0, 3, 0.0), 0.0).corners(2.0, 0.0), flat.corners(2.0, 0.0));
        assert_eq!(card((3200.0, 2000.0), ROOM), (1520.0, 950.0));
        assert_eq!(card((320.0, 200.0), ROOM), (320.0, 200.0), "a small one is not blown up");
        for style in styles() {
            let chosen = at(style, 0, 5, 0.0).corners(2.0, 0.0);
            assert!(chosen.iter().all(|[x, y]| (0.0..3200.0).contains(x) && (0.0..1652.0).contains(y)), "{chosen:?}");
        }
    }

    #[test]
    fn the_side_that_is_turned_away_is_the_smaller_one() {
        let tall = |[a, b, c, d]: [[f32; 2]; 4]| (c[1] - a[1], d[1] - b[1]);
        let (left, right) = tall(at(AltTab::Stack, 0, 3, 0.0).corners(2.0, 0.0));
        assert!(left < right, "{left} {right}");
        let (front, behind) = (at(AltTab::Stack, 0, 3, 0.0), at(AltTab::Stack, 1, 3, 0.0));
        assert!(behind.x > front.x && behind.y < front.y, "those behind lie to the right and higher up");
        // On the right of a ring the outer side is further away.
        let (inner, outer) = tall(at(AltTab::Ring, 1, 5, 0.0).corners(2.0, 0.0));
        assert!(inner < outer, "it looks at the middle: {inner} {outer}");
    }

    #[test]
    fn a_click_finds_the_card() {
        let pose = at(AltTab::Fan, 1, 5, 0.0);
        assert!(pose.is_at(2.0, (pose.x, pose.y)));
        let [corner, ..] = pose.corners(2.0, 0.0);
        assert!(!pose.is_at(2.0, (corner[0] - 3.0, corner[1])));
        assert!(!pose.is_at(2.0, (0.0, 0.0)));
    }
}
