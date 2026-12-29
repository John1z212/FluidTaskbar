//! What there is around the cards: ropes, waves, stars. Worked out as triangles, which the
//! graphics card draws all at once. Lengths are points of the space of the cards, counted from
//! its middle, see `cards`.

use std::f32::consts::{PI, TAU};

use crate::{
    cards::{AXLE, EYE, FACE, Pose, Round, clear, film, mix, soft, unit},
    config::{AltTab, WinTab},
    geometry::Rect,
    views::{MIDDLE, Own, View, chance, corner, wall},
};

type Point = (f32, f32);
/// Red, green, blue and how much there is of it.
type Colour = [f32; 4];

/// How the cards lie.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Show {
    /// One after the other comes to the front.
    Turns(AltTab),
    /// All of them at once.
    All(WinTab),
}

/// What the cards look like: how round they are, in points, and how much darker those are that are
/// not chosen.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub round: f32,
    pub dark: f32,
    pub wet: bool,
    pub mirrored: bool,
}

impl Show {
    pub fn look(self) -> Look {
        let plain = Look { round: 12.0, dark: 0.16, wet: false, mirrored: false };
        match self {
            Self::Turns(AltTab::Drops) => Look { dark: 0.10, wet: true, ..plain },
            Self::Turns(AltTab::Flower) => Look { round: 30.0, ..plain },
            Self::Turns(_) => plain,
            Self::All(style) => {
                let (wet, mirrored) = (style == WinTab::Water, matches!(style, WinTab::Theatre | WinTab::Shelf));
                Look { round: corner(style), dark: 0.0, wet, mirrored }
            }
        }
    }

    /// Whether there is anything around the cards, or they themselves, that never stands still.
    pub fn lives(self) -> bool {
        match self {
            Self::Turns(style) => stirs(style),
            Self::All(style) => lives(style),
        }
    }
}

/// How round a card is, of what is usual: a small drop is all round. `wide`: how wide a card is.
pub fn rounds(pose: &Pose, wide: f32, wet: bool) -> f32 {
    if wet { 1.0 + 7.0 * (1.0 - pose.near) * (pose.w / wide.max(1.0)).min(1.0) } else { 1.0 }
}

/// How a triangle is filled. `across` of its corners goes from -1 to 1, and it ends there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Fill {
    Plain = 0,
    /// Ends sharply left and right, or as an ellipse.
    Line = 1,
    Disc = 2,
    /// Fades away from the middle.
    Glow = 3,
    /// Glass that is bright at its edges.
    Glass = 4,
}

/// One corner of a triangle, in pixels of the screen.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Corner {
    pub at: [f32; 2],
    pub across: [f32; 2],
    pub fill: f32,
    pub colour: Colour,
}

/// From here on a colour is a light or a line, and below it glass, water or a floor.
const LIT: f32 = 0.97;
/// A colour as strong as this is taken over whole, a paler one stays pale.
const STRONG: f32 = 0.4;

/// The colours of the dock, which everything around the cards takes on: wide things that of its
/// glass, lights and lines that of what is chosen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dyes {
    pub glass: [f32; 3],
    pub accent: [f32; 3],
}

impl Dyes {
    /// As light as it was, and what was white stays white.
    fn dye(&self, colour: [f32; 3]) -> [f32; 3] {
        let ends = |[r, g, b]: [f32; 3]| (r.min(g).min(b), r.max(g).max(b));
        let (least, most) = ends(colour);
        let to = if most < LIT { self.glass } else { self.accent };
        let (low, high) = ends(to);
        if most <= 0.0 {
            return colour;
        }
        let wide = high - low;
        let strong = (most - least) / most * (wide / high.max(1e-3) / STRONG).min(1.0);
        to.map(|part| most * (1.0 - strong * (high - part) / wide.max(1e-3)))
    }
}

/// So many feathers has a wing.
const FEATHERS: usize = 9;

/// Makes triangles.
pub struct Painter {
    pub corners: Vec<Corner>,
    /// Without them every colour is as it is given.
    pub dyes: Option<Dyes>,
    middle: Point,
    unit: f32,
    /// How much of everything is there.
    alpha: f32,
    /// How far it is to the left, to the top, to the right and to the bottom of the screen.
    pub edges: [f32; 4],
}

pub(crate) fn rgb(colour: u32, alpha: f32) -> Colour {
    let part = |by: u32| ((colour >> by) & 255) as f32 / 255.0;
    [part(16), part(8), part(0), alpha]
}

impl Painter {
    /// `room`: where the cards are. `place`: the whole screen.
    pub fn new(room: Rect, place: Rect, alpha: f32) -> Self {
        let (unit, [l, t, r, b]) = (unit(room), room.edges());
        let middle = ((l + r) / 2.0, (t + b) / 2.0);
        let [l, t, r, b] = place.edges();
        let edges = [(l - middle.0) / unit, (t - middle.1) / unit, (r - middle.0) / unit, (b - middle.1) / unit];
        Self { corners: Vec::new(), dyes: None, middle, unit, alpha: clear(alpha), edges }
    }

    pub fn dyed(self, dyes: Dyes) -> Self {
        Self { dyes: Some(dyes), ..self }
    }

    /// Where a point of the screen is.
    pub(crate) fn point_at(&self, x: f32, y: f32) -> Point {
        ((x - self.middle.0) / self.unit, (y - self.middle.1) / self.unit)
    }

