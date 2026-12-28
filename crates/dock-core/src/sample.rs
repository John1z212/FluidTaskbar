//! The small screens in the settings that show what each way of Alt+Tab and Win+Tab looks like.
//! They use what the real ones use, with a few made-up windows.

use crate::{
    cards::{CARD, LANDS, OPENS, PICKS, Pose, Round, SPACE, SPREADS, Spot, TURNS, clear, mix, unit},
    config::{AltTab, WinTab},
    geometry::Rect,
    scenery::{Corner, Dyes, Painter, Show, rgb},
    spring::Spring,
    views::{Own, View, chance},
};

/// Springs here are made for lengths, so what goes from 0 to 1 goes to this instead.
const ALL: f32 = 100.0;
/// How large the windows are, as cards in the space of the cards, and their colours.
const WINDOWS: [((f32, f32), u32); 7] = [
    ((760.0, 475.0), 0x5B9FEA),
    ((760.0, 475.0), 0xF29E5C),
    ((620.0, 475.0), 0x6BC28F),
    ((760.0, 440.0), 0xE9C65F),
    ((560.0, 475.0), 0xB394E0),
    ((760.0, 475.0), 0xE8798F),
    ((700.0, 475.0), 0x58C2C9),
];
pub const COUNT: usize = WINDOWS.len();
/// So many are in the tray of the dock, and this large.
const TRAY: usize = 5;
const TILE: f32 = 0.36;
/// The part of the small screen the dock takes up.
const DOCK: f32 = 0.17;
/// From one window to the next, in seconds, and how often at most before it comes to rest.
const EVERY: f32 = 0.85;
pub const STEPS: usize = 2 * COUNT;
const FALLS_ASLEEP: f32 = 0.8;
/// The moment what lives by itself stands still at.
const STILL: f32 = 1.3;

/// A made-up window: how large its picture is, and the picture, row by row.
pub fn window(n: usize) -> ((u32, u32), Vec<u8>) {
    let ((wide, tall), tint) = WINDOWS[n % COUNT];
    let (w, h) = ((wide * 0.4) as u32, (tall * 0.4) as u32);
    let part = |colour: u32, by: u32| ((colour >> by) & 255) as f32;
    let between = |a: u32, b: u32, t: f32| [0, 8, 16].map(|by| mix(part(a, by), part(b, by), t) as u8);
    let pixel = |x: u32, y: u32| {
        let (fx, fy) = (x as f32 / w as f32, y as f32 / h as f32);
        let line = |from: f32, until: f32| (fx > from && fx < until) && (y / 9) % 2 == 1;
        if y < 18 {
            // The title, with the buttons at its end.
            let button = (6..12).contains(&y) && x + 44 > w && (w - x) % 14 > 7;
            return between(tint, 0xFFFFFF, if button { 0.95 } else { 0.18 });
        }
        let sheet = between(tint, 0xFFFFFF, 0.90);
        let ink = |there: f32| between(tint, 0xFFFFFF, 1.0 - there);
        match n % 3 {
            // A list on the left, and text.
            0 if fx < 0.26 => ink(if line(0.04, 0.20) { 0.75 } else { 0.32 }),
            0 if line(0.33, 0.62 + 0.3 * chance((y / 18) as usize, n)) && fy > 0.2 => ink(0.55),
            // Pictures next to each other.
            1 if fx % 0.32 > 0.05 && (fy - 0.12) % 0.44 > 0.08 && fx < 0.96 && fy < 0.96 => {
                ink(0.35 + 0.5 * chance((fx / 0.32) as usize + 3 * ((fy - 0.12) / 0.44) as usize, n))
            }
            // Something large, with a few words below it.
            2 if (0.08..0.92).contains(&fx) && (0.2..0.66).contains(&fy) => ink(0.45 + 0.4 * (fx - fy).abs()),
            2 if fy > 0.72 && fy < 0.92 && line(0.08, 0.7) => ink(0.55),
            _ => sheet,
        }
    };
    let rows = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
    let bgra = rows.flat_map(|(x, y)| {
        let [b, g, r] = pixel(x, y);
        [b, g, r, 255]
    });
    ((w, h), bgra.collect())
}

