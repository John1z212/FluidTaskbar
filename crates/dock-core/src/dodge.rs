//! When the dock makes room for a window that lies over its place, and when it comes back.

use std::time::{Duration, Instant};

use crate::{WindowId, geometry::Rect};

/// So long the pointer is away from the dock before it leaves again.
const LEFT: Duration = Duration::from_millis(300);
/// So long the pointer rests at the edge before the dock comes over an app that fills the
/// screen: it gets there by accident in games and films.
const PATIENCE: Duration = Duration::from_millis(220);

/// Where the pointer is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pointer {
    /// At the lower edge of the screen.
    Edge,
    /// On the dock, or where it would be.
    Dock,
    /// Also while it is hidden: then the user types.
    Elsewhere,
}

/// Whether one of the windows lies over the dock at `bar`, or between it and the edge.
pub fn covers(windows: &[Rect], bar: Rect, screen: Rect) -> bool {
    windows.iter().any(|window| window.intersects(Rect { b: screen.b, ..bar }))
}

pub fn pointer((x, y): (i32, i32), bar: Rect, screen: Rect) -> Pointer {
    let inside = |r: Rect| (r.l..r.r).contains(&x) && (r.t..r.b).contains(&y);
    if inside(Rect { t: screen.b - 2, ..screen }) {
        Pointer::Edge
    } else if inside(Rect { b: screen.b, ..bar.grown(bar.height() / 4) }) {
        Pointer::Dock
    } else {
        Pointer::Elsewhere
    }
}

#[derive(Debug, Default)]
pub struct Dodge {
    covered: bool,
    /// The pointer asked for it.
    called: bool,
    /// Since when the pointer speaks against what is now.
    since: Option<Instant>,
    /// Until then it stays, wherever the pointer is.
    stays: Option<Instant>,
}

impl Dodge {
    pub fn cover(&mut self, covered: bool) {
        if covered != self.covered {
            *self = Self { covered, ..Self::default() };
        }
    }

    /// To be told again and again while it is covered. `at` is `None` while a button is
    /// held: that says nothing. `full` is whether an app fills the screen.
    pub fn look(&mut self, at: Option<Pointer>, full: bool, now: Instant) {
        if self.stays.is_some_and(|until| now < until) {
            return;
        }
        self.stays = None;
        let (against, wait) = match self.called {
            true => (Pointer::Elsewhere, LEFT),
            false => (Pointer::Edge, if full { PATIENCE } else { Duration::ZERO }),
        };
        self.since = (at == Some(against)).then(|| self.since.unwrap_or(now));
        if self.since.is_some_and(|since| now.duration_since(since) >= wait) {
            (self.called, self.since) = (!self.called, None);
        }
    }

    /// Comes out for so long: something calls the user.
    pub fn show_for(&mut self, time: Duration, now: Instant) {
        if self.covered {
            (self.called, self.since, self.stays) = (true, None, Some(now + time));
        }
    }

    pub fn is_covered(&self) -> bool {
        self.covered
    }

    pub fn is_away(&self) -> bool {
        self.covered && !self.called
    }
}

/// Whether the app in use has the whole screen to itself.
#[derive(Debug, Default)]
pub struct FullScreen {
    /// Windows said of these that they fill the screen.
    told: Vec<WindowId>,
    /// This one was seen to do so when it came to the front, as games do from the start.
    seen: Option<WindowId>,
}

impl FullScreen {
    pub fn told(&mut self, window: WindowId, fills: bool) {
        self.told.retain(|id| *id != window);
        if fills {
            self.told.push(window);
        } else {
            self.seen.take_if(|id| *id == window);
        }
    }

    /// Another window is in use. `fills` is whether it covers the screen now.
    pub fn front(&mut self, window: WindowId, fills: bool) {
        self.seen = fills.then_some(window);
    }

    /// Forgets the windows that are gone: Windows gives their numbers to others.
    pub fn keep(&mut self, lives: impl Fn(WindowId) -> bool) {
        self.told.retain(|id| lives(*id));
        self.seen.take_if(|id| !lives(*id));
    }

    /// Whether the window in use fills the screen. `fills` looks at one now: Windows does not
    /// always tell when it ends.
    pub fn is_on(&self, front: Option<WindowId>, fills: impl Fn(WindowId) -> bool) -> bool {
        front.is_some_and(|id| (self.seen == Some(id) || self.told.contains(&id)) && fills(id))
    }
}

#[cfg(test)]
mod tests {
    use super::{Pointer::*, *};

    const SCREEN: Rect = Rect { l: 0, t: 0, r: 1920, b: 1080 };
    const BAR: Rect = Rect { l: 669, t: 1006, r: 1250, b: 1066 };

    /// Looks at the pointer every 80 ms for so many seconds.
    fn look(dodge: &mut Dodge, now: &mut Instant, at: Option<Pointer>, full: bool, seconds: f32) {
        for _ in 0..(seconds / 0.08).round() as u32 {
            dodge.look(at, full, *now);
            *now += Duration::from_millis(80);
        }
    }

    fn covered() -> (Dodge, Instant) {
        let mut dodge = Dodge::default();
        dodge.cover(true);
        (dodge, Instant::now())
    }

    fn window(l: i32, t: i32, r: i32, b: i32) -> Rect {
        Rect { l, t, r, b }
    }

