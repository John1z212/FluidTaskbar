//! All windows at once, in one of the ways Win+Tab shows them. Where each card is, see `cards`.
//! Lengths are points of the space of the cards, counted from its middle.

use std::f32::consts::{PI, TAU};

use crate::{
    cards::{CARD, EYE, Pose, Spot, clear, mix, soft, unit},
    config::WinTab,
    geometry::Rect,
    switch::Way,
};

/// The part of the space where cards may be. What is below it belongs to the dock.
const WIDE: f32 = 1548.0;
const TOP: f32 = -398.0;
const BOTTOM: f32 = 326.0;
pub(crate) const MIDDLE: f32 = (TOP + BOTTOM) / 2.0;
/// No card is larger than this.
const LARGEST: f32 = 0.78;

/// A number from 0 to 1 that is always the same for the `n`th one.
pub fn chance(n: usize, of: usize) -> f32 {
    ((n as f32 * 12.9898 + of as f32 * 78.233 + 3.1).sin() * 43758.547).rem_euclid(1.0)
}

/// Cards next to each other in rows, as large as they fit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grid {
    pub count: usize,
    pub columns: usize,
    pub rows: usize,
    pub scale: f32,
    /// From one to the next.
    pub step: (f32, f32),
}

impl Grid {
    /// `gap`: between two of them.
    pub fn new(count: usize, (wide, tall): (f32, f32), gap: (f32, f32), largest: f32) -> Self {
        let count = count.max(1);
        let made = (1..=count).map(|columns| {
            let rows = count.div_ceil(columns);
            let step = (wide / columns as f32, tall / rows as f32);
            let scale = ((step.0 - gap.0) / CARD.0).min((step.1 - gap.1) / CARD.1).clamp(0.02, largest);
            Self { count, columns, rows, scale, step }
        });
        // Of two that are as good the one with fewer columns is rounder.
        let mut best = made.reduce(|best, next| if next.scale > best.scale + 0.001 { next } else { best });
        let grid = best.get_or_insert(Self { count, columns: 1, rows: 1, scale: largest, step: (wide, tall) });
        // Few cards stand together.
        grid.step.0 = grid.step.0.min(CARD.0 * grid.scale + gap.0 * 1.6);
        grid.step.1 = grid.step.1.min(CARD.1 * grid.scale + gap.1 * 1.6);
        *grid
    }

    /// The row of a card, and how many are in it.
    pub fn row(&self, n: usize) -> (usize, usize) {
        let row = n / self.columns;
        (row, self.columns.min(self.count.saturating_sub(row * self.columns)).max(1))
    }

    /// How many columns and rows a card is from the middle. The last row stands in the middle.
    pub fn at(&self, n: usize) -> (f32, f32) {
        let (row, wide) = self.row(n);
        let column = (n % self.columns) as f32;
        (column - (wide - 1) as f32 / 2.0, row as f32 - (self.rows - 1) as f32 / 2.0)
    }
}

/// Cells with six sides, as bees build them. Each row has one more or one less than the one above.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Comb {
    pub count: usize,
    /// In the longest row, and whether that is the first one.
    pub columns: usize,
    pub first: bool,
    pub rows: usize,
    /// Half of a cell.
    pub half: (f32, f32),
    pub scale: f32,
}

impl Comb {
    /// As large as they fit.
    pub fn new(count: usize, (wide, tall): (f32, f32), largest: f32) -> Self {
        let count = count.max(1);
        let made =
            (1..=count).flat_map(|columns| [(columns, true), (columns, false)]).filter_map(|(columns, first)| {
                let mut comb = Self { count, columns, first, rows: 0, half: (0.0, 0.0), scale: 0.0 };
                // A row of none would never end, and one of only one more would be a pile.
                if columns < 2 && count > 1 || !first && count < columns {
                    return None;
                }
                let mut left = count;
                while left > 0 {
                    left = left.saturating_sub(comb.long(comb.rows));
                    comb.rows += 1;
                }
                let high = tall / (1.5 * comb.rows as f32 + 0.5);
                // They may be a little wider than bees like them, as windows are wide.
                let side = (wide / 2.0 / columns as f32).min(high * 1.126);
                let high = high.min(side / 0.866);
                // A card reaches to the upright sides or to the slanted ones.
                let slant = high / (CARD.1 / CARD.0 + 0.5 * high / side);
                let scale = (side.min(slant * 1.02) * 0.90 * 2.0 / CARD.0).min(largest);
                // Few of them need not be larger than their cards.
                let less = (scale / 0.90 * CARD.0 / 2.0 / side.min(slant * 1.02)).min(1.0);
                Some(Self { half: (side * less, high * less), scale, ..comb })
            });
        // Of two that are as good the one whose last row stands in the middle.
        let worth = |comb: &Self| {
            let last = comb.rows - 1;
            let there = count - (0..last).map(|row| comb.long(row)).sum::<usize>();
            comb.scale - if (comb.long(last) - there).is_multiple_of(2) { 0.0 } else { 0.012 }
        };
        let best = made.reduce(|best, next| if worth(&next) > worth(&best) + 0.001 { next } else { best });
        best.unwrap_or(Self { count, columns: 1, first: true, rows: 1, half: (wide / 2.0, tall / 2.0), scale: largest })
    }

