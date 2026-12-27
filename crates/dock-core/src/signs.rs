//! The signs for the net, the sound and the battery, drawn here so that they are one family:
//! lines of one strength, one height, and nothing but ink from edge to edge. The font of
//! Windows leaves another margin around each of them.

/// At 96 dpi: how tall every picture is, and how strong a line.
pub const TALL: f32 = 22.0;
const LINE: f32 = 1.5;
/// What is not lit still shows how much there could be.
const DIM: f32 = 0.34;
/// The free ring around what lies over something else.
const RING: f32 = 1.4;
/// So little is left that the battery warns.
const LOW: u8 = 20;
const WARNS: [f32; 3] = [0.98, 0.50, 0.38];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sign {
    /// How many of the dot and the three waves are lit.
    Wifi(u8),
    /// By cable.
    Wired,
    /// Connected, but the internet does not answer.
    Local,
    Offline,
    /// How many of the two waves are lit.
    Volume(u8),
    Muted,
    Battery {
        percent: u8,
        plugged: bool,
    },
    /// Tiles of different sizes: Start has four that are alike.
    Tiles,
}

type Point = (f32, f32);

/// How far `p` is from the line between two points.
fn line(p: Point, a: Point, b: Point) -> f32 {
    let (dx, dy, x, y) = (b.0 - a.0, b.1 - a.1, p.0 - a.0, p.1 - a.1);
    let along = ((x * dx + y * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - dx * along).hypot(y - dy * along)
}

/// How far `p` is from an arc around `c` that opens `half` to both sides of `towards`.
fn arc(p: Point, c: Point, radius: f32, towards: f32, half: f32) -> f32 {
    let (x, y) = (p.0 - c.0, p.1 - c.1);
    let off = (y.atan2(x) - towards + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU) - std::f32::consts::PI;
    if off.abs() <= half {
        return (x.hypot(y) - radius).abs();
    }
    let end = towards + half.copysign(off);
    (x - radius * end.cos()).hypot(y - radius * end.sin())
}

/// How far `p` is outside of a box with round corners.
fn slab(p: Point, [l, t, r, b]: [f32; 4], radius: f32) -> f32 {
    let x = (p.0 - (l + r) / 2.0).abs() - (r - l) / 2.0 + radius;
    let y = (p.1 - (t + b) / 2.0).abs() - (b - t) / 2.0 + radius;
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - radius
}

/// How far `p` is from the edge of a shape; less than nothing inside of it.
fn shape(p: Point, corners: &[Point]) -> f32 {
    let (mut near, mut inside) = (f32::MAX, false);
    for (n, a) in corners.iter().enumerate() {
        let b = corners[(n + 1) % corners.len()];
        near = near.min(line(p, *a, b));
        if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
            inside = !inside;
        }
    }
    if inside { -near } else { near }
}

/// The ink on one point.
struct Ink {
    scale: f32,
    alpha: f32,
    warns: f32,
}

impl Ink {
    fn covered(&self, outside: f32) -> f32 {
        (0.5 - outside * self.scale).clamp(0.0, 1.0)
    }

    fn fill(&mut self, outside: f32, alpha: f32) {
        self.alpha = self.alpha.max(self.covered(outside) * alpha);
    }

    fn stroke(&mut self, away: f32, alpha: f32) {
        self.fill(away - LINE / 2.0, alpha);
    }

    fn cut(&mut self, outside: f32) {
        self.alpha *= 1.0 - self.covered(outside);
    }
}

impl Sign {
    /// At 96 dpi. The ink reaches from edge to edge.
    pub fn wide(self) -> f32 {
        match self {
            Self::Wifi(_) | Self::Wired | Self::Local | Self::Offline => 17.0,
            Self::Volume(_) | Self::Muted | Self::Tiles => 16.0,
            Self::Battery { .. } => 20.0,
        }
    }