/// What is drawn of a small screen at one moment, from the back to the front.
#[derive(Default)]
pub struct Scene {
    pub below: Vec<Corner>,
    /// The number of a window, or a pane of glass.
    pub cards: Vec<(Option<usize>, Pose)>,
    pub above: Vec<Corner>,
}

/// One of the small screens. It stands still unless it is played.
#[derive(Clone, Debug)]
pub struct Sample {
    show: Show,
    open: Spring,
    turn: Spring,
    at: usize,
    picks: [Spring; COUNT],
    eye: [Spring; 2],
    time: f32,
    awake: f32,
    spin: f32,
    /// Since the last step, and how many are still to come.
    since: f32,
    left: usize,
    moves: bool,
}

impl Sample {
    pub fn new(show: Show) -> Self {
        let (k, c) = if matches!(show, Show::All(_)) { SPREADS } else { OPENS };
        let (pick_k, pick_c) = if show == Show::All(WinTab::Planets) { LANDS } else { PICKS };
        let mut sample = Self {
            show,
            open: Spring::new(ALL, k, c),
            turn: Spring::new(0.0, TURNS.0, TURNS.1),
            at: 0,
            picks: [Spring::new(0.0, pick_k, pick_c); COUNT],
            eye: [Spring::new(0.0, SPREADS.0, SPREADS.1); 2],
            time: STILL,
            awake: 0.0,
            spin: 0.4,
            since: 0.0,
            left: 0,
            moves: false,
        };
        sample.picks[0].snap(ALL);
        sample.look();
        for eye in &mut sample.eye {
            eye.snap(eye.target);
        }
        sample
    }

    /// The windows fly out of their places, and one after the other is chosen, so often.
    pub fn play(&mut self, steps: usize) {
        self.open.snap(0.0);
        self.open.target = ALL;
        (self.since, self.left, self.moves) = (0.0, steps, true);
    }

    /// It ends what it is about, and stands still.
    pub fn rest(&mut self) {
        self.left = 0;
    }

    pub fn moves(&self) -> bool {
        self.moves
    }

    /// Moves on by `dt` seconds, the windows `fast` times as fast as that.
    pub fn step(&mut self, dt: f32, fast: f32) {
        if !self.moves {
            return;
        }
        self.since += dt;
        if self.left > 0 && self.since > EVERY {
            (self.since, self.left) = (0.0, self.left - 1);
            self.at = (self.at + 1) % self.count();
            self.turn.target += ALL;
        }
        let to = if self.left > 0 { 1.0 } else { 0.0 };
        let step = dt / FALLS_ASLEEP;
        self.awake += (to - self.awake).clamp(-step, step);
        self.time += dt * self.awake;
        self.spin += dt * 0.13 * self.awake;
        for (n, pick) in self.picks.iter_mut().enumerate() {
            pick.target = if n == self.at { ALL } else { 0.0 };
        }
        self.look();
        let springs = [&mut self.open, &mut self.turn].into_iter().chain(&mut self.picks).chain(&mut self.eye);
        // All of them, whatever the first one says.
        let moving = springs.fold(false, |any, spring| spring.step_fast(dt, fast) | any);
        self.moves = moving || self.left > 0 || self.awake > 0.0;
    }

    /// The fisheye looks at the chosen window.
    fn look(&mut self) {
        if self.show != Show::All(WinTab::Lens) {
            return;
        }
        // One pixel is one point there.
        let room = Rect { l: 0, t: 0, r: SPACE.0 as i32, b: SPACE.1 as i32 };
        let pose = self.view(room).lay(self.at, Own::default(), WINDOWS[self.at].0);
        self.eye[0].target = pose.x - SPACE.0 / 2.0;
        self.eye[1].target = pose.y - SPACE.1 / 2.0;
    }

    fn count(&self) -> usize {
        if self.is_row().is_some() { TRAY } else { COUNT }
    }

    /// How high the row of windows is, for the ways that are one.
    fn is_row(&self) -> Option<f32> {
        match self.show {
            Show::Turns(AltTab::Tray) => Some(270.0),
            Show::Turns(AltTab::Windows) => Some(20.0),
            _ => None,
        }
    }