    /// How many a row has room for.
    fn long(&self, row: usize) -> usize {
        self.columns - usize::from(row.is_multiple_of(2) != self.first)
    }

    /// Where a cell of this row is, counted from the middle of all. Beyond the ends there are more.
    pub fn cell(&self, row: i32, column: i32) -> (f32, f32) {
        let long = self.long(row.rem_euclid(2) as usize) as f32;
        let x = (column as f32 - (long - 1.0) / 2.0) * 2.0 * self.half.0;
        (x, (row as f32 - (self.rows - 1) as f32 / 2.0) * 1.5 * self.half.1)
    }

    /// The row of a card and where in it. A last row that is not full stands in the middle, as
    /// far as its cells allow.
    pub fn at(&self, n: usize) -> (i32, i32) {
        let (mut row, mut left) = (0, n);
        while left >= self.long(row) && row + 1 < self.rows {
            left -= self.long(row);
            row += 1;
        }
        let there = self.count + left - n;
        let off = if row + 1 == self.rows { self.long(row).saturating_sub(there) / 2 } else { 0 };
        (row as i32, (left + off) as i32)
    }
}

/// All cards at one moment.
#[derive(Clone, Copy, Debug)]
pub struct View {
    pub style: WinTab,
    pub count: usize,
    pub room: Rect,
    /// In seconds, for what never stands still.
    pub time: f32,
    /// Where the pointer is, from -1 to 1 both ways.
    pub pointer: (f32, f32),
    /// What the fisheye looks at.
    pub eye: (f32, f32),
    /// How far the planets have gone round.
    pub spin: f32,
    /// From 0 to 1 while they come, and back while they go.
    pub open: f32,
}

/// What there is to know about one card.
#[derive(Clone, Copy, Debug, Default)]
pub struct Own {
    /// How much it is the chosen one, from 0 to 1.
    pub pick: f32,
    /// How far it swings on its rope.
    pub swing: f32,
}

/// How far below its rope the upper edge of a card is.
const HANGS: f32 = 13.0;
/// The desk is tipped and turned like this, and is so far away.
const DESK: (f32, f32) = (46.0, -24.0);
const FAR: [f32; 3] = [20.0, -42.0, -1130.0];
/// What is between two rows on shelves, how deep a shelf is, and how far the chosen one is lifted.
const BETWEEN: f32 = 78.0;
const DEEP: f32 = 48.0;
const LIFT: f32 = 9.0;
/// The desktop on the desk.
pub const DESKTOP: (f32, f32) = (1600.0, 1000.0);

impl View {
    /// The cards next to each other. Most of the ways begin with that.
    pub fn grid(&self) -> Grid {
        let (gap, room, largest) = match self.style {
            WinTab::Roots => ((40.0, 44.0), (WIDE, BOTTOM - TOP - 40.0), 0.64),
            WinTab::Line => ((34.0, 74.0), (WIDE, BOTTOM - TOP), 0.70),
            WinTab::Silk => ((62.0, 74.0), (WIDE, BOTTOM - TOP), 0.70),
            WinTab::Lamps => ((58.0, 70.0), (WIDE, BOTTOM - TOP), 0.66),
            WinTab::Stars => ((96.0, 92.0), (WIDE, BOTTOM - TOP), 0.60),
            WinTab::Desk => ((46.0, 52.0), (1900.0, 900.0), 0.98),
            WinTab::Shelf => ((44.0, BETWEEN), (WIDE - 40.0, BOTTOM - TOP), 0.70),
            WinTab::Dome => ((40.0, 40.0), (WIDE + 240.0, BOTTOM - TOP + 60.0), 0.80),
            _ => ((38.0, 38.0), (WIDE, BOTTOM - TOP), LARGEST),
        };
        // Many small cards need less between them than a few large ones.
        let less = (12.0 / self.count.max(1) as f32).sqrt().clamp(0.4, 1.0);
        Grid::new(self.count, room, (gap.0 * less, gap.1 * less), largest)
    }