    fn corner(&mut self, (x, y): Point, across: Point, fill: Fill, [r, g, b, a]: Colour) {
        let at = [self.middle.0 + x * self.unit, self.middle.1 + y * self.unit];
        let [r, g, b] = self.dyes.map_or([r, g, b], |dyes| dyes.dye([r, g, b]));
        let colour = [r, g, b, a * self.alpha];
        self.corners.push(Corner { at, across: across.into(), fill: fill as u8 as f32, colour });
    }

    /// Two edges with as many points each, and what is between them.
    fn between(&mut self, left: &[Point], right: &[Point], fill: Fill, colour: impl Fn(usize) -> Colour) {
        let (l, r) = ((-1.0, 0.0), (1.0, 0.0));
        for n in 1..left.len().min(right.len()) {
            let (before, now) = (colour(n - 1), colour(n));
            for (at, across, colour) in [
                (left[n - 1], l, before),
                (right[n - 1], r, before),
                (left[n], l, now),
                (left[n], l, now),
                (right[n - 1], r, before),
                (right[n], r, now),
            ] {
                self.corner(at, across, fill, colour);
            }
        }
    }

    fn round(&mut self, (x, y): Point, (w, h): Point, fill: Fill, colour: Colour) {
        let corner = |a: f32, b: f32| ((x + a * w, y + b * h), (a, b));
        for (a, b) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (-1.0, 1.0), (1.0, -1.0), (1.0, 1.0)] {
            let (at, across) = corner(a, b);
            self.corner(at, across, fill, colour);
        }
    }

    pub(crate) fn disc(&mut self, at: Point, half: Point, colour: Colour) {
        self.round(at, half, Fill::Disc, colour);
    }

    fn glow(&mut self, at: Point, half: Point, colour: Colour) {
        self.round(at, half, Fill::Glow, colour);
    }

    fn line(&mut self, points: &[Point], width: f32, colour: Colour) {
        // One pixel more, over which it ends.
        let half = (width + 1.0 / self.unit) / 2.0;
        let side = |n: usize| {
            let (a, b) = (points[n.saturating_sub(1)], points[(n + 1).min(points.len() - 1)]);
            let (x, y) = (b.0 - a.0, b.1 - a.1);
            let long = x.hypot(y).max(1e-3);
            (-y / long * half, x / long * half)
        };
        let off = |by: f32| -> Vec<Point> {
            let moved = points.iter().enumerate().map(|(n, (x, y))| {
                let (a, b) = side(n);
                (x + a * by, y + b * by)
            });
            moved.collect()
        };
        self.between(&off(-1.0), &off(1.0), Fill::Line, |_| colour);
    }

    /// A part of an ellipse, all of it from 0 to `TAU`.
    fn arc(&mut self, (x, y): Point, (w, h): Point, (from, to): (f32, f32), width: f32, colour: Colour) {
        let count = ((to - from).abs() * 14.0).ceil().max(2.0) as usize;
        let at = |n: usize| {
            let (sin, cos) = mix(from, to, n as f32 / count as f32).sin_cos();
            (x + cos * w, y + sin * h)
        };
        self.line(&(0..=count).map(at).collect::<Vec<_>>(), width, colour);
    }

    fn ring(&mut self, at: Point, half: Point, width: f32, colour: Colour) {
        self.arc(at, half, (0.0, TAU), width, colour);
    }

    /// A button of dark glass with a cross on it, at a point of the screen.
    pub fn cross(&mut self, (x, y): Point, half: f32, there: f32, hot: bool) {
        let (at, k) = (self.point_at(x, y), there * self.alpha);
        self.glow((at.0, at.1 + 3.0), (half * 1.7, half * 1.7), rgb(0x001016, 0.45 * there));
        self.disc(at, (half, half), if hot { rgb(0xE5484D, there) } else { rgb(0x0B2A33, 0.88 * there) });
        self.ring(at, (half - 0.8, half - 0.8), 1.4, rgb(0xE6FDFF, 0.55 * there));
        let arm = half * 0.34 * k;
        for by in [-1.0, 1.0] {
            self.line(&[(at.0 - arm, at.1 - arm * by), (at.0 + arm, at.1 + arm * by)], 2.2, rgb(0xFFFFFF, there));
        }
    }

    /// Stars that twinkle.
    fn sky(&mut self, time: f32, colour: u32, size: f32, pace: f32) {
        let [l, t, r, b] = self.edges;
        for n in 0..70 {
            let (x, y) = (mix(l, r, chance(n, 7)), mix(t, b, chance(n, 8)));
            let half = size * (1.0 + (n * 7 % 3) as f32);
            let there = 0.35 + 0.35 * (time * pace + n as f32 * 2.0).sin();
            self.disc((x, y), (half, half), rgb(colour, there));
        }
    }
}

impl Round {
    /// The upper edge of a wing, where its feathers grow: `up` from 0 at its foot to 1.
    fn shoulder(&self, side: f32, up: f32) -> Point {
        let (x, y) = bend([(95.0, 70.0), (120.0, -190.0), (290.0, -385.0), (600.0, -372.0)], up);
        (side * x, y + (self.wing(side, up).1 - self.wing(side, 0.0).1 + 480.0 * up) * 0.6)
    }