    fn round(&self, style: AltTab, room: Rect) -> Round {
        Round { style, count: COUNT, turn: self.turn.x / ALL, time: self.time, room }
    }

    fn view(&self, room: Rect) -> View {
        View {
            style: if let Show::All(style) = self.show { style } else { WinTab::Windows },
            count: COUNT,
            room,
            time: self.time,
            pointer: (0.0, 0.0),
            eye: (self.eye[0].x, self.eye[1].x),
            spin: self.spin,
            open: self.open.x / ALL,
        }
    }

    fn own(&self, n: usize) -> Own {
        Own { pick: self.picks[n].x / ALL, swing: 0.0 }
    }

    /// Where the windows are laid out on a screen as small as `tile`.
    pub fn room(tile: Rect) -> Rect {
        Rect { b: tile.b - (tile.height() as f32 * DOCK).round() as i32, ..tile }
    }

    /// `alpha`: how much of everything is there.
    pub fn scene(&self, tile: Rect, alpha: f32, dyes: Dyes) -> Scene {
        let room = Self::room(tile);
        let (u, open) = (unit(room), self.open.x / ALL);
        let size = |n: usize| (WINDOWS[n].0.0 * u, WINDOWS[n].0.1 * u);
        // On the screen they lie over each other, the first one on top.
        let home = |n: usize| {
            let (x, y) = ((chance(n, 21) - 0.5) * 760.0, (chance(n, 22) - 0.5) * 230.0);
            Spot { x, y, scale: 0.92, depth: -(n as f32), ..Spot::default() }.pose(size(n), room)
        };
        let there = clear(open * 1.3 - 0.3) * alpha;
        let painter = || Painter::new(room, tile, there).dyed(dyes);
        let (mut below, mut above) = (painter(), painter());
        let mut cards: Vec<(Option<usize>, Pose)> = match (self.show, self.is_row()) {
            (_, Some(y)) => {
                let grows = clear(open);
                let row = |x: f32, scale: f32, near: f32, depth: f32| {
                    let y = y + (1.0 - open) * 190.0;
                    Spot { x, y, scale, near, depth, alpha: grows, ..Spot::default() }
                };
                let step = CARD.0 * TILE + 24.0;
                let glass = (step * TRAY as f32 + 24.0, CARD.1 * TILE + 60.0);
                let tray = row(0.0, 1.0, 0.0, 10.0).pose((glass.0 * u, glass.1 * u), room);
                let tiles = (0..TRAY).map(|n| {
                    let x = (n as f32 - (TRAY - 1) as f32 / 2.0) * step;
                    (Some(n), row(x, TILE, self.own(n).pick.clamp(0.0, 1.0), 11.0).pose(size(n), room))
                });
                (0..COUNT).map(|n| (Some(n), home(n))).chain([(None, tray)]).chain(tiles).collect()
            }
            (Show::Turns(style), _) => {
                let round = self.round(style, room);
                round.scenery(self.turn.v / ALL, &mut below);
                (0..COUNT).map(|n| (Some(n), home(n).mix(round.lay(round.steps(n), size(n)), open))).collect()
            }
            (Show::All(_), _) => {
                let view = self.view(room);
                let laid = |n: usize| home(n).mix(view.lay(n, self.own(n), size(n)), open);
                let poses: Vec<_> = (0..COUNT).map(|n| (laid(n), self.own(n))).collect();
                let root = |n: usize| Some((icon(tile, n), (room.b + tile.b) as f32 / 2.0));
                let roots: Vec<_> = (0..COUNT).map(root).collect();
                view.scenery(&poses, &roots, &mut below, &mut above);
                poses.into_iter().enumerate().map(|(n, (pose, _))| (Some(n), pose)).collect()
            }
        };
        for (_, pose) in &mut cards {
            pose.alpha *= alpha;
        }
        cards.retain(|(_, pose)| pose.alpha > 0.0);
        cards.sort_by(|(_, a), (_, b)| a.depth.total_cmp(&b.depth));
        let (y, side) = ((room.b + tile.b) as f32 / 2.0, (tile.b - room.b) as f32);
        // The dock lies above them, with an icon for each window.
        let dock = Pose {
            w: icon(tile, COUNT) - icon(tile, 0),
            h: side * 0.62,
            x: (tile.l + tile.r) as f32 / 2.0,
            y,
            alpha,
            ..Pose::default()
        };
        cards.push((None, dock));
        let mut icons = Painter::new(room, tile, alpha);
        for (n, (_, tint)) in WINDOWS.iter().enumerate() {
            let half = side * 0.17 / u;
            let at = icons.point_at(icon(tile, n), y);
            icons.disc(at, (half, half), rgb(*tint, 1.0));
        }
        above.corners.extend(icons.corners);
        Scene { below: below.corners, cards, above: above.corners }
    }
}