    /// `p` counts from the middle of the left edge.
    fn at(self, p: Point, ink: &mut Ink) {
        const UP: f32 = -std::f32::consts::FRAC_PI_2;
        let lit = |on: bool| if on { 1.0 } else { DIM };
        match self {
            Self::Wifi(_) | Self::Local | Self::Offline => {
                let bars = if let Self::Wifi(bars) = self { bars.max(1) } else { 0 };
                let foot = (8.5, 4.8);
                ink.fill((p.0 - foot.0).hypot(p.1 - foot.1) - 1.7, lit(bars > 0));
                for (n, radius) in [(2, 4.3), (3, 7.6), (4, 10.9)] {
                    ink.stroke(arc(p, foot, radius, UP, std::f32::consts::FRAC_PI_4), lit(bars >= n));
                }
                let over = match self {
                    Self::Local => line(p, (8.5, -4.6), (8.5, 1.2)).min(line(p, (8.5, 5.2), (8.5, 5.3)) - 0.3),
                    Self::Offline => line(p, (2.6, -5.9), (14.4, 5.9)),
                    _ => return,
                };
                ink.cut(over - LINE / 2.0 - RING);
                ink.stroke(over, 1.0);
            }
            Self::Wired => {
                ink.stroke(slab(p, [0.75, -5.75, 16.25, 2.75], 2.0).abs(), 1.0);
                ink.stroke(line(p, (8.5, 3.0), (8.5, 5.75)).min(line(p, (5.0, 5.75), (12.0, 5.75))), 1.0);
            }
            Self::Volume(_) | Self::Muted => {
                let horn = [(0.75, -2.4), (3.4, -2.4), (7.6, -5.8), (7.6, 5.8), (3.4, 2.4), (0.75, 2.4)];
                ink.stroke(shape(p, &horn).abs(), 1.0);
                if let Self::Volume(waves) = self {
                    for (n, radius) in [(1, 4.7), (2, 8.1)] {
                        ink.stroke(arc(p, (7.1, 0.0), radius, 0.0, 0.72), lit(waves >= n));
                    }
                } else {
                    let cross = line(p, (10.4, -2.4), (15.2, 2.4)).min(line(p, (10.4, 2.4), (15.2, -2.4)));
                    ink.stroke(cross, 1.0);
                }
            }
            Self::Tiles => {
                for tall in [[0.75, -5.75, 6.25, 1.25], [9.75, -1.25, 15.25, 5.75]] {
                    ink.stroke(slab(p, tall, 1.7).abs(), 1.0);
                }
                for low in [[0.0, 3.8, 7.0, 6.5], [9.0, -6.5, 16.0, -3.8]] {
                    ink.fill(slab(p, low, 1.2), 1.0);
                }
            }
            Self::Battery { percent, plugged } => {
                let [l, r] = [2.7, 14.3];
                let full = l + (r - l) * f32::from(percent.min(100)) / 100.0;
                if percent > 0 {
                    let level = slab(p, [l, -2.8, full.max(l + 1.0), 2.8], 1.3_f32.min((full - l).max(1.0) / 2.0));
                    // The bolt has to stand out from it.
                    ink.fill(level, if plugged { 0.42 } else { 0.9 });
                    if percent <= LOW && !plugged {
                        ink.warns = ink.covered(level - 0.5);
                    }
                }
                ink.stroke(slab(p, [0.75, -4.75, 16.25, 4.75], 2.9).abs(), 1.0);
                ink.fill(slab(p, [18.2, -2.0, 19.9, 2.0], 0.8), 1.0);
                if plugged {
                    let bolt = [(9.8, -5.6), (5.2, 0.8), (8.1, 0.8), (7.2, 5.6), (11.8, -0.8), (8.9, -0.8)];
                    let bolt = shape(p, &bolt) - 0.4;
                    ink.cut(bolt - RING);
                    ink.fill(bolt, 1.0);
                }
            }
        }
    }