    /// One feather, from the edge of the wing past where the cards are. `long`: how much of it.
    fn feather(&self, side: f32, up: f32, long: f32, there: f32, to: &mut Painter) {
        let from = self.shoulder(side, up);
        let (x, y) = self.wing(side, up);
        // The ends lie on a wide bow around the cards. A wing opens like a fan.
        let end = (x + side * mix(20.0, 190.0, up.sqrt()), y + mix(150.0, 5.0, up));
        let end = (mix(from.0, end.0, long * to.alpha), mix(from.1, end.1, long * to.alpha));
        let (dx, dy) = (end.0 - from.0, end.1 - from.1);
        let far = dx.hypot(dy).max(1.0);
        // Straight up from it, on either side.
        let (nx, ny) = (dy / far * side, -dx / far * side);
        let bow = far * 0.13;
        let pull = |q: f32| (from.0 + dx * q + nx * bow, from.1 + dy * q + ny * bow);
        let axis = [from, pull(0.35), pull(0.75), end];
        const STEPS: usize = 18;
        let edge = |by: f32| -> Vec<Point> {
            let at = |n: usize| {
                // More of them where it is round.
                let q = 1.0 - (1.0 - n as f32 / STEPS as f32).powi(2);
                let (x, y) = bend(axis, q);
                let wide = mix(1.5, 47.0, soft(clear(q * 1.7))) * (1.0 - q.powi(7)).max(0.0).sqrt() * by;
                (x + nx * wide, y + ny * wide)
            };
            (0..=STEPS).map(at).collect()
        };
        let (above, below) = (edge(1.0), edge(-1.0));
        to.between(&above, &below, Fill::Plain, |n| rgb(0xA6DDEA, mix(0.10, 0.34, n as f32 / STEPS as f32) * there));
        to.line(&above, 1.8, rgb(0xE6FDFF, 0.62 * there));
        to.line(&below, 1.2, rgb(0xE6FDFF, 0.30 * there));
        let quill: Vec<Point> = (0..=8).map(|n| bend(axis, n as f32 / 8.0 * 0.93)).collect();
        to.line(&quill, 1.0, rgb(0xE6FDFF, 0.28 * there));
    }
}

/// A smooth line from one point to another with two that pull at it.
fn bend([a, b, c, d]: [Point; 4], t: f32) -> Point {
    let s = 1.0 - t;
    let (i, j, k, l) = (s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t);
    (i * a.0 + j * b.0 + k * c.0 + l * d.0, i * a.1 + j * b.1 + k * c.1 + l * d.1)
}

