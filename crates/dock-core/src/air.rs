//! Which windows are on their way into the dock or out of it, and what has to be done next
//! so that no window gets lost and nobody sees a gap.

use crate::WindowId;

/// More at once are only confusing, and each needs a picture of its own.
const MOST: usize = 3;
/// A picture that takes longer than this comes too late.
const READING: f32 = 0.25;
/// For so long the picture waits over a window that does not go away.
const LEAVING: f32 = 0.15;
/// For so long it waits for a window that does not come back.
const LANDING: f32 = 0.6;
/// For so long at most the picture stays over a window that is back but has not drawn itself yet.
const BLANK: f32 = 0.5;
/// The picture gives way to the window in this time.
const FADE: f32 = 0.09;

/// What Windows says about a window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    Open,
    /// Open, but still without what is in it.
    Blank,
    Minimised,
    Gone,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Do {
    /// Minimise it or bring it back without an effect.
    Plain { window: WindowId, opening: bool },
    /// It has just gone by itself: put its picture there at once.
    Cover(WindowId),
    /// Get its picture ready for the way.
    Read(WindowId),
    /// The picture is there. Show it where the way begins.
    Start { window: WindowId, opening: bool },
    /// Minimise it, now that its picture lies over it.
    Minimise(WindowId),
    /// Go the other way from here.
    Turn(WindowId),
    /// Bring it back below its picture.
    Show(WindowId),
    /// It has reached its icon.
    Arrive(WindowId),
    /// Take its picture away.
    Drop(WindowId),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Reading,
    /// Its picture lies over it, and it was told to go.
    Leaving,
    Flying,
    /// It was told to come back.
    Landing,
    /// It is back, and its picture fades.
    Fading,
}
use Stage::*;

#[derive(Clone, Debug)]
struct Trip {
    window: WindowId,
    opening: bool,
    stage: Stage,
    /// Seconds in this stage.
    time: f32,
    /// Whether it has been minimised since the trip began.
    away: bool,
}

impl Trip {
    fn go(&mut self, stage: Stage) {
        (self.stage, self.time) = (stage, 0.0);
    }

    fn land(&mut self) -> Do {
        self.go(Landing);
        Do::Show(self.window)
    }
}

#[derive(Debug, Default)]
pub struct Air {
    trips: Vec<Trip>,
}

impl Air {
    fn at(&self, window: WindowId) -> Option<usize> {
        self.trips.iter().position(|t| t.window == window)
    }

    fn stage(&self, window: WindowId, stage: Stage) -> Option<&Trip> {
        self.trips.iter().find(|t| t.window == window && t.stage == stage)
    }

    fn begin(&mut self, window: WindowId, opening: bool, away: bool) -> Do {
        self.trips.push(Trip { window, opening, stage: Reading, time: 0.0, away });
        Do::Read(window)
    }

    /// The user wants `window` minimised, or back if `opening`. `free` is whether effects
    /// may run now.
    pub fn ask(&mut self, window: WindowId, opening: bool, free: bool) -> Vec<Do> {
        let Some(at) = self.at(window) else {
            let room = free && self.trips.len() < MOST;
            return vec![if room { self.begin(window, opening, opening) } else { Do::Plain { window, opening } }];
        };
        let trip = &mut self.trips[at];
        // Once more means back, whatever the window looks like to the rest of the dock.
        match trip.stage {
            Reading if trip.away && !trip.opening => {
                trip.opening = true;
                vec![trip.land()]
            }
            Leaving | Flying => {
                trip.opening = !trip.opening;
                if trip.stage == Flying { vec![Do::Turn(window)] } else { Vec::new() }
            }
            Reading => {
                self.trips.remove(at);
                vec![Do::Drop(window)]
            }
            Landing | Fading => {
                self.trips.remove(at);
                [vec![Do::Drop(window)], self.ask(window, opening, free)].concat()
            }
        }
    }

    /// These windows were minimised, by the dock or not. `used` are the ones that were in
    /// use lately: of many at once only the first of those gets an effect.
    pub fn left(&mut self, gone: &[WindowId], used: &[WindowId], free: bool) -> Vec<Do> {
        let mut all = Vec::new();
        for trip in self.trips.iter_mut().filter(|t| t.stage == Reading && !t.away && gone.contains(&t.window)) {
            trip.away = true;
            all.push(Do::Cover(trip.window));
        }
        if let Some(&window) = used.iter().find(|id| gone.contains(id))
            && free
            && self.trips.len() < MOST
            && self.at(window).is_none()
        {
            all.extend([Do::Cover(window), self.begin(window, false, true)]);
        }
        all
    }