    /// The cells the cards are in.
    pub fn comb(&self) -> Comb {
        Comb::new(self.count, (WIDE, BOTTOM - TOP), 0.66)
    }

    /// Where the cards of this row stand, and how deep their shelf is.
    pub fn shelf(&self, row: usize) -> (f32, f32) {
        let less = (12.0 / self.count.max(1) as f32).sqrt().clamp(0.4, 1.0);
        let grid = self.grid();
        // Where there is only one it may be deeper.
        let deep = DEEP * less * if grid.rows == 1 { 2.0 } else { 1.0 };
        let middle = MIDDLE + (row as f32 - (grid.rows - 1) as f32 / 2.0) * grid.step.1;
        (middle + (CARD.1 * grid.scale - deep) / 2.0, deep)
    }

    /// The angles of the desk.
    fn desk_turns(&self) -> (f32, f32) {
        let (x, y) = self.pointer;
        ((DESK.0 - y * 4.0).to_radians(), (DESK.1 + x * 5.0).to_radians())
    }

    /// Where a point that lies so on the desk, or so high above it, is seen, and how large.
    fn on_desk(&self, [x, y, z]: [f32; 3]) -> (f32, f32, f32) {
        let (tipped, tilted) = self.desk_turns();
        let ((sx, cx), (sz, cz)) = (tipped.sin_cos(), tilted.sin_cos());
        let (x, y) = (x * cz - y * sz, x * sz + y * cz);
        let (y, z) = (y * cx - z * sx, y * sx + z * cx);
        let q = EYE / (EYE - z - FAR[2]);
        ((x + FAR[0]) * q, (y + FAR[1]) * q, q)
    }

    /// The desktop itself, which is `size` large, as a card on the desk or at the end of the
    /// hallway.
    pub fn desk(&self, size: (f32, f32)) -> Option<Pose> {
        let (x, y, q) = match self.style {
            WinTab::Desk => self.on_desk([0.0; 3]),
            _ => return None,
        };
        let (tipped, tilted) = self.desk_turns();
        let fit = (DESKTOP.0 / CARD.0).min(DESKTOP.1 / CARD.1);
        Some(
            Spot { x, y, scale: q * fit, tipped, tilted, shared: 1.0, depth: -1e4, ..Spot::default() }
                .pose(size, self.room),
        )
    }

    /// Where the rope of this row is at `x`.
    pub fn rope(&self, row: usize, x: f32) -> f32 {
        let grid = self.grid();
        let middle = MIDDLE + (row as f32 - (grid.rows - 1) as f32 / 2.0) * grid.step.1;
        middle - CARD.1 * grid.scale / 2.0 - HANGS - 4.0 + 30.0 * (1.0 - (x / 820.0).powi(2))
    }

    /// Where the planets go around, and how far.
    pub fn orbit(&self) -> ((f32, f32), (f32, f32)) {
        ((0.0, MIDDLE), (600.0, 272.0))
    }