impl Round {
    /// Draws what is behind the cards. `speed`: how fast they turn, in steps a second.
    pub fn scenery(&self, speed: f32, to: &mut Painter) {
        let (t, turn) = (self.time, self.turn);
        match self.style {
            AltTab::Tunnel => {
                let at = (0.0, -40.0);
                to.glow(at, (330.0, 190.0), rgb(0x9FF0FF, 0.34));
                for n in 0..9 {
                    let deep = n as f32 + 1.0 - turn.rem_euclid(1.0);
                    let q = 1.0 / (0.30 + 0.34 * deep);
                    let there = clear(deep * 1.6) * clear((9.0 - deep) / 4.0);
                    to.ring(at, (430.0 * q, 212.0 * q), 1.2 + 3.0 * q, rgb(0xBFF3FF, 0.42 * there));
                }
            }
            AltTab::Wheel => {
                let ((x, y), (w, h)) = AXLE;
                for n in 0..12 {
                    let (sin, cos) = (n as f32 * TAU / 12.0 - turn * TAU / 6.0).sin_cos();
                    let (end, thin) = ((x + sin * w, y + cos * h), n % 2 == 1);
                    to.line(&[(x, y), end], if thin { 1.5 } else { 3.0 }, rgb(0xD7F7FF, if thin { 0.3 } else { 0.6 }));
                    let bright = 0.55 + 0.45 * (t * 4.0 + n as f32 * 2.0).sin();
                    to.glow(end, (20.0, 20.0), rgb(if thin { 0xFFD98A } else { 0x9FF0FF }, 0.6 * bright));
                    to.disc(end, (6.5, 6.5), rgb(if thin { 0xFFD98A } else { 0x9FF0FF }, bright));
                }
                to.ring((x, y), (w, h), 5.0, rgb(0xE6FBFF, 0.7));
                to.ring((x, y), (w * 0.923, h * 0.906), 2.0, rgb(0xE6FBFF, 0.4));
                to.disc((x, y), (26.0, 26.0), rgb(0xDFF9FF, 0.9));
            }
            AltTab::Film => {
                let half = |r: f32| mix(104.0, 176.0, soft(clear(1.0 - r.abs())));
                // Straight up from the film.
                let (nx, ny) = (0.225, 0.974);
                let edge = |by: f32| -> Vec<Point> {
                    let at = |n: i32| {
                        let r = n as f32 / 10.0;
                        let ((x, y), h) = (film(r), half(r) * by);
                        (x + nx * h, y + ny * h)
                    };
                    (-38..=38).map(at).collect()
                };
                let (above, below) = (edge(-1.0), edge(1.0));
                to.between(&above, &below, Fill::Plain, |_| rgb(0x06151B, 0.86));
                to.line(&above, 2.0, rgb(0xBFF0FF, 0.5));
                to.line(&below, 2.0, rgb(0xBFF0FF, 0.5));
                for n in -46..=46 {
                    let r = (n as f32 - (turn * 12.0).rem_euclid(1.0)) / 12.0;
                    let ((x, y), h) = (film(r), half(r) - 13.0);
                    for by in [-h, h] {
                        let (x, y) = (x + nx * by, y + ny * by);
                        to.line(&[(x - 6.8, y + 1.6), (x + 6.8, y - 1.6)], 9.0, rgb(0xDFF8FF, 0.8));
                    }
                }
            }
            AltTab::Waves => {
                let [l, _, r, b] = to.edges;
                for (y, f, there, colour) in
                    [(-198.0, 0.9, 0.35, 0x1C6B7C), (177.0, 1.25, 0.55, 0x2A93A6), (255.0, 1.6, 0.6, 0x5CC7D6)]
                {
                    let count = 40;
                    let at = |n: usize| {
                        let x = mix(l, r, n as f32 / count as f32);
                        let high =
                            (x * 0.0065 * f + t * 1.4 * f - turn * 2.0).sin() * 22.0 + (x * 0.014 - t).sin() * 8.0;
                        (x, y + (1.0 - to.alpha) * 300.0 + high)
                    };
                    let top: Vec<Point> = (0..=count).map(at).collect();
                    let foot: Vec<Point> = top.iter().map(|(x, _)| (*x, b)).collect();
                    to.between(&top, &foot, Fill::Plain, |_| rgb(colour, there));
                    to.line(&top, 3.0, rgb(0xE6FDFF, 0.6));
                }
            }
            AltTab::Clock => {
                let (at, (w, h)) = (FACE.0, (282.0, 132.0));
                let on = |angle: f32, far: f32| (at.0 + angle.sin() * w * far, at.1 - angle.cos() * h * far);
                to.disc(at, (w, h), rgb(0x0D3A46, 0.55));
                to.ring(at, (w, h), 4.0, rgb(0xD9F9FF, 0.7));
                for n in 0..60 {
                    let (angle, long) = (n as f32 * TAU / 60.0, n % 5 == 0);
                    let from = on(angle, if long { 0.88 } else { 0.94 });
                    to.line(&[from, on(angle, 0.97)], if long { 4.0 } else { 1.5 }, rgb(0xD9F9FF, 0.75));
                }
                let angle = turn * TAU / self.count.max(1) as f32;
                for n in (1..=8).rev() {
                    let there = 0.09 * clear(speed.abs());
                    to.line(&[at, on(angle - n as f32 * 0.07 * speed.signum(), 0.84)], 16.0, rgb(0x8FF0FF, there));
                }
                to.line(&[at, on(angle, 0.84)], 7.0, rgb(0x8FF0FF, 1.0));
                to.disc(at, (14.0, 14.0), rgb(0xFFFFFF, 1.0));
            }
            AltTab::Flower => {
                let (x, y) = FACE.0;
                let open = to.alpha;
                for n in 0..10 {
                    let angle = n as f32 * PI / 5.0 + 0.1 * (t * 0.6).sin();
                    let (sin, cos) = angle.sin_cos();
                    let side = |by: f32| -> Vec<Point> {
                        let at = |n: i32| {
                            let edge = [(0.0, 0.0), (105.0 * by, -110.0), (92.0 * by, -300.0), (0.0, -356.0)];
                            let (a, b) = bend(edge, n as f32 / 16.0);
                            (x + (a * cos - b * sin) * 1.95 * open, y + (a * sin + b * cos) * open)
                        };
                        (0..=16).map(at).collect()
                    };
                    let (left, right, there) = (side(-1.0), side(1.0), if n % 2 == 1 { 0.45 } else { 0.75 });
                    to.between(&left, &right, Fill::Plain, |n| {
                        let q = n as f32 / 16.0;
                        [1.0, mix(0.82, 0.44, q), mix(0.90, 0.68, q), there * mix(0.85, 0.35, q)]
                    });
                    to.line(&left, 1.5, rgb(0xFFE3F1, 0.5 * there));
                    to.line(&right, 1.5, rgb(0xFFE3F1, 0.5 * there));
                }
            }
            AltTab::Hole => {
                let at = FACE.0;
                to.glow(at, (720.0, 390.0), rgb(0xFF9A3D, 0.75));
                for n in 0..26usize {
                    let i = n as f32;
                    let f = (i / 26.0 + t * 0.05 * (1 + n % 3) as f32).rem_euclid(1.0);
                    let half = (720.0 - f * 455.0, 366.0 - f * 186.0);
                    let colour = rgb(if n.is_multiple_of(3) { 0x9FE9FF } else { 0xFFB866 }, 0.55 * (PI * f).sin());
                    // Pieces of a ring that run around.
                    let (long, gap) = (0.12 + i * 0.045, 0.38 + i * 0.06);
                    let count = (TAU / (long + gap)).round().max(1.0);
                    for piece in 0..count as usize {
                        let from = t * (0.25 + i * 0.018) + piece as f32 * TAU / count;
                        to.arc(at, half, (from, from + long), 1.0 + 3.0 * f, colour);
                    }
                }
                to.disc(at, (262.0, 174.0), rgb(0x000000, 1.0));
                to.ring(at, (262.0, 174.0), 5.0, rgb(0xFFD9A0, 1.0));
            }
            AltTab::Wings => {
                for side in [-1.0, 1.0] {
                    to.glow((side * 400.0, -60.0), (460.0, 420.0), rgb(0x7FD6EA, 0.30));
                    // Long feathers, and short ones over them where they grow.
                    for (count, long, there) in [(FEATHERS, 1.0, 1.0), (FEATHERS - 3, 0.52, 0.8)] {
                        for n in 0..count {
                            self.feather(side, n as f32 / (count - 1) as f32, long, there, to);
                        }
                    }
                    let edge: Vec<Point> = (0..=24).map(|n| self.shoulder(side, n as f32 / 24.0)).collect();
                    to.line(&edge, 9.0, rgb(0x9FDDEB, 0.30));
                    to.line(&edge, 2.6, rgb(0xF2FEFF, 0.85));
                }
            }
            _ => {}
        }
    }
}