/// Where the icon of a window is on the small dock.
fn icon(tile: Rect, n: usize) -> f32 {
    let step = (tile.b - Sample::room(tile).b) as f32 * 0.56;
    (tile.l + tile.r) as f32 / 2.0 + (n as f32 - (COUNT - 1) as f32 / 2.0) * step
}

#[cfg(test)]
mod tests {
    use super::*;

    const DYES: Dyes = Dyes { glass: [0.1, 0.4, 0.4], accent: [1.0, 0.5, 0.7] };
    const TILE: Rect = Rect { l: 100, t: 50, r: 368, b: 232 };

    fn every() -> impl Iterator<Item = Show> {
        let turns = AltTab::ALL.iter().map(|style| Show::Turns(*style));
        turns.chain(WinTab::ALL.iter().map(|style| Show::All(*style)))
    }

    fn is_sound(show: Show, scene: &Scene) {
        let all = scene.below.iter().chain(&scene.above).flat_map(|corner| corner.at.into_iter().chain(corner.colour));
        assert!(all.into_iter().all(f32::is_finite), "{show:?}");
        let sound = |pose: &Pose| [pose.x, pose.y, pose.w, pose.h, pose.alpha].iter().all(|v| v.is_finite());
        assert!(scene.cards.iter().all(|(_, pose)| sound(pose)), "{show:?}");
    }

    #[test]
    fn each_way_shows_its_windows_on_the_small_screen() {
        for show in every() {
            let scene = Sample::new(show).scene(TILE, 1.0, DYES);
            is_sound(show, &scene);
            let on = |pose: &Pose| TILE.l as f32 <= pose.x && pose.x <= TILE.r as f32 && TILE.t as f32 <= pose.y;
            let seen = scene.cards.iter().filter(|(n, pose)| n.is_some() && pose.alpha > 0.5 && on(pose)).count();
            assert!(seen >= 5, "{show:?} {seen}");
        }
    }

    #[test]
    fn it_plays_for_a_while_and_then_costs_nothing() {
        for show in every() {
            let mut sample = Sample::new(show);
            assert!(!sample.moves(), "{show:?}");
            sample.play(STEPS);
            let mut seconds = 0.0;
            while sample.moves() {
                sample.step(1.0 / 60.0, 1.0);
                is_sound(show, &sample.scene(TILE, 1.0, DYES));
                seconds += 1.0 / 60.0;
                assert!(seconds < 20.0, "{show:?} never rests");
            }
            assert!(seconds > 5.0, "{show:?} {seconds}");
            // Whoever goes away does not wait for the end of it.
            sample.play(STEPS);
            sample.step(0.02, 1.0);
            sample.rest();
            let rests = (0..180).any(|_| {
                sample.step(1.0 / 60.0, 1.0);
                !sample.moves()
            });
            assert!(rests, "{show:?}");
        }
    }

    #[test]
    fn a_window_has_a_picture_of_its_own() {
        let all: Vec<_> = (0..COUNT).map(window).collect();
        for (n, ((w, h), bgra)) in all.iter().enumerate() {
            assert_eq!(bgra.len(), (w * h * 4) as usize);
            assert!(all[..n].iter().all(|(_, other)| other != bgra));
        }
    }
}