    /// The `n`th of the cards. `size`: of the card, see `cards::card`.
    pub fn lay(&self, n: usize, own: Own, size: (f32, f32)) -> Pose {
        let Own { pick: p, swing } = own;
        let (grid, t, i) = (self.grid(), self.time, n as f32);
        let (column, line) = grid.at(n);
        let (x, y) = (column * grid.step.0, MIDDLE + line * grid.step.1);
        let (px, py) = self.pointer;
        // From -1 to 1 from one end to the other.
        let share = |at: f32, count: usize| if count > 1 { at / ((count - 1) as f32 / 2.0) } else { 0.0 };
        let (across, down) = (share(column, grid.columns), share(line, grid.rows));
        let rest = 1.0 - p;
        let degrees = |a: f32| a.to_radians();
        let mut spot = Spot { x, y, scale: grid.scale * (1.0 + 0.045 * p), near: p, depth: p, ..Spot::default() };
        // The whole space turns a little with the pointer.
        let look = |spot: &mut Spot, by: f32| {
            spot.turned += degrees(px * by);
            spot.tipped -= degrees(py * 2.5);
        };
        match self.style {
            WinTab::Desk => {
                let (tipped, tilted) = self.desk_turns();
                let (x, y, q) = self.on_desk([column * grid.step.0, line * grid.step.1, 60.0 + p * 60.0]);
                let less = 1.0 - 0.35 * p;
                spot = Spot { x, y, scale: grid.scale * q * (1.0 + 0.06 * p), ..spot };
                (spot.tipped, spot.tilted, spot.shared) = (tipped * less, tilted * less, 1.0);
                spot.depth = p * 2.0 + y * 0.001;
            }
            WinTab::Theatre => {
                let row = Row::of(n, self.count);
                spot = Spot { x: row.x, y: row.y, scale: row.scale * (1.0 + 0.05 * p), ..spot };
                spot.turned = -degrees(8.0) * row.x / 560.0 * rest;
                spot.depth = p * 0.5 + row.line as f32;
                look(&mut spot, 3.0);
            }
            WinTab::Dome => {
                let most = (grid.columns - 1) as f32 / 2.0;
                let step = degrees(36.0).min(degrees(43.0) / most.max(0.5));
                let a = column * step;
                let z = ((1.0 - a.cos()) * 1300.0 - 520.0 + p * 70.0) * 0.85;
                let q = EYE / (EYE - z);
                let scale = grid.scale.min(930.0 * step * 0.97 / CARD.0);
                spot = Spot { x: a.sin() * 930.0 * q, y: MIDDLE + line * grid.step.1 * q, scale: scale * q, ..spot };
                spot.turned = -a * (1.0 - p * 0.4);
                spot.tipped = degrees(9.0) * down * rest;
                look(&mut spot, 5.0);
            }
            WinTab::Water => {
                let bob = (t * 1.3 + i * 1.7).sin();
                let others = self.count.saturating_sub(1).max(1) as f32;
                if self.count == 1 {
                    spot.scale = LARGEST;
                } else if n == 0 {
                    (spot.x, spot.y, spot.scale) = (0.0, MIDDLE, 0.56 + 0.02 * p);
                } else {
                    // The first one lies in the middle, the others all around it.
                    let a = -PI / 2.0 + ((i - 0.5) / others) * TAU;
                    let (sin, cos) = a.sin_cos();
                    let edge = |by: f32| by.signum() * by.abs().powf(0.62);
                    let small = 0.42 * (7.0 / others).min(1.0);
                    let (wide, tall) = (WIDE / 2.0 - CARD.0 * 0.19, (BOTTOM - TOP) / 2.0 - CARD.1 * small / 2.0 - 14.0);
                    (spot.x, spot.y) = (edge(cos) * wide, MIDDLE + edge(sin) * tall);
                    spot.scale = small * (1.0 + 0.06 * p);
                }
                spot.x += (t * 0.8 + i).cos() * 6.0;
                spot.y += bob * 7.0;
                (spot.tipped, spot.turned) = (degrees(bob * 2.2), degrees((t + i * 2.0).cos() * 2.6));
                look(&mut spot, 2.0);
            }
            WinTab::Tiles => {
                // One after the other turns all the way around as they come.
                let (row, _) = grid.row(n);
                let late = ((n % grid.columns) + row) as f32 / (grid.columns + grid.rows) as f32;
                let turned = soft(clear(self.open * 1.7 - late * 0.7));
                spot.turned = TAU * (turned - 1.0) + degrees(px * 16.0);
                spot.tipped = -degrees(py * 13.0);
            }
            WinTab::Hall => {
                spot = hall(n, self.count);
                (spot.near, spot.scale) = (p, spot.scale * (1.0 + 0.05 * p));
                (spot.depth, spot.turned) = (p + spot.depth, spot.turned * (1.0 - 0.25 * p));
                spot.x *= 1.0 - 0.05 * p;
                look(&mut spot, 4.0);
            }
            WinTab::Silk => {
                let a = t * 1.1 + across * 1.15 + line * 1.6;
                let z = (a.cos() * 90.0 * rest - 60.0 + p * 50.0) * 0.85;
                spot.scale *= EYE / (EYE - z);
                spot.y += a.sin() * 24.0 * rest;
                (spot.turned, spot.tilted) = (degrees(a.cos() * 15.0 * rest), degrees(a.cos() * 3.0 * rest));
                look(&mut spot, 2.0);
            }
            WinTab::Line => {
                let (row, _) = grid.row(n);
                let a = swing + (t * 1.1 + i).sin() * 0.012;
                let long = CARD.1 * grid.scale / 2.0 + HANGS;
                spot = Spot { x: x - a.sin() * long, y: self.rope(row, x) + a.cos() * long, tilted: a, ..spot };
                spot.scale = grid.scale * (1.0 + 0.03 * p);
            }
            WinTab::Lamps => {
                // No two hang alike, and they rise from below.
                let free = (grid.step.0 - CARD.0 * grid.scale, grid.step.1 - CARD.1 * grid.scale);
                let off = |of: usize, free: f32| (chance(n, of) - 0.5) * free.min(80.0) * 0.6;
                spot.x += off(1, free.0) + (t * 0.6 + i * 2.0).sin() * 9.0;
                spot.y += off(2, free.1) + (t * 0.9 + i * 1.3).sin() * 9.0 + (1.0 - clear(self.open)) * 300.0;
                spot.scale *= 0.90 + 0.10 * chance(n, 3);
                spot.turned = degrees((t * 0.7 + i).sin() * 8.0 * rest);
                spot.tilted = degrees((t * 0.8 + i * 1.7).sin() * 2.0 * rest);
            }
            WinTab::Planets => {
                let ((mx, my), (wide, tall)) = self.orbit();
                let a = self.spin + i / self.count.max(1) as f32 * TAU;
                let q = soft(p);
                let small = (0.29 + 0.03 * a.sin()) * (8.0 / self.count.max(1) as f32).min(1.0);
                spot.x = mix(mx + a.cos() * wide, mx, q);
                spot.y = mix(my + a.sin() * tall, my, q);
                spot.scale = mix(small, 0.58, q);
                spot.depth = q * 10.0 + a.sin();
            }
            WinTab::Stars => {
                let free = (grid.step.0 - CARD.0 * grid.scale, grid.step.1 - CARD.1 * grid.scale);
                let off = |of: usize, free: f32| (chance(n, of) - 0.5) * free.min(130.0) * 0.8;
                spot.x += off(4, free.0) + (t * 0.5 + i).sin() * 4.0;
                spot.y += off(5, free.1) + (t * 0.6 + i).cos() * 4.0;
            }
            WinTab::Lens => {
                let (row, wide) = grid.row(n);
                let (x, w) = cut(self.eye.0, n % grid.columns, wide, (-WIDE / 2.0, WIDE));
                let (y, h) = cut(self.eye.1, row, grid.rows, (TOP, BOTTOM - TOP));
                spot = Spot { x, y, scale: (w / CARD.0).min(h / CARD.1).min(LARGEST / 0.94) * 0.94, ..spot };
            }
            WinTab::Shelf => {
                // Whatever its height, it stands on the shelf.
                let (floor, _) = self.shelf(grid.row(n).0);
                spot.y = floor - size.1 / unit(self.room) * spot.scale / 2.0 - LIFT * p;
                spot.turned = degrees(px * 4.0);
            }
            WinTab::Comb => {
                let comb = self.comb();
                let (row, column) = comb.at(n);
                let (x, y) = comb.cell(row, column);
                (spot.x, spot.y) = (x, y + MIDDLE);
                // All of it breathes, as a wave that goes over it.
                let breath = 1.0 + 0.014 * (t * 1.5 + x * 0.004 + y * 0.006).sin();
                spot.scale = comb.scale * breath * (1.0 + 0.045 * p);
                look(&mut spot, 2.0);
            }
            WinTab::Roots | WinTab::Windows => {}
        }
        spot.pose(size, self.room)
    }
}