impl View {
    /// Draws what is behind the cards and what is above them. `cards`: as they are now, in the
    /// order of the windows. `roots`: where on the screen the icon of each is, if anywhere.
    pub fn scenery(&self, cards: &[(Pose, Own)], roots: &[Option<Point>], below: &mut Painter, above: &mut Painter) {
        let t = self.time;
        // What the card really shows, as it may still be on its way.
        let at = |to: &Painter, pose: &Pose| (to.point_at(pose.x, pose.y), pose.w / to.unit, pose.h / to.unit);
        match self.style {
            WinTab::Theatre => {
                let [l, _, r, b] = below.edges;
                let floor = |y: f32| [(l, y), (r, y)];
                let there = |n: usize| rgb(0x9FE6F2, if n == 0 { 0.0 } else { 0.20 });
                let (from, to) = (floor(20.0), floor(b));
                below.between(&[from[0], to[0]], &[from[1], to[1]], Fill::Plain, there);
            }
            WinTab::Water => {
                let chosen = cards.iter().max_by(|a, b| a.1.pick.total_cmp(&b.1.pick));
                let Some((pose, own)) = chosen else { return };
                let ((x, y), w, h) = at(below, pose);
                for n in 0..3 {
                    let f = (t * 0.35 + n as f32 / 3.0).rem_euclid(1.0);
                    let far = 30.0 + 150.0 * f;
                    let half = (w / 2.0 + far, h / 2.0 + far * 0.8);
                    below.ring((x, y), half, 3.0, rgb(0xD8FBFF, (1.0 - f) * 0.4 * own.pick));
                }
            }
            WinTab::Hall => {
                let (far, near) = (-1500.0, -120.0);
                let seen = |side: f32, up: f32, z: f32| {
                    let q = EYE / (EYE - z);
                    (side * (wall(z) + 26.0) * q, -22.0 + up * 372.0 * q)
                };
                for up in [-1.0, 1.0] {
                    let (deep, front) =
                        ([seen(-1.0, up, far), seen(1.0, up, far)], [seen(-1.0, up, near), seen(1.0, up, near)]);
                    let there = move |n: usize| rgb(0x8FD8E6, if n == 0 { 0.05 } else { 0.20 });
                    below.between(&[deep[0], front[0]], &[deep[1], front[1]], Fill::Plain, there);
                    for side in 0..2 {
                        below.line(&[deep[side], front[side]], 2.5, rgb(0xD8FBFF, 0.45));
                    }
                    below.line(&deep, 2.0, rgb(0xD8FBFF, 0.35));
                }
                for side in [-1.0, 1.0] {
                    below.line(&[seen(side, -1.0, far), seen(side, 1.0, far)], 2.0, rgb(0xD8FBFF, 0.35));
                }
            }
            WinTab::Roots => {
                let foot = below.edges[3];
                for (n, (pose, own)) in cards.iter().enumerate() {
                    let ((x, y), _, h) = at(below, pose);
                    let Some((from, top)) = roots.get(n).copied().flatten().map(|(x, y)| below.point_at(x, y)) else {
                        continue;
                    };
                    let (p, b) = (own.pick, y + h / 2.0 - 4.0);
                    let (from_y, middle) = (top.min(foot), mix(top.min(foot), b, 0.5));
                    let (wide, thin, end) = (13.0 + p * 5.0, 4.0 + p * 3.0, 30.0 + p * 18.0);
                    let sways = (t * 1.6 + n as f32).sin() * 9.0;
                    let side = |by: f32| -> Vec<Point> {
                        let edge = [
                            (from + wide * by, from_y),
                            (from + thin * by, middle + 40.0),
                            (x + sways + thin * by, middle + 10.0),
                            (x + end * by, b),
                        ];
                        (0..=24).map(|n| bend(edge, n as f32 / 24.0)).collect()
                    };
                    below.between(&side(-1.0), &side(1.0), Fill::Glass, |_| {
                        rgb(0xC9F6FF, (0.50 + 0.45 * p) * pose.alpha)
                    });
                }
            }
            WinTab::Line => {
                let grid = self.grid();
                let [l, _, r, _] = above.edges;
                let up = 60.0 * (1.0 - above.alpha);
                for row in 0..grid.rows {
                    let at = |n: i32| {
                        let x = mix(l, r, n as f32 / 40.0);
                        (x, self.rope(row, x) - up)
                    };
                    let points: Vec<Point> = (0..=40).map(at).collect();
                    let shadow: Vec<Point> = points.iter().map(|(x, y)| (*x, y + 5.0)).collect();
                    above.line(&shadow, 4.0, rgb(0x00161C, 0.25));
                    above.line(&points, 3.5, rgb(0xE8FBFF, 0.85));
                }
                for (pose, _) in cards {
                    let ((x, y), w, h) = at(above, pose);
                    let (sin, cos) = pose.tilted.sin_cos();
                    for off in [-0.35, 0.35] {
                        let on = |up: f32| {
                            let (a, b) = (off * w, -h / 2.0 + up);
                            (x + a * cos - b * sin, y + a * sin + b * cos)
                        };
                        above.line(&[on(-24.0), on(16.0)], 13.0, rgb(0x0A2F3A, 0.35 * pose.alpha));
                        above.line(&[on(-23.0), on(15.0)], 10.0, rgb(0xDFFAFF, 0.95 * pose.alpha));
                    }
                }
            }
            WinTab::Lamps => {
                let [l, top, r, b] = below.edges;
                for n in 0..26 {
                    let size = 1.0 + (n * 7 % 3) as f32;
                    let long = b - top;
                    let up = (chance(n, 9) * long + t * (14.0 + size * 9.0)).rem_euclid(long);
                    let x = mix(l, r, chance(n, 10)) + (t * 0.5 + n as f32).sin() * 16.0;
                    let there = (0.35 + size * 0.12) * clear(up / 90.0) * clear((long - up) / 90.0);
                    below.disc((x, b - up), (4.0 + size * 2.0, 6.0 + size * 2.6), rgb(0xFFC46B, there));
                }
                for (n, (pose, own)) in cards.iter().enumerate() {
                    let ((x, y), w, h) = at(below, pose);
                    let k = 0.85 + 0.15 * (t * 5.0 + n as f32 * 4.0).sin();
                    let there = k * (0.62 + 0.38 * own.pick) * pose.alpha;
                    below.glow((x, y + 24.0), (w * 0.86, h * 1.05), rgb(0xFFA743, there));
                    let flame = (x, y + h / 2.0 + 10.0);
                    below.glow(flame, (w * 0.24, 38.0 * k), rgb(0xFFC25C, there));
                    below.disc(flame, (w * 0.068, 11.0 * k), rgb(0xFFF0B8, k * pose.alpha));
                }
            }
            WinTab::Planets => {
                below.sky(t, 0xFFFFFF, 0.8, 2.0);
                let (middle, (w, h)) = self.orbit();
                below.glow(middle, (560.0, 340.0), rgb(0xFFB347, 0.8));
                for (by, width, there) in [(0.86, 1.2, 0.25), (1.0, 2.5, 0.6), (1.14, 1.2, 0.25)] {
                    below.ring(middle, (w * by, h * by), width, rgb(0xBFF3FF, there));
                }
            }
            WinTab::Stars => {
                below.sky(t, 0xDFF8FF, 1.0, 1.7);
                let count = cards.len();
                // From each to the next, and from the last one back into the middle of them.
                let links = (1..count).map(|n| (n - 1, n)).chain((count > 3).then(|| (count - 1, count / 3)));
                for (a, b) in links {
                    let ((from, ..), (to, ..)) = (at(below, &cards[a].0), at(below, &cards[b].0));
                    let on = cards[a].1.pick.max(cards[b].1.pick);
                    below.line(&[from, to], 2.0 + 2.5 * on, rgb(0xA9EFFF, 0.45 + 0.5 * on));
                    let f = (t * 0.35 + a as f32 * 0.17).rem_euclid(1.0);
                    let spark = (mix(from.0, to.0, f), mix(from.1, to.1, f));
                    below.glow(spark, (20.0, 20.0), rgb(0xBFF3FF, 0.7));
                    below.disc(spark, (5.0, 5.0), rgb(0xFFFFFF, 1.0));
                }
                for (pose, own) in cards {
                    let ((x, y), w, h) = at(below, pose);
                    below.glow((x, y), (w * 0.75, h * 0.85), rgb(0x9FE9FF, 0.22 + 0.3 * own.pick));
                }
            }
            WinTab::Shelf => {
                let grid = self.grid();
                // They grow out of the middle.
                let long = (grid.columns as f32 * grid.step.0 / 2.0 + 46.0).min(785.0) * mix(0.55, 1.0, below.alpha);
                for row in 0..grid.rows {
                    let (floor, deep) = self.shelf(row);
                    let (back, front) = (floor - deep * 0.28, floor + deep);
                    let (narrow, thick) = (long - deep * 0.7, (deep * 0.13).max(4.0));
                    let there = |n: usize| rgb(0xA6DDEA, if n == 0 { 0.10 } else { 0.34 });
                    below.between(
                        &[(-narrow, back), (-long, front)],
                        &[(narrow, back), (long, front)],
                        Fill::Plain,
                        there,
                    );
                    below.line(&[(-narrow, back), (narrow, back)], 1.2, rgb(0xE6FDFF, 0.30));
                    for side in [-1.0, 1.0] {
                        below.line(&[(side * narrow, back), (side * long, front)], 1.2, rgb(0xE6FDFF, 0.40));
                    }
                    // The edge of the glass, with the light in it, and what it throws below.
                    let ends = |y: f32| [(-long, y), (long, y)];
                    let edge = |to: &mut Painter, from: f32, till: f32, first: f32, last: f32, colour: u32| {
                        let ([a, b], [c, d]) = (ends(from), ends(till));
                        let there = |n: usize| rgb(colour, if n == 0 { first } else { last });
                        to.between(&[a, c], &[b, d], Fill::Plain, there);
                    };
                    edge(above, front + thick, front + thick + deep * 0.4, 0.28, 0.0, 0x00161C);
                    edge(above, front, front + thick, 0.62, 0.34, 0x8FD0DF);
                    above.line(&ends(front), 1.8, rgb(0xF2FEFF, 0.95));
                }
                for (n, (pose, own)) in cards.iter().enumerate() {
                    if own.pick > 0.0 && n < self.count {
                        let ((x, _), w, _) = at(below, pose);
                        let (floor, deep) = self.shelf(grid.row(n).0);
                        let there = own.pick.min(1.0) * pose.alpha;
                        below.glow((x, floor + deep * 0.35), (w * 0.72, deep * 1.1), rgb(0x9FF0FF, 0.8 * there));
                        above.glow((x, floor + deep), (w * 0.60, deep * 0.22), rgb(0xBFF6FF, there));
                    }
                }
            }
            WinTab::Comb => {
                let comb = self.comb();
                let (w, h) = comb.half;
                let cell = |(x, y): Point, by: f32| cell((x, y), (w * by, h * by));
                // The rest of the comb is empty.
                let [l, top, r, b] = below.edges;
                let middle = MIDDLE;
                let (rows, columns) = (((b - top) / h / 1.5) as i32 + 2, ((r - l) / w / 2.0) as i32 + 2);
                let used: Vec<_> = (0..cards.len()).map(|n| comb.at(n)).collect();
                for row in -rows / 2..=comb.rows as i32 + rows / 2 {
                    for column in -columns / 2..=comb.columns as i32 + columns / 2 {
                        let (x, y) = comb.cell(row, column);
                        let far = (x / r).hypot(y / (b - top) * 1.7);
                        // Nobody sees those beyond the edges of the screen.
                        let seen = x + w > l && x - w < r && y + middle + h > top && y + middle - h < b;
                        if seen && far < 1.15 && !used.contains(&(row, column)) {
                            let there = 0.30 * (1.15 - far);
                            let (left, right) = cell((x, y + middle), 0.965);
                            below.between(&left, &right, Fill::Plain, |_| rgb(0x8FD0DF, there * 0.35));
                            below.line(&around(left, right), 1.4, rgb(0xDFFAFF, there * 1.6));
                        }
                    }
                }
                for (pose, own) in cards {
                    let ((x, y), ..) = at(below, pose);
                    let p = own.pick.clamp(0.0, 1.0);
                    let breath = 1.0 + 0.014 * (t * 1.5 + x * 0.004 + (y - middle) * 0.006).sin();
                    let there = pose.alpha;
                    if p > 0.0 {
                        below.glow((x, y), (w * 1.5, h * 1.5), rgb(0x9FF0FF, 0.75 * p * there));
                    }
                    let (left, right) = cell((x, y), 0.965 * breath * (1.0 + 0.04 * p));
                    let last = left.len() as f32 - 1.0;
                    below.between(&left, &right, Fill::Plain, |n| {
                        rgb(0xA6DDEA, mix(0.44, 0.16, n as f32 / last) * (1.0 + 0.4 * p) * there)
                    });
                    below.line(&around(left, right), 2.0 + 2.2 * p, rgb(0xE6FDFF, (0.62 + 0.38 * p) * there));
                }
            }
            _ => {}
        }
    }
}

