//! How often the glass takes a new picture of the screen behind it.

use std::time::{Duration, Instant};

/// Time between two pictures while the dock rests, on average: 60 a second.
const RESTING: Duration = Duration::from_micros(16_600);
/// How much sooner one of them may come. A 60 Hz video on a faster screen changes by whole
/// beats of that screen, now early and now late.
const EARLY: Duration = Duration::from_millis(8);
/// The same while the card is busy.
const SPARING: Duration = Duration::from_micros(33_300);
/// A card that takes longer than the first to answer, on average, is busy, and until it takes less
/// than the second. One at ease needs about a millisecond.
const BUSY: (Duration, Duration) = (Duration::from_millis(8), Duration::from_millis(3));
/// Between two looks at a screen that stands still. Each one makes Windows put the screen
/// together once more without the dock, most of what a moving drop costs the graphics card.
const LOOKING: Duration = Duration::from_millis(33);
/// After this many pictures in a row that showed nothing new, the screen counts as still.
const STILL: u32 = 8;

#[derive(Clone, Copy, Debug, Default)]
pub struct Pace {
    due: Option<Instant>,
    same: u32,
    /// How long the card takes to answer, on average.
    answers: Duration,
    busy: bool,
}

impl Pace {
    /// How long to leave a change alone before taking it. With `hurry`, because the dock
    /// draws every frame anyway, only if the card is busy or the screen is still: then all the
    /// changes are the dock's own.
    pub fn wait(&self, now: Instant, hurry: bool) -> Option<Duration> {
        let due = self.due?;
        ((!hurry || self.busy || self.same >= STILL) && now < due).then(|| due - now)
    }

    /// The screen changed, but not behind the glass.
    pub fn missed(&mut self, now: Instant) {
        self.took(now, false, self.answers);
    }

    /// A picture was taken, `new` if it differs from the one before. One that does not is
    /// most likely the dock's own answer to that, and is not counted. `answer`: how long the card took
    /// for it.
    pub fn took(&mut self, now: Instant, new: bool, answer: Duration) {
        self.answers = (self.answers * 7 + answer) / 8;
        self.busy = self.answers > if self.busy { BUSY.1 } else { BUSY.0 };
        let resting = if self.busy { SPARING } else { RESTING };
        self.same = if new { 0 } else { self.same.saturating_add(1) };
        if new {
            let latest = now + resting;
            self.due = Some(self.due.map_or(latest, |due| (due + resting).clamp(latest - EARLY, latest)));
        } else if self.same >= STILL {
            self.due = Some(now + LOOKING);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BEAT: Duration = Duration::from_nanos(6_944_444);
    const QUICK: Duration = Duration::from_micros(900);

    /// Offers a change at each of the given beats of a 144 Hz screen, waiting as
    /// told, and returns at which beats a new picture was taken.
    fn taken(changes: impl Iterator<Item = (u32, bool)>, hurry: bool) -> Vec<u32> {
        let start = Instant::now();
        let mut pace = Pace::default();
        changes
            .filter(|(beat, new)| {
                let now = start + BEAT * *beat;
                let due = pace.wait(now, hurry).is_none();
                if due {
                    pace.took(now, *new, QUICK);
                }
                due
            })
            .map(|(beat, _)| beat)
            .collect()
    }

    #[test]
    fn resting_glass_follows_at_most_60_times_a_second() {
        let n = taken((0..144).map(|b| (b, true)), false).len();
        assert!((48..=61).contains(&n), "{n}");
    }

    #[test]
    fn moving_glass_is_never_held_back() {
        assert_eq!(taken((0..144).map(|b| (b, true)), true).len(), 144);
    }

    #[test]
    fn moving_over_a_still_picture_does_not_look_at_every_beat() {
        // All the changes are the dock's own.
        let n = taken((0..144).map(|b| (b, false)), true).len();
        assert!((24..=40).contains(&n), "{n}");
    }

    #[test]
    fn the_last_change_is_drawn_late_not_lost() {
        let now = Instant::now();
        let mut pace = Pace::default();
        assert_eq!(pace.wait(now, false), None);
        pace.took(now, true, QUICK);
        let soon = now + Duration::from_millis(5);
        let wait = pace.wait(soon, false).unwrap();
        assert!(wait <= Duration::from_millis(12));
        assert_eq!(pace.wait(soon + wait, false), None);
    }

    #[test]
    fn a_card_that_can_hardly_follow_gets_half_the_pictures_until_it_can() {
        let start = Instant::now();
        let mut pace = Pace::default();
        // How many pictures are taken in a second in which the card takes so long for each.
        let mut second = |n: u32, answer: Duration, hurry: bool| {
            let beats = (n * 144..(n + 1) * 144).map(|beat| start + BEAT * beat);
            beats
                .filter(|now| {
                    pace.wait(*now, hurry).is_none() && {
                        pace.took(*now, true, answer);
                        true
                    }
                })
                .count()
        };
        assert!(second(0, QUICK, false) > 45);
        // One late answer is none that counts.
        assert!(second(1, Duration::from_millis(3), false) > 45);
        second(2, Duration::from_millis(20), false);
        assert!((24..=31).contains(&second(3, Duration::from_millis(20), false)));
        assert!(second(4, Duration::from_millis(5), true) <= 31, "while the dock moves as well");
        second(5, QUICK, false);
        assert!(second(6, QUICK, false) > 45);
    }

    /// The pictures of a 60 Hz video come 2 or 3 beats apart.
    fn video() -> Vec<u32> {
        (0..120).map(|picture: u32| (picture * 144).div_ceil(60)).collect()
    }

    #[test]
    fn a_60_hz_video_is_followed_picture_by_picture() {
        assert_eq!(taken(video().into_iter().map(|b| (b, true)), false), video());
    }

    #[test]
    fn the_docks_own_frames_do_not_use_up_the_turns_of_a_video() {
        for hurry in [false, true] {
            // The dock draws one beat after each picture, or at every beat.
            let last = *video().last().unwrap();
            let changes =
                (0..=last).filter(|b| hurry || video().contains(b) || video().contains(&(b.saturating_sub(1))));
            let seen = taken(changes.map(|b| (b, video().contains(&b))), hurry);
            assert!(video().iter().all(|b| seen.contains(b)), "{hurry}");
        }
    }
}