/// The part `n` of so many of a length, where the parts near the eye are longer: its middle and
/// how long it is.
fn cut(eye: f32, n: usize, count: usize, (from, long): (f32, f32)) -> (f32, f32) {
    let each = long / count.max(1) as f32;
    let weight = |n: usize| {
        let off = (from + each * (n as f32 + 0.5) - eye) / (each * 0.75);
        1.0 + 1.7 * (-off * off).exp()
    };
    let all: f32 = (0..count.max(1)).map(weight).sum();
    let before: f32 = (0..n).map(weight).sum();
    (from + (before + weight(n) / 2.0) / all * long, weight(n) / all * long)
}

/// A place in the theatre. The rows further back are higher and smaller.
#[derive(Clone, Copy, Debug)]
struct Row {
    line: usize,
    x: f32,
    y: f32,
    scale: f32,
}

impl Row {
    fn of(n: usize, count: usize) -> Self {
        // Where each row is, and how large its cards are at most.
        let rows: &[(f32, f32)] = match count {
            0..=3 => &[(-30.0, 0.74)],
            4..=10 => &[(-226.0, 0.50), (118.0, 0.57)],
            _ => &[(-292.0, 0.36), (-88.0, 0.385), (142.0, 0.44)],
        };
        let (each, more) = (count / rows.len(), count % rows.len());
        // The rows in front hold one more.
        let long = |line: usize| each + usize::from(line + more >= rows.len());
        let (mut line, mut at) = (0, n);
        while line + 1 < rows.len() && at >= long(line) {
            at -= long(line);
            line += 1;
        }
        let (y, largest) = rows[line];
        let wide = WIDE - 130.0 * (rows.len() - 1 - line) as f32;
        let count = long(line).max(1) as f32;
        let scale = ((wide / count - 34.0) / CARD.0).clamp(0.02, largest);
        let step = (wide / count).min(CARD.0 * scale + 70.0);
        Self { line, x: (at as f32 - (count - 1.0) / 2.0) * step, y, scale }
    }
}