/// A cell of a comb: its left side and its right one, from the top to the bottom. The corners are
/// a little round.
fn cell((x, y): Point, (w, h): Point) -> (Vec<Point>, Vec<Point>) {
    let ends = [(0.0, -h), (w, -h / 2.0), (w, h / 2.0), (0.0, h)];
    let towards = |a: Point, b: Point, by: f32| (mix(a.0, b.0, by), mix(a.1, b.1, by));
    // Nobody sees more on a small one.
    let steps = if h > 130.0 { 6 } else { 3 };
    let mut side = Vec::new();
    for n in 0..4 {
        let here = ends[n];
        // The next corner at each side; of the top and the foot one lies on the other half.
        let before = if n == 0 { (-w, -h / 2.0) } else { ends[n - 1] };
        let after = if n == 3 { (-w, h / 2.0) } else { ends[n + 1] };
        let (from, to) = (towards(here, before, 0.14), towards(here, after, 0.14));
        for step in 0..=steps {
            let point = bend([from, towards(from, here, 0.6), towards(to, here, 0.6), to], step as f32 / steps as f32);
            if point.0 >= -1e-3 {
                side.push(point);
            }
        }
    }
    let at = |by: f32| side.iter().map(|(a, b)| (x + a * by, y + b)).collect();
    (at(-1.0), at(1.0))
}