    /// The picture at this scale: how wide, how tall, and blue, green, red and alpha of each
    /// point; the colours are already multiplied by alpha.
    pub fn draw(self, colour: [f32; 4], scale: f32) -> (u32, u32, Vec<u8>) {
        let (w, h) = ((self.wide() * scale).ceil() as u32, (TALL * scale).round() as u32);
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut ink = Ink { scale, alpha: 0.0, warns: 0.0 };
                self.at(((x as f32 + 0.5) / scale, (y as f32 + 0.5 - h as f32 / 2.0) / scale), &mut ink);
                let alpha = ink.alpha * colour[3];
                let part = |n: usize| ((colour[n] + (WARNS[n] - colour[n]) * ink.warns) * alpha * 255.0).round() as u8;
                bgra.extend([part(2), part(1), part(0), (alpha * 255.0).round() as u8]);
            }
        }
        (w, h, bgra)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const WHITE: [f32; 4] = [1.0; 4];

    /// The first and the last column and row with ink that can be seen, and all the ink.
    fn ink(sign: Sign, scale: f32) -> ([u32; 4], f32) {
        let (w, _, bgra) = sign.draw(WHITE, scale);
        let (mut edge, mut all) = ([u32::MAX, u32::MAX, 0, 0], 0.0);
        for (n, dot) in bgra.as_chunks::<4>().0.iter().enumerate() {
            let (x, y) = (n as u32 % w, n as u32 / w);
            all += f32::from(dot[3]) / 255.0;
            if dot[3] > 60 {
                edge = [edge[0].min(x), edge[1].min(y), edge[2].max(x + 1), edge[3].max(y + 1)];
            }
        }
        (edge, all / (scale * scale))
    }

    fn all() -> Vec<Sign> {
        let mut all = vec![Sign::Wired, Sign::Local, Sign::Offline, Sign::Muted, Sign::Tiles];
        all.extend((0..=4).map(Sign::Wifi));
        all.extend((0..=2).map(Sign::Volume));
        for plugged in [false, true] {
            all.extend([0, 1, 9, 50, 100].map(|percent| Sign::Battery { percent, plugged }));
        }
        all
    }

    #[test]
    fn the_ink_reaches_from_edge_to_edge() {
        for scale in [1.0, 1.25, 1.5, 2.0] {
            for sign in all() {
                let (w, ..) = sign.draw(WHITE, scale);
                let ([l, _, r, _], _) = ink(sign, scale);
                assert!(l <= 1 && w - r <= 1, "{sign:?} at {scale}: {l} to {r} of {w}");
            }
        }
    }

    #[test]
    fn they_are_of_one_height_and_stand_in_the_middle() {
        for sign in all() {
            let (_, h, _) = sign.draw(WHITE, 4.0);
            let ([_, t, _, b], _) = ink(sign, 4.0);
            let tall = (b - t) as f32 / 4.0;
            assert!((11.0..=13.6).contains(&tall), "{sign:?} is {tall} tall");
            assert!((t as f32 - (h - b) as f32).abs() / 4.0 <= 0.6, "{sign:?}: {t} above, {} below", h - b);
        }
    }

    #[test]
    fn none_is_much_heavier_than_another() {
        let weights = [Sign::Wifi(4), Sign::Volume(2), Sign::Battery { percent: 60, plugged: false }, Sign::Tiles]
            .map(|sign| ink(sign, 4.0).1);
        let (least, most) = weights.iter().fold((f32::MAX, 0.0f32), |(l, m), w| (l.min(*w), m.max(*w)));
        assert!(most / least < 1.75, "{weights:?}");
    }

    #[test]
    fn more_is_more_ink() {
        let grows = |signs: Vec<Sign>| signs.windows(2).all(|pair| ink(pair[0], 2.0).1 < ink(pair[1], 2.0).1);
        assert!(grows((1..=4).map(Sign::Wifi).collect()));
        assert!(grows((0..=2).map(Sign::Volume).collect()));
        assert!(grows([0, 10, 40, 70, 100].map(|percent| Sign::Battery { percent, plugged: false }).to_vec()));
    }

    #[test]
    fn an_almost_empty_battery_warns_unless_it_is_charged() {
        let red = |percent, plugged| {
            let (_, _, bgra) = Sign::Battery { percent, plugged }.draw(WHITE, 2.0);
            bgra.as_chunks::<4>().0.iter().any(|dot| dot[2] > dot[0].saturating_add(60))
        };
        assert_eq!([red(15, false), red(15, true), red(60, false)], [true, false, false]);
    }
}
