//! When to draw the next frame.

use std::time::{Duration, Instant};

use windows::{
    Win32::{
        Foundation::HANDLE,
        Graphics::{
            DirectComposition::DCompositionWaitForCompositorClock,
            Dwm::{DWM_TIMING_INFO, DwmGetCompositionTimingInfo},
        },
        System::{Performance::QueryPerformanceFrequency, Threading::*},
    },
    core::Owned,
};

/// Longest wait for the screen's beat, which stops with the screen.
const LONGEST_MS: u32 = 100;
/// The beat of a 60 Hz screen, the slowest that is common.
const LONGEST: Duration = Duration::from_micros(16_668);

/// The beat of the screen. Windows starts to put the screen together right at the beat, so a
/// frame drawn then is sometimes in time and sometimes not: 1 in 11 frames stayed for two
/// beats. Drawn halfway to the next beat it was 1 in 70.
pub struct Beat {
    timer: Option<Owned<HANDLE>>,
    /// From one beat to the next. Zero if Windows does not say.
    period: Duration,
    /// The one the last frame was drawn for.
    last: Option<Instant>,
}

/// This thread goes before others that are ready to run, and at full speed also on battery: it does
/// little, and each time it comes too late the screen stands still for a beat.
fn go_first() {
    let full_speed = THREAD_POWER_THROTTLING_STATE {
        Version: THREAD_POWER_THROTTLING_CURRENT_VERSION,
        ControlMask: THREAD_POWER_THROTTLING_EXECUTION_SPEED,
        StateMask: 0,
    };
    let size = size_of_val(&full_speed) as u32;
    // SAFETY: Concerns only this thread; the value has the size given. Where it is refused the thread
    // waits in line as before.
    unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
        let _ = SetThreadInformation(GetCurrentThread(), ThreadPowerThrottling, (&raw const full_speed).cast(), size);
    }
}

impl Beat {
    /// For the thread that draws.
    pub fn new() -> Self {
        go_first();
        let how = CREATE_WAITABLE_TIMER_HIGH_RESOLUTION;
        // SAFETY: The new handle is owned here and closed once.
        let timer =
            unsafe { CreateWaitableTimerExW(None, None, how, TIMER_ALL_ACCESS.0).map(|timer| Owned::new(timer)).ok() };
        let mut beat = Self { timer, period: Duration::ZERO, last: None };
        beat.refresh();
        beat
    }

    /// Asks again how fast the screen is. Call when a movement starts.
    pub fn refresh(&mut self) {
        self.last = None;
        let mut info = DWM_TIMING_INFO { cbSize: size_of::<DWM_TIMING_INFO>() as u32, ..Default::default() };
        let mut hz = 0;
        // SAFETY: Valid outputs, the first with its size set.
        let known = unsafe {
            DwmGetCompositionTimingInfo(Default::default(), &mut info).is_ok()
                && QueryPerformanceFrequency(&mut hz).is_ok()
        };
        self.period = if known { period(info.qpcRefreshPeriod, hz as u64) } else { Duration::ZERO };
    }

    /// How long a frame stays on the screen.
    pub fn period(&self) -> Duration {
        if self.period.is_zero() { LONGEST } else { self.period }
    }

    /// The beat the last frame was drawn for.
    pub fn last(&self) -> Option<Instant> {
        self.last
    }

    /// Sleeps until halfway between the next two beats.
    pub fn wait(&mut self) {
        let beat = missed(self.last, Instant::now(), self.period).unwrap_or_else(|| {
            // SAFETY: Waits for the clock, and not forever.
            unsafe { DCompositionWaitForCompositorClock(None, LONGEST_MS) };
            Instant::now()
        });
        self.last = Some(beat);
        let due = -((beat + self.period / 2).saturating_duration_since(Instant::now()).as_nanos() as i64 / 100);
        if let Some(timer) = self.timer.as_ref().filter(|_| due < 0) {
            // SAFETY: Waits for a live timer, and not forever.
            unsafe {
                if SetWaitableTimer(**timer, &due, 0, None, None, false).is_ok() {
                    WaitForSingleObject(**timer, LONGEST_MS);
                }
            }
        }
    }
}

fn period(ticks: u64, hz: u64) -> Duration {
    Duration::from_nanos(ticks.saturating_mul(1_000_000_000).checked_div(hz).unwrap_or(0)).min(LONGEST)
}

/// The beat that passed unheard while the last frame was still being drawn, if it is not too
/// late to draw for it now.
fn missed(last: Option<Instant>, now: Instant, period: Duration) -> Option<Instant> {
    let beat = last? + period;
    (!period.is_zero() && now >= beat && now <= beat + period / 2).then_some(beat)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_frame_costs_no_second_one() {
        let (period, start) = (Duration::from_micros(6_944), Instant::now());
        let after = |us: u64| missed(Some(start), start + Duration::from_micros(us), period);
        assert_eq!(after(6_000), None, "the next beat is still to come");
        assert_eq!([after(7_500), after(10_400)], [Some(start + period); 2]);
        assert_eq!(after(11_000), None, "too late for this one as well");
        assert_eq!(after(500_000), None, "it has rested");
        assert_eq!(missed(None, start, period), None);
        assert_eq!(missed(Some(start), start, Duration::ZERO), None);
    }

    #[test]
    fn the_beat_follows_the_screen_but_no_strange_answers() {
        assert_eq!(period(69_444, 10_000_000), Duration::from_nanos(6_944_400));
        assert_eq!(period(166_667, 10_000_000), Duration::from_nanos(16_666_700));
        assert_eq!([period(0, 10_000_000), period(69_444, 0)], [Duration::ZERO; 2]);
        assert_eq!(period(u64::MAX, 1), LONGEST);
    }
}