/// All around it, and a little on, so that its ends meet.
fn around(left: Vec<Point>, right: Vec<Point>) -> Vec<Point> {
    let mut all = right;
    all.extend(left.into_iter().rev().skip(1));
    let next = all.get(1).copied();
    all.extend(next);
    all
}

/// Whether there is anything around the cards that moves by itself.
fn lives(style: WinTab) -> bool {
    !matches!(
        style,
        WinTab::Desk
            | WinTab::Theatre
            | WinTab::Dome
            | WinTab::Tiles
            | WinTab::Hall
            | WinTab::Lens
            | WinTab::Shelf
            | WinTab::Windows
    )
}

/// The same for the cards one goes through.
fn stirs(style: AltTab) -> bool {
    matches!(style, AltTab::Wheel | AltTab::Waves | AltTab::Flower | AltTab::Hole | AltTab::Wings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{card, tests::ROOM};

    const PLACE: Rect = Rect { l: 0, t: 0, r: 3200, b: 2000 };

    fn is_sound(what: &str, corners: &[Corner]) {
        assert_eq!(corners.len() % 3, 0, "{what}");
        assert!(corners.len() < 30_000, "{what}: {}", corners.len());
        for corner in corners {
            let numbers = corner.at.iter().chain(&corner.across).chain(&corner.colour);
            assert!(numbers.clone().all(|n| n.is_finite()), "{what}: {corner:?}");
            assert!(corner.at.iter().all(|n| n.abs() < 20_000.0), "{what}: {corner:?}");
            assert!((0.0..=1.0).contains(&corner.colour[3]), "{what}: {corner:?}");
        }
    }

    #[test]
    fn everything_around_the_cards_can_be_drawn() {
        for style in AltTab::ALL {
            for (count, turn, time) in [(1, 0.0, 0.0), (2, 1.4, 1e3), (7, -3.3, 7.0), (30, 1e4, 1e5)] {
                for alpha in [0.0, 0.4, 1.0, 1.2] {
                    let mut to = Painter::new(ROOM, PLACE, alpha);
                    Round { style: *style, count, turn, time, room: ROOM }.scenery(turn, &mut to);
                    is_sound(&format!("{style:?}"), &to.corners);
                    assert!(!stirs(*style) || !to.corners.is_empty(), "{style:?}");
                }
            }
        }
        for style in WinTab::ALL {
            for (count, time) in [(1, 0.0), (2, 1e3), (7, 7.0), (30, 1e5)] {
                let view = View {
                    style: *style,
                    count,
                    room: ROOM,
                    time,
                    pointer: (0.3, -1.0),
                    eye: (0.0, 0.0),
                    spin: 1.0,
                    open: 0.7,
                };
                let own = |n| Own { pick: if n == 0 { 1.0 } else { 0.0 }, swing: 0.2 };
                let cards: Vec<_> =
                    (0..count).map(|n| (view.lay(n, own(n), card((1600.0, 1000.0), ROOM)), own(n))).collect();
                let (mut below, mut above) = (Painter::new(ROOM, PLACE, 0.7), Painter::new(ROOM, PLACE, 0.7));
                view.scenery(&cards, &[Some((900.0, 1900.0)), None], &mut below, &mut above);
                is_sound(&format!("{style:?} below"), &below.corners);
                is_sound(&format!("{style:?} above"), &above.corners);
            }
        }
    }

    #[test]
    fn what_is_around_the_cards_takes_the_colours_of_the_dock() {
        let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|n| (a[n] - b[n]).abs() < 0.01);
        let of = |colour: u32, dyes: Dyes| {
            let [r, g, b, _] = rgb(colour, 1.0);
            dyes.dye([r, g, b])
        };
        let (green, pink, grey) = ([0.0, 0.3, 0.1], [1.0, 0.4, 0.7], [0.3; 3]);
        let dyes = Dyes { glass: green, accent: pink };
        // A wave is glass, a lamp is a light, and each is as light as before.
        let [r, g, b] = of(0x2A93A6, dyes);
        assert!(r < b && b < g && (g - 166.0 / 255.0).abs() < 0.01, "{r} {g} {b}");
        let [r, g, b] = of(0xFFA743, dyes);
        assert!(g < b && b < r && r > 0.99, "{r} {g} {b}");
        assert!(near(of(0xFFFFFF, dyes), [1.0; 3]) && near(of(0x000000, dyes), [0.0; 3]));
        // A dock without a colour gives none.
        assert!(near(of(0x5CC7D6, Dyes { glass: grey, accent: grey }), [214.0 / 255.0; 3]));
        assert!(near(of(0x5CC7D6, Dyes { glass: [0.0; 3], accent: grey }), [214.0 / 255.0; 3]));
        let mut to = Painter::new(ROOM, PLACE, 1.0).dyed(dyes);
        to.disc((0.0, 0.0), (1.0, 1.0), rgb(0x2A93A6, 0.5));
        assert!(to.corners.iter().all(|corner| corner.colour[1] > corner.colour[2] && corner.colour[3] == 0.5));
    }

    /// The triangles of a line lie on both sides of it, and it is as wide as it should be.
    #[test]
    fn a_line_is_as_wide_as_wanted() {
        let mut to = Painter::new(ROOM, PLACE, 1.0);
        to.line(&[(-100.0, 0.0), (100.0, 0.0)], 10.0, rgb(0xFFFFFF, 1.0));
        let ys: Vec<f32> = to.corners.iter().map(|corner| corner.at[1] - to.middle.1).collect();
        let (low, high) = (ys.iter().copied().fold(0.0, f32::min), ys.iter().copied().fold(0.0, f32::max));
        assert_eq!((low, high), (-5.0 * to.unit - 0.5, 5.0 * to.unit + 0.5));
        assert_eq!(rgb(0xFF8000, 0.5), [1.0, 128.0 / 255.0, 0.0, 0.5]);
    }
}