    #[test]
    fn only_a_window_over_the_dock_covers_it() {
        let covers = |w: Rect| covers(&[window(10, 10, 300, 300), w], BAR, SCREEN);
        assert!(covers(SCREEN) && covers(window(600, 500, 1300, 1007)));
        assert!(!covers(window(600, 500, 1300, 1006)), "it only touches");
        assert!(!covers(window(0, 0, 669, 1080)) && !covers(window(1250, 0, 1920, 1080)), "beside it");
        assert!(covers(window(900, 1066, 1000, 1200)), "between the dock and the edge");
        assert!(!covers(window(700, 1081, 1200, 1500)), "below the screen");
    }

    #[test]
    fn the_pointer_is_at_the_edge_on_the_dock_or_elsewhere() {
        let at = |x, y| pointer((x, y), BAR, SCREEN);
        assert_eq!([at(3, 1079), at(1000, 1078), at(1900, 1079)], [Edge; 3]);
        assert_eq!([at(700, 1030), at(700, 1070), at(660, 1000)], [Dock; 3]);
        assert_eq!([at(700, 900), at(100, 1030), at(2500, 1079)], [Elsewhere; 3]);
    }

    #[test]
    fn typing_does_not_keep_it_there() {
        // Windows hides the pointer while the user types: the old dock then lost count.
        let (mut dodge, mut now) = covered();
        dodge.show_for(Duration::from_secs(8), now);
        look(&mut dodge, &mut now, Some(Elsewhere), false, 7.9);
        assert!(!dodge.is_away());
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.6);
        assert!(dodge.is_away());
        // Even if nobody looked in between.
        dodge.show_for(Duration::from_secs(8), now);
        now += Duration::from_secs(10);
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.4);
        assert!(dodge.is_away());
    }

    #[test]
    fn a_held_button_says_nothing() {
        let (mut dodge, mut now) = covered();
        look(&mut dodge, &mut now, Some(Edge), false, 0.08);
        look(&mut dodge, &mut now, None, false, 5.0);
        assert!(!dodge.is_away());
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.4);
        assert!(dodge.is_away());
    }

    #[test]
    fn the_edge_brings_it_and_it_stays_under_the_pointer() {
        let (mut dodge, mut now) = covered();
        look(&mut dodge, &mut now, Some(Dock), false, 1.0);
        assert!(dodge.is_away(), "passing over its place is not asking for it");
        look(&mut dodge, &mut now, Some(Edge), false, 0.08);
        look(&mut dodge, &mut now, Some(Dock), false, 4.0);
        assert!(!dodge.is_away());
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.16);
        look(&mut dodge, &mut now, Some(Dock), false, 0.08);
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.16);
        assert!(!dodge.is_away(), "a slip is forgiven");
        look(&mut dodge, &mut now, Some(Elsewhere), false, 0.3);
        assert!(dodge.is_away());
    }

    #[test]
    fn over_full_screen_the_pointer_has_to_rest_there() {
        let (mut dodge, mut now) = covered();
        look(&mut dodge, &mut now, Some(Edge), true, 0.16);
        look(&mut dodge, &mut now, Some(Elsewhere), true, 0.08);
        look(&mut dodge, &mut now, Some(Edge), true, 0.24);
        assert!(dodge.is_away());
        look(&mut dodge, &mut now, Some(Edge), true, 0.08);
        assert!(!dodge.is_away());
    }

    #[test]
    fn once_free_it_starts_over() {
        let (mut dodge, mut now) = covered();
        look(&mut dodge, &mut now, Some(Edge), false, 0.08);
        dodge.cover(true);
        assert!(!dodge.is_away(), "the same news again changes nothing");
        dodge.cover(false);
        assert!(!dodge.is_away());
        dodge.cover(true);
        assert!(dodge.is_away());
    }

    #[test]
    fn only_the_window_in_use_counts() {
        let mut full = FullScreen::default();
        full.told(7, true);
        full.told(7, true);
        assert!(full.is_on(Some(7), |_| true));
        // A video goes on while something else is used, and is there again afterwards.
        full.front(3, false);
        assert!(!full.is_on(Some(3), |_| true) && !full.is_on(None, |_| true));
        full.front(7, true);
        assert!(full.is_on(Some(7), |_| true));
        full.told(7, false);
        assert!(!full.is_on(Some(7), |_| true), "what Windows says is newer than what was seen");
        // It never said that this one ended.
        full.told(4, true);
        assert!(full.is_on(Some(4), |_| true) && !full.is_on(Some(4), |_| false));
    }

    #[test]
    fn a_window_that_is_gone_leaves_nothing_behind() {
        let mut full = FullScreen::default();
        full.told(7, true);
        full.told(8, true);
        full.front(7, true);
        full.keep(|id| id == 8);
        // Another window with the same number.
        assert!(!full.is_on(Some(7), |_| true));
        assert!(full.is_on(Some(8), |_| true));
    }

    #[test]
    fn a_game_fills_the_screen_from_the_start() {
        let mut full = FullScreen::default();
        full.front(9, true);
        assert!(full.is_on(Some(9), |_| true));
        full.front(3, false);
        assert!(!full.is_on(Some(3), |_| true));
        // Told before the window has its new size.
        full.told(5, true);
        full.front(5, false);
        assert!(full.is_on(Some(5), |_| true));
    }
}