/// How many cards hang along a wall of the hallway, above each other there, and at its end.
fn walls(count: usize) -> (usize, usize, usize) {
    let (long, rows) = match count {
        0..=1 => (0, 0),
        2..=4 => (1, 1),
        5..=8 => (2, 1),
        9..=12 => (2, 2),
        _ => (3, 2),
    };
    (long, rows, count.saturating_sub(2 * long * rows))
}

/// How far to the side a wall is at this depth, and how it is turned.
pub(crate) fn wall(z: f32) -> f32 {
    700.0 + (z + 382.0) * 0.573
}

/// A place in the hallway, the first ones nearest to the eye.
fn hall(n: usize, count: usize) -> Spot {
    let (long, rows, end) = walls(count);
    let sides = 2 * long * rows;
    let seen = |x: f32, y: f32, z: f32| {
        let q = EYE / (EYE - z);
        (x * q, MIDDLE * 0.6 + y * q, q)
    };
    if n >= sides {
        let grid = Grid::new(end, (if sides == 0 { WIDE } else { 372.0 }, 520.0), (14.0, 14.0), LARGEST);
        let (column, line) = grid.at(n - sides);
        let (x, y) = (column * grid.step.0, MIDDLE * 0.6 + line * grid.step.1);
        return Spot { x, y, scale: grid.scale, depth: -10.0, ..Spot::default() };
    }
    let (side, pair) = (if n.is_multiple_of(2) { -1.0 } else { 1.0 }, n / 2);
    let (column, row) = (pair / rows, pair % rows);
    // Where along the wall, and how large.
    let (z, scale): (f32, f32) = match long {
        1 => (-520.0, 0.86),
        2 => (-430.0 - column as f32 * 540.0, 0.74),
        _ => (-350.0 - column as f32 * 380.0, 0.54),
    };
    let scale = if rows > 1 { scale.min(0.64) } else { scale };
    let y = (row as f32 - (rows - 1) as f32 / 2.0) * (CARD.1 * scale + 40.0);
    let (x, y, q) = seen(side * wall(z), y, z);
    let turned = -side * 64f32.to_radians();
    Spot { x, y, scale: scale * q, turned, shared: 1.0, depth: -(column as f32), ..Spot::default() }
}

/// The card one gets to from the one `at`, going this way over the screen.
pub fn beside(cards: &[Pose], at: usize, way: Way) -> Option<usize> {
    let from = cards.get(at)?;
    let far = |to: &Pose| {
        let (x, y) = (to.x - from.x, to.y - from.y);
        let (on, off) = match way {
            Way::Left => (-x, y),
            Way::Right => (x, y),
            Way::Up => (-y, x),
            Way::Down => (y, x),
        };
        // Rather straight on than near.
        (on > 1.0 && on > off.abs() * 0.35).then_some(on + off.abs() * 1.3)
    };
    let all = cards.iter().enumerate().filter(|(n, _)| *n != at).filter_map(|(n, to)| Some((n, far(to)?)));
    all.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(n, _)| n)
}

