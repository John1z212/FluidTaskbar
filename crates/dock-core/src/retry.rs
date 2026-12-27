//! When to try again what failed, and when to leave it.

use std::time::Duration;

/// The wait after `failures` failed captures of the screen in a row.
pub fn backoff(failures: u32) -> Duration {
    Duration::from_millis(250 << failures.min(5))
}

/// Whether it is better to end than to try once more, after about 24 seconds.
pub fn is_hopeless(failures: u32) -> bool {
    failures >= 8
}

/// Failures of the dock longer ago than this do not count.
pub const WITHIN: Duration = Duration::from_secs(600);

/// Whether a dock that died is started again: not after three times. `failures` are all of
/// them, with the one just now. All times count from the same moment.
pub fn may_restart(failures: &[Duration], now: Duration) -> bool {
    failures.iter().filter(|at| now.checked_sub(**at).is_some_and(|age| age <= WITHIN)).count() < 3
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_and_stops_at_eight_seconds() {
        let ms: Vec<u128> = (0..8).map(|n| backoff(n).as_millis()).collect();
        assert_eq!(ms, [250, 500, 1000, 2000, 4000, 8000, 8000, 8000]);
        assert_eq!(backoff(u32::MAX).as_millis(), 8000);
    }

    #[test]
    fn it_does_not_try_for_ever() {
        // Setting up a new graphics driver takes some seconds.
        assert!(!is_hopeless(1) && !is_hopeless(6));
        let waited: u64 = (0..).take_while(|n| !is_hopeless(n + 1) && *n < 99).map(|n| backoff(n).as_secs()).sum();
        assert!((15..40).contains(&waited), "{waited} s without a dock and without a taskbar");
    }

    #[test]
    fn three_failures_in_ten_minutes_are_enough() {
        let at = |minutes: &[u64]| minutes.iter().map(|m| Duration::from_secs(1000 + m * 60)).collect::<Vec<_>>();
        let may = |minutes: &[u64]| may_restart(&at(minutes), *at(minutes).last().unwrap());
        assert!(may(&[0]) && may(&[0, 1]));
        assert!(!may(&[0, 1, 2]) && !may(&[0, 5, 9]));
        assert!(may(&[0, 5, 11]), "the first one is long ago");
        // The clock was set back: that one says nothing.
        assert!(may_restart(&at(&[50, 60, 1]), at(&[1])[0]));
    }
}