    /// The picture asked for with `Do::Read` is there, or there is none.
    pub fn read(&mut self, window: WindowId, worked: bool) -> Vec<Do> {
        let Some(at) = self.at(window).filter(|at| self.trips[*at].stage == Reading) else { return Vec::new() };
        if !worked {
            return self.give_up(at);
        }
        let trip = &mut self.trips[at];
        let start = Do::Start { window, opening: trip.opening };
        if trip.away {
            trip.go(Flying);
            vec![start]
        } else {
            trip.go(Leaving);
            vec![start, Do::Minimise(window)]
        }
    }

    fn give_up(&mut self, at: usize) -> Vec<Do> {
        let Trip { window, opening, away, .. } = self.trips.remove(at);
        let mut all = vec![Do::Drop(window)];
        if opening || !away {
            all.push(Do::Plain { window, opening });
        }
        all
    }

    /// The way of this one has ended.
    pub fn over(&mut self, window: WindowId) -> Vec<Do> {
        let Some(at) = self.at(window) else { return Vec::new() };
        if self.trips[at].opening {
            return vec![self.trips[at].land()];
        }
        self.trips.remove(at);
        vec![Do::Arrive(window), Do::Drop(window)]
    }

    /// `dt` seconds have passed.
    pub fn step(&mut self, dt: f32, seen: impl Fn(WindowId) -> Seen) -> Vec<Do> {
        let mut all = Vec::new();
        for at in (0..self.trips.len()).rev() {
            let trip = &mut self.trips[at];
            trip.time += dt;
            let (mut now, time) = (seen(trip.window), trip.time);
            if now == Seen::Blank && (trip.stage != Landing || time > BLANK) {
                now = Seen::Open;
            }
            let ends = match trip.stage {
                _ if now == Seen::Gone => true,
                // It never went.
                Leaving => now == Seen::Open && time > LEAVING && trip.opening,
                Landing => now == Seen::Minimised && time > LANDING,
                Fading => time > FADE,
                Reading | Flying => false,
            };
            if ends {
                all.push(Do::Drop(self.trips.remove(at).window));
                continue;
            }
            trip.away |= now == Seen::Minimised && matches!(trip.stage, Leaving | Flying);
            match (trip.stage, now) {
                (Reading, _) if time > READING => all.extend(self.give_up(at)),
                (Leaving, Seen::Minimised) if trip.opening => all.push(trip.land()),
                (Leaving, Seen::Minimised) => trip.go(Flying),
                (Leaving, _) if time > LEAVING => trip.go(Flying),
                // Something else brought it back.
                (Flying, Seen::Open) if trip.away => trip.go(Fading),
                (Landing, Seen::Open) => trip.go(Fading),
                _ => {}
            }
        }
        all
    }

    /// Whether its picture moves on now.
    pub fn flies(&self, window: WindowId) -> bool {
        self.stage(window, Flying).is_some()
    }

    /// The window that is on its way back and is not there yet: the last one asked for.
    pub fn coming(&self) -> Option<WindowId> {
        let comes = |t: &&Trip| t.opening && matches!(t.stage, Reading | Leaving | Flying);
        self.trips.iter().rev().find(comes).map(|t| t.window)
    }

    /// Whether a picture is still wanted, and if so whether for the way back.
    pub fn waits(&self, window: WindowId) -> Option<bool> {
        self.stage(window, Reading).map(|t| t.opening)
    }

    /// Ends every trip at once. The windows go where they were going.
    pub fn stop(&mut self) -> Vec<Do> {
        let mut all = Vec::new();
        for Trip { window, opening, stage, away, .. } in self.trips.drain(..) {
            all.push(Do::Drop(window));
            if stage != Fading && opening == away {
                all.push(Do::Plain { window, opening });
            }
        }
        all
    }

    /// How much of its picture still shows once the window is back.
    pub fn alpha(&self, window: WindowId) -> f32 {
        self.stage(window, Fading).map_or(1.0, |t| (1.0 - t.time / FADE).clamp(0.0, 1.0))
    }