/// So many windows are shown at once: with more of them nobody could tell one from another.
pub fn most(style: WinTab) -> usize {
    match style {
        WinTab::Water | WinTab::Planets => 16,
        WinTab::Theatre | WinTab::Hall => 24,
        WinTab::Stars => 20,
        WinTab::Desk => 30,
        WinTab::Silk | WinTab::Lamps => 45,
        _ => 60,
    }
}

/// How round the corners of the cards are.
pub fn corner(style: WinTab) -> f32 {
    match style {
        WinTab::Water => 44.0,
        WinTab::Lamps => 34.0,
        _ => 12.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cards::{
        card,
        tests::{ROOM, shares},
    };

    fn styles() -> impl Iterator<Item = WinTab> {
        WinTab::ALL.iter().copied().filter(|style| *style != WinTab::Windows)
    }

    fn view(style: WinTab, count: usize) -> View {
        View { style, count, room: ROOM, time: 0.0, pointer: (0.0, 0.0), eye: (0.0, MIDDLE), spin: 0.0, open: 1.0 }
    }

    fn laid(view: &View, at: usize) -> Vec<Pose> {
        let size = card((3200.0, 2000.0), ROOM);
        (0..view.count).map(|n| view.lay(n, Own { pick: if n == at { 1.0 } else { 0.0 }, swing: 0.0 }, size)).collect()
    }

    #[test]
    fn every_window_can_be_seen_and_is_on_the_screen() {
        for style in styles() {
            for count in [1, 2, 3, 5, 6, 8, 9, 12, 16, 24, 30, 45, 60].into_iter().filter(|count| *count <= most(style))
            {
                for (at, time) in [(0, 0.0), (count - 1, 3.7), (count / 2, 11.0)] {
                    let mut view = View { time, ..view(style, count) };
                    let place = laid(&view, at)[at];
                    view.eye = ((place.x / 2.0) - 800.0, (place.y / 2.0) - 413.0);
                    let all = laid(&view, at);
                    let least = shares(&all).into_iter().fold(1.0, f32::min);
                    assert!(least > 0.6, "{style:?} {count} {at} {time}: {least}");
                    let small = all.iter().map(|pose| pose.w / 2.0).fold(9999.0, f32::min);
                    assert!(small > 90.0, "{style:?} {count} {at} {time}: {small} wide");
                    for [x, y] in all.iter().flat_map(|pose| pose.corners(2.0, 0.0)) {
                        let (x, y) = (x / 2.0, y / 2.0);
                        assert!(
                            (-2.0..1602.0).contains(&x) && (-2.0..760.0).contains(&y),
                            "{style:?} {count} {at} {time}: {x} {y}"
                        );
                    }
                }
            }
        }
    }

    /// What is seen now lies next to what is seen a moment later, whatever moves.
    #[test]
    fn nothing_jumps() {
        for style in styles() {
            for count in [1, 4, 7, 13] {
                let end = view(style, count);
                let moves: [&dyn Fn(f32) -> View; 4] = [
                    &|k| View { time: k * 6.0, ..end },
                    &|k| View { pointer: (k * 2.0 - 1.0, 1.0 - k * 2.0), ..end },
                    &|k| View { eye: (k * 1400.0 - 700.0, k * 600.0 - 300.0), ..end },
                    &|k| View { spin: k * 7.0, ..end },
                ];
                for (n, seen) in moves.iter().enumerate() {
                    let mut last = laid(&seen(0.0), 0);
                    for k in 1..=300 {
                        let now = laid(&seen(k as f32 / 300.0), 0);
                        for (a, b) in last.iter().zip(&now) {
                            let far = (a.x - b.x).abs() + (a.y - b.y).abs() + (a.w - b.w).abs();
                            let turned = (a.turned - b.turned).abs() + (a.tilted - b.tilted).abs();
                            assert!(far < 60.0 && turned < 0.15, "{style:?} {count} {n} {k}: {a:?} {b:?}");
                        }
                        last = now;
                    }
                }
            }
        }
    }

    #[test]
    fn a_grid_is_full_and_its_last_row_stands_in_the_middle() {
        for count in 1..=40 {
            let grid = Grid::new(count, (1500.0, 700.0), (30.0, 30.0), 0.78);
            assert!(grid.columns * grid.rows >= count && grid.columns * (grid.rows - 1) < count, "{grid:?}");
            let last: f32 = (0..count).filter(|n| grid.row(*n).0 + 1 == grid.rows).map(|n| grid.at(n).0).sum();
            assert!(last.abs() < 0.001, "{grid:?}");
        }
        assert_eq!(Grid::new(0, (1500.0, 700.0), (30.0, 30.0), 0.78).columns, 1);
    }

    #[test]
    fn a_comb_has_a_cell_of_its_own_for_every_window() {
        for count in 1..=60 {
            let comb = Comb::new(count, (WIDE, BOTTOM - TOP), 0.66);
            let cells: Vec<_> = (0..count).map(|n| comb.at(n)).collect();
            for (n, (row, column)) in cells.iter().enumerate() {
                assert!(
                    *row < comb.rows as i32 && (0..comb.long(*row as usize) as i32).contains(column),
                    "{comb:?} {n}"
                );
                assert!(!cells[..n].contains(&(*row, *column)), "{comb:?} {n}");
                // The rows lie in the gaps of each other, and all is on the screen.
                let (x, y) = comb.cell(*row, *column);
                assert!(x.abs() + comb.half.0 < WIDE / 2.0 + 1.0, "{comb:?} {n}: {x}");
                assert!(y.abs() + comb.half.1 < (BOTTOM - TOP) / 2.0 + 1.0, "{comb:?} {n}: {y}");
                let off = (x - comb.cell(row + 1, *column).0).abs() / comb.half.0;
                assert!((off - 1.0).abs() < 1e-3, "{comb:?} {n}: {off}");
            }
            // The card lies within its cell, corners and all.
            let (w, h) = (CARD.0 * comb.scale / 2.0, CARD.1 * comb.scale / 2.0);
            assert!(w < comb.half.0 && h < comb.half.1 * (1.0 - w / comb.half.0 / 2.0), "{comb:?}");
        }
        // Four, five and four rather than a last row that stands to one side.
        assert!(!Comb::new(13, (WIDE, BOTTOM - TOP), 0.66).first);
    }

    #[test]
    fn whatever_its_height_a_window_stands_on_its_shelf() {
        for count in [1, 7, 30] {
            let view = view(WinTab::Shelf, count);
            for size in [(1600.0, 900.0), (900.0, 1900.0), (300.0, 200.0)] {
                for n in 0..count {
                    let pose = view.lay(n, Own::default(), card(size, ROOM));
                    let floor = view.shelf(view.grid().row(n).0).0;
                    assert!(((pose.y + pose.h / 2.0) / 2.0 - 413.0 - floor).abs() < 0.1, "{count} {n} {pose:?}");
                }
            }
        }
    }

    /// With the four arrows one gets to every window.
    #[test]
    fn the_arrows_reach_every_window() {
        for style in styles() {
            for count in (1..=16).chain([most(style)]) {
                let cards = laid(&view(style, count), count);
                let mut seen = vec![false; count];
                let mut next = vec![0];
                while let Some(at) = next.pop() {
                    if !std::mem::replace(&mut seen[at], true) {
                        next.extend(
                            [Way::Left, Way::Right, Way::Up, Way::Down]
                                .into_iter()
                                .filter_map(|way| beside(&cards, at, way)),
                        );
                    }
                }
                assert!(seen.iter().all(|seen| *seen), "{style:?} {count}: {seen:?}");
            }
        }
        assert_eq!(beside(&[], 0, Way::Left), None);
    }

    #[test]
    #[ignore = "prints how everything lies"]
    fn table() {
        for style in styles() {
            for count in [9, 16, 24, 30, 45, 60, 100] {
                let all = laid(&view(style, count), 0);
                let e = all
                    .iter()
                    .flat_map(|p| p.corners(2.0, 0.0))
                    .fold([9999f32, 9999.0, -9999.0, -9999.0], |e, [x, y]| {
                        [e[0].min(x), e[1].min(y), e[2].max(x), e[3].max(y)]
                    });
                let share = shares(&all);
                println!(
                    "{style:?} {count}: free {:.2} mean {:.2} small {:.0} edges {:?}",
                    share.iter().copied().fold(1.0, f32::min),
                    share.iter().sum::<f32>() / count as f32,
                    all.iter().map(|p| p.w / 2.0).fold(9999.0, f32::min),
                    e.map(|e| (e / 2.0) as i32)
                );
            }
        }
    }
}