    pub fn is_empty(&self) -> bool {
        self.trips.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Do::*;

    const A: WindowId = 10;
    const B: WindowId = 20;
    const FRAME: f32 = 1.0 / 144.0;

    fn step(air: &mut Air, seconds: f32, seen: Seen) -> Vec<Do> {
        (0..(seconds / FRAME).ceil() as u32).flat_map(|_| air.step(FRAME, |_| seen)).collect()
    }

    /// `A` on its way down, minimised.
    fn down() -> Air {
        let mut air = Air::default();
        assert_eq!(air.ask(A, false, true), [Read(A)]);
        assert_eq!(air.read(A, true), [Start { window: A, opening: false }, Minimise(A)]);
        assert_eq!(air.step(FRAME, |_| Seen::Minimised), []);
        assert!(air.flies(A));
        air
    }

    #[test]
    fn it_goes_only_once_its_picture_lies_over_it() {
        let mut air = Air::default();
        assert_eq!(air.ask(A, false, true), [Read(A)], "the window stays for now");
        assert_eq!(step(&mut air, 0.03, Seen::Open), []);
        assert_eq!(air.read(A, true), [Start { window: A, opening: false }, Minimise(A)]);
        assert_eq!(step(&mut air, 0.02, Seen::Open), []);
        assert!(!air.flies(A), "nothing moves while the window is still there");
        assert_eq!(air.step(FRAME, |_| Seen::Minimised), []);
        assert!(air.flies(A));
        assert_eq!(air.over(A), [Arrive(A), Drop(A)]);
        assert!(air.is_empty());
    }

    #[test]
    fn it_comes_back_below_its_picture() {
        let mut air = Air::default();
        assert_eq!(air.ask(A, true, true), [Read(A)]);
        assert_eq!(air.read(A, true), [Start { window: A, opening: true }]);
        assert!(air.flies(A));
        assert_eq!(air.over(A), [Show(A)]);
        assert_eq!(step(&mut air, 0.1, Seen::Minimised), []);
        assert_eq!(air.alpha(A), 1.0, "the window is not there yet");
        assert_eq!(air.step(FRAME, |_| Seen::Open), []);
        assert_eq!(air.step(FADE / 2.0, |_| Seen::Open), []);
        assert!((0.3..0.7).contains(&air.alpha(A)), "{}", air.alpha(A));
        assert_eq!(air.step(FADE, |_| Seen::Open), [Drop(A)]);
        assert!(air.is_empty());
    }

    #[test]
    fn who_changes_their_mind_sees_it_turn_round() {
        let mut air = down();
        assert_eq!(air.coming(), None, "it goes away");
        air.ask(A, true, true);
        assert_eq!(air.coming(), Some(A));
        air.ask(B, true, true);
        assert_eq!(air.coming(), Some(B), "the last one counts");
        air.ask(B, false, true);
        assert_eq!(air.coming(), Some(A));
        assert_eq!(air.ask(A, false, true), [Turn(A)]);
        assert_eq!(air.coming(), None);
        air.ask(A, true, true);
        air.over(A);
        assert_eq!(air.coming(), None, "it is there");
    }

    #[test]
    fn its_picture_stays_until_the_window_has_drawn_itself() {
        let landing = || {
            let mut air = Air::default();
            air.ask(A, true, true);
            air.read(A, true);
            air.over(A);
            air
        };
        let mut air = landing();
        assert_eq!(step(&mut air, 0.3, Seen::Blank), []);
        assert_eq!(air.alpha(A), 1.0, "an empty window would show through");
        air.step(FRAME, |_| Seen::Open);
        assert_eq!(step(&mut air, 0.2, Seen::Open), [Drop(A)]);
        let mut air = landing();
        assert_eq!(step(&mut air, 1.0, Seen::Blank), [Drop(A)], "one that never does is shown as it is");
    }

    #[test]
    fn without_effects_it_just_happens() {
        let mut air = Air::default();
        assert_eq!(air.ask(A, false, false), [Plain { window: A, opening: false }]);
        assert_eq!(air.ask(A, true, false), [Plain { window: A, opening: true }]);
        assert_eq!(air.left(&[A], &[A], false), []);
        assert!(air.is_empty());
    }

    #[test]
    fn no_picture_no_effect_but_the_window_obeys() {
        for opening in [false, true] {
            let mut air = Air::default();
            air.ask(A, opening, true);
            assert_eq!(air.read(A, false), [Drop(A), Plain { window: A, opening }]);
            air.ask(A, opening, true);
            let seen = if opening { Seen::Minimised } else { Seen::Open };
            assert_eq!(step(&mut air, 0.4, seen), [Drop(A), Plain { window: A, opening }], "too slow");
            assert_eq!(air.read(A, true), [], "too late");
            assert!(air.is_empty());
        }
    }

    #[test]
    fn only_the_window_in_use_flies_when_many_minimise() {
        let mut air = Air::default();
        assert_eq!(air.left(&[B, A, 30], &[A, 40], true), [Cover(A), Read(A)]);
        assert_eq!(air.left(&[B], &[A], true), [], "not the one in use");
        assert_eq!(air.read(A, true), [Start { window: A, opening: false }]);
        assert!(air.flies(A), "it is gone already");
    }

    #[test]
    fn what_the_dock_minimised_itself_is_no_news() {
        let mut air = Air::default();
        air.ask(A, false, true);
        air.read(A, true);
        assert_eq!(air.left(&[A], &[A], true), []);
        assert_eq!(air.over(A), [Arrive(A), Drop(A)]);
    }

    #[test]
    fn a_window_minimised_by_its_button_while_its_picture_is_read() {
        let mut air = Air::default();
        air.ask(A, false, true);
        assert_eq!(air.left(&[A], &[A], true), [Cover(A)]);
        assert_eq!(air.read(A, true), [Start { window: A, opening: false }]);
    }

    #[test]
    fn a_click_midway_turns_it_around() {
        let mut air = down();
        assert_eq!(air.ask(A, true, true), [Turn(A)]);
        assert_eq!(air.over(A), [Show(A)]);
        let mut air = down();
        air.ask(A, true, true);
        // Whatever the click was taken for.
        assert_eq!(air.ask(A, true, true), [Turn(A)]);
        assert_eq!(air.over(A), [Arrive(A), Drop(A)]);
    }

    #[test]
    fn a_click_before_the_start_calls_it_off() {
        for opening in [false, true] {
            let mut air = Air::default();
            air.ask(A, opening, true);
            assert_eq!(air.ask(A, opening, true), [Drop(A)]);
            assert!(air.is_empty());
        }
        let mut air = Air::default();
        air.left(&[A], &[A], true);
        assert_eq!(air.ask(A, true, true), [Show(A)], "it is gone, so it has to come back");
    }

    #[test]
    fn a_click_while_it_lands_minimises_it_again() {
        let mut air = Air::default();
        air.ask(A, true, true);
        air.read(A, true);
        air.over(A);
        air.step(FRAME, |_| Seen::Open);
        assert_eq!(air.ask(A, false, true), [Drop(A), Read(A)]);
        assert!(!air.is_empty());
    }

    #[test]
    fn a_closed_window_ends_its_flight() {
        for mut air in [down(), {
            let mut a = Air::default();
            a.ask(A, true, true);
            a
        }] {
            assert_eq!(air.step(FRAME, |_| Seen::Gone), [Drop(A)]);
            assert!(air.is_empty());
        }
    }

    #[test]
    fn a_window_that_comes_back_another_way_wins() {
        let mut air = down();
        assert_eq!(air.step(FRAME, |_| Seen::Open), [], "its picture fades");
        assert!(!air.flies(A));
        assert_eq!(step(&mut air, 0.2, Seen::Open), [Drop(A)]);
    }

    #[test]
    fn a_window_that_hangs_holds_nothing_up() {
        let mut air = Air::default();
        air.ask(A, false, true);
        air.read(A, true);
        assert_eq!(step(&mut air, 0.2, Seen::Open), []);
        assert!(air.flies(A), "its picture goes without it");
        assert_eq!(step(&mut air, 0.2, Seen::Open), [], "it never went, so it did not come back either");
        assert!(air.flies(A));
        let mut air = Air::default();
        air.ask(A, true, true);
        air.read(A, true);
        air.over(A);
        assert_eq!(step(&mut air, 0.7, Seen::Minimised), [Drop(A)]);
    }

    #[test]
    fn stopped_midway_every_window_gets_where_it_was_going() {
        let mut air = down();
        air.ask(B, true, true);
        air.ask(30, false, true);
        assert_eq!((air.waits(A), air.waits(B), air.waits(30)), (None, Some(true), Some(false)));
        let back = |window, opening| Plain { window, opening };
        assert_eq!(air.stop(), [Drop(A), Drop(B), back(B, true), Drop(30), back(30, false)]);
        assert!(air.is_empty());
    }

    #[test]
    fn a_few_at_once_and_no_more() {
        let mut air = Air::default();
        for window in 1..=3 {
            assert_eq!(air.ask(window, false, true), [Read(window)]);
        }
        assert_eq!(air.ask(4, false, true), [Plain { window: 4, opening: false }]);
        assert_eq!(air.left(&[5], &[5], true), []);
    }

    #[test]
    fn effects_switched_off_midway_let_it_finish() {
        let mut air = down();
        assert_eq!(air.ask(A, true, false), [Turn(A)]);
    }
}
