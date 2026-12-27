//! What the clock says, and everything that counts. Times are seconds since 1970 of the clock
//! on the wall, so that a computer that slept meanwhile does not count wrong. `east` is how
//! many seconds that clock is ahead of Greenwich.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{
    dates::date_of,
    says,
    speech::{english, say},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Now {
    pub year: i32,
    pub month: u8,
    pub day: u8,
    /// 0 is Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

/// `twelve`: whether the day has two times twelve hours.
pub fn time_text(now: &Now, twelve: bool, seconds: bool) -> String {
    let seconds = if seconds { format!(":{:02}", now.second) } else { String::new() };
    if twelve {
        let half = if now.hour < 12 { say("SA", "AM") } else { say("CH", "PM") };
        return format!("{}:{:02}{seconds} {half}", (now.hour + 11) % 12 + 1, now.minute);
    }
    format!("{:02}:{:02}{seconds}", now.hour, now.minute)
}

/// The name of a day of the week, counted like `Now::weekday`.
pub fn weekday_name(weekday: u8) -> &'static str {
    let all = say(
        ["Chủ nhật", "Thứ hai", "Thứ ba", "Thứ tư", "Thứ năm", "Thứ sáu", "Thứ bảy"],
        ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"],
    );
    all[usize::from(weekday % 7)]
}

/// Such as "T3" or "Tue".
pub fn weekday_short(weekday: u8) -> &'static str {
    let all = say(["CN", "T2", "T3", "T4", "T5", "T6", "T7"], ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"]);
    all[usize::from(weekday % 7)]
}

/// The name of a month, 1 being the first: "Tháng 2" or "February".
pub fn month_name(month: u8) -> String {
    if english() { MONTHS[usize::from(month.clamp(1, 12)) - 1].into() } else { format!("Tháng {month}") }
}

/// Such as "28/12". In English the month is written out: who reads it may put either first.
pub fn day_text(month: u8, day: u8) -> String {
    if english() { format!("{} {day}", &month_name(month)[..3]) } else { format!("{day}/{month}") }
}

pub const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub fn date_text(now: &Now) -> String {
    format!("{}, {}", weekday_short(now.weekday), day_text(now.month, now.day))
}

/// How long the text stays right.
pub fn until_next_minute(now: &Now) -> Duration {
    Duration::from_secs(60 - u64::from(now.second.min(59)))
}

/// Which day it is there.
pub fn day_at(at: f64, east: i64) -> i64 {
    (at as i64 + east).div_euclid(86_400)
}

/// Such as "14:30".
pub fn hour_text(at: f64, east: i64) -> String {
    let second = (at as i64 + east).rem_euclid(86_400);
    format!("{}:{:02}", second / 3600, second / 60 % 60)
}

/// Such as "14:30", "mai 8:00" or "28/12 9:00", in one word only if it is today.
pub fn when_text(at: f64, now: f64, east: i64) -> String {
    let (day, hour) = (day_at(at, east), hour_text(at, east));
    match day - day_at(now, east) {
        0 => hour,
        1 => says!("mai {hour}", "tomorrow {hour}"),
        _ => {
            let (_, month, day) = date_of(day);
            format!("{} {hour}", day_text(month, day))
        }
    }
}

/// How much of the current second has passed: one that counts up shows whole ones only.
pub fn passed_text(seconds: f64) -> String {
    clock_text(seconds.floor())
}

/// Such as "4:05,3".
pub fn exact_text(seconds: f64) -> String {
    let tenths = (seconds.max(0.0) * 10.0 + 1e-6) as u64;
    format!("{}{}{}", passed_text((tenths / 10) as f64), say(',', '.'), tenths % 10)
}

/// Such as "4:05" or "1:20:00". The last second still shows as one.
pub fn clock_text(seconds: f64) -> String {
    let s = seconds.max(0.0).ceil() as u64;
    if s < 3600 {
        format!("{}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Countdown {
    #[default]
    Off,
    /// Ends at this time.
    Runs { ends: f64, all: f64 },
    /// This much is left.
    Rests { left: f64, all: f64 },
}

impl Countdown {
    pub fn start(seconds: f64, now: f64) -> Self {
        Self::Runs { ends: now + seconds, all: seconds }
    }

    /// Stops counting, or goes on.
    pub fn hold(&mut self, now: f64) {
        *self = match *self {
            Self::Runs { ends, all } => Self::Rests { left: (ends - now).max(0.0), all },
            Self::Rests { left, all } => Self::Runs { ends: now + left, all },
            Self::Off => Self::Off,
        };
    }

    /// More time, or less, but never less than nothing.
    pub fn add(&mut self, seconds: f64, now: f64) {
        match self {
            Self::Runs { ends, all } => (*ends, *all) = ((*ends + seconds).max(now), (*all + seconds).max(1.0)),
            Self::Rests { left, all } => (*left, *all) = ((*left + seconds).max(0.0), (*all + seconds).max(1.0)),
            Self::Off => {}
        }
    }

    /// `None` while it is off.
    pub fn left(&self, now: f64) -> Option<f64> {
        match self {
            Self::Off => None,
            Self::Runs { ends, .. } => Some((ends - now).max(0.0)),
            Self::Rests { left, .. } => Some(*left),
        }
    }

    /// How much of it is left, from 1 to 0.
    pub fn part(&self, now: f64) -> f32 {
        let (Self::Runs { all, .. } | Self::Rests { all, .. }) = self else { return 0.0 };
        (self.left(now).unwrap_or(0.0) / all.max(1.0)).clamp(0.0, 1.0) as f32
    }

    pub fn runs(&self) -> bool {
        matches!(self, Self::Runs { .. })
    }

    /// Whether the time is up.
    pub fn is_over(&self, now: f64) -> bool {
        matches!(self, Self::Runs { ends, .. } if *ends <= now)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Phase {
    #[default]
    Work,
    Short,
    Long,
}

impl Phase {
    pub fn seconds(self) -> f64 {
        60.0 * match self {
            Self::Work => 25.0,
            Self::Short => 5.0,
            Self::Long => 15.0,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Work => say("Tập trung", "Focus"),
            Self::Short => say("Nghỉ ngắn", "Short break"),
            Self::Long => say("Nghỉ dài", "Long break"),
        }
    }
}

/// How many rounds of work come before the long rest.
pub const ROUNDS: u8 = 4;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pomodoro {
    pub phase: Phase,
    /// Rounds of work that are done, up to `ROUNDS`.
    pub done: u8,
    pub clock: Countdown,
}

impl Pomodoro {
    /// Starts, stops counting, or goes on.
    pub fn press(&mut self, now: f64) {
        match self.clock {
            Countdown::Off => self.clock = Countdown::start(self.phase.seconds(), now),
            _ => self.clock.hold(now),
        }
    }

    /// The next phase, which waits for the user to begin it.
    pub fn next(&mut self) {
        self.phase = match self.phase {
            Phase::Work => {
                self.done += 1;
                if self.done >= ROUNDS { Phase::Long } else { Phase::Short }
            }
            Phase::Short => Phase::Work,
            Phase::Long => {
                self.done = 0;
                Phase::Work
            }
        };
        self.clock = Countdown::Off;
    }

    pub fn left(&self, now: f64) -> f64 {
        self.clock.left(now).unwrap_or(self.phase.seconds())
    }
}

/// More than anybody counts.
const LAPS: usize = 200;

/// Counts up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stopwatch {
    /// Since when it runs.
    since: Option<f64>,
    /// What it had counted before.
    had: f64,
    /// How long each lap took, the latest first.
    pub laps: Vec<f64>,
}

impl Stopwatch {
    /// Starts, stops, or goes on.
    pub fn press(&mut self, now: f64) {
        let time = self.time(now);
        (self.had, self.since) = (time, if self.since.is_some() { None } else { Some(now) });
    }

    /// Ends a lap while it runs, and forgets everything while it does not. The last of
    /// `LAPS` just goes on: without the first ones the others would be wrong.
    pub fn lap(&mut self, now: f64) {
        if self.runs() {
            let lap = self.time(now) - self.laps.iter().sum::<f64>();
            if self.laps.len() < LAPS {
                self.laps.insert(0, lap);
            }
        } else {
            *self = Self::default();
        }
    }

    pub fn time(&self, now: f64) -> f64 {
        self.had + self.since.map_or(0.0, |since| (now - since).max(0.0))
    }

    pub fn runs(&self) -> bool {
        self.since.is_some()
    }
}

/// All that counts, as it is kept while the dock does not run.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clocks {
    pub timer: Countdown,
    pub pomodoro: Pomodoro,
    pub stopwatch: Stopwatch,
    /// When the computer is to be turned off.
    pub off: Option<f64>,
}

impl Clocks {
    /// What cannot be read is off.
    pub fn read(text: &str) -> Self {
        let all: Value = serde_json::from_str(text).unwrap_or_default();
        let number = |value: &Value| value.as_f64().filter(|n| (0.0..1e12).contains(n));
        let clock = |value: &Value| {
            let all = number(&value["all"])?;
            let runs = number(&value["ends"]).map(|ends| Countdown::Runs { ends, all });
            runs.or(number(&value["left"]).map(|left| Countdown::Rests { left, all }))
        };
        let phase = match all["phase"].as_str() {
            Some("short") => Phase::Short,
            Some("long") => Phase::Long,
            _ => Phase::Work,
        };
        let done = all["rounds"].as_u64().map_or(0, |done| done.min(ROUNDS.into()) as u8);
        let laps = all["laps"].as_array().into_iter().flatten().filter_map(number).take(LAPS).collect();
        Self {
            timer: clock(&all["timer"]).unwrap_or_default(),
            pomodoro: Pomodoro { phase, done, clock: clock(&all["pomodoro"]).unwrap_or_default() },
            stopwatch: Stopwatch { since: number(&all["since"]), had: number(&all["had"]).unwrap_or_default(), laps },
            off: number(&all["off"]),
        }
    }

    pub fn write(&self) -> String {
        let clock = |clock: Countdown| match clock {
            Countdown::Off => Value::Null,
            Countdown::Runs { ends, all } => json!({ "ends": ends, "all": all }),
            Countdown::Rests { left, all } => json!({ "left": left, "all": all }),
        };
        let phase = match self.pomodoro.phase {
            Phase::Work => "work",
            Phase::Short => "short",
            Phase::Long => "long",
        };
        let Stopwatch { since, had, laps } = &self.stopwatch;
        let all = json!({
            "timer": clock(self.timer), "pomodoro": clock(self.pomodoro.clock), "phase": phase,
            "rounds": self.pomodoro.done, "since": since, "had": had, "laps": laps, "off": self.off,
        });
        format!("{all:#}\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(day: u8, weekday: u8, hour: u8, minute: u8, second: u8) -> Now {
        Now { year: 2026, month: 12, day, weekday, hour, minute, second }
    }

    #[test]
    fn date_is_vietnamese() {
        assert_eq!(date_text(&at(24, 4, 0, 0, 0)), "T5, 24/12");
        assert_eq!(date_text(&at(27, 0, 0, 0, 0)), "CN, 27/12");
    }

    #[test]
    fn time_has_two_digits_each() {
        assert_eq!(time_text(&at(24, 4, 7, 5, 0), false, false), "07:05");
    }

    #[test]
    fn the_minute_ends_on_time() {
        assert_eq!(until_next_minute(&at(24, 4, 0, 0, 59)), Duration::from_secs(1));
        assert_eq!(until_next_minute(&at(24, 4, 0, 0, 0)), Duration::from_secs(60));
    }

    #[test]
    fn the_time_can_have_twelve_hours_and_seconds() {
        let says = |hour, twelve, seconds| time_text(&at(1, 1, hour, 5, 9), twelve, seconds);
        assert_eq!([says(0, true, false), says(12, true, false)], ["12:05 SA", "12:05 CH"]);
        assert_eq!([says(23, true, true), says(23, false, true)], ["11:05:09 CH", "23:05:09"]);
    }

    #[test]
    fn a_stopwatch_adds_up_what_it_ran() {
        let mut watch = Stopwatch::default();
        watch.press(100.0);
        assert_eq!((watch.time(103.5), watch.runs()), (3.5, true));
        watch.lap(103.5);
        watch.lap(105.0);
        assert_eq!(watch.laps, [1.5, 3.5]);
        watch.press(106.0);
        assert_eq!((watch.time(500.0), watch.runs()), (6.0, false));
        watch.press(600.0);
        assert_eq!(watch.time(601.0), 7.0);
        watch.press(601.0);
        watch.lap(602.0);
        assert_eq!(watch, Stopwatch::default());
        assert_eq!([exact_text(65.37), exact_text(3725.0)], ["1:05,3", "1:02:05,0"]);
    }

    #[test]
    fn however_many_laps_there_are_they_add_up() {
        let mut watch = Stopwatch::default();
        watch.press(0.0);
        (1..=500).for_each(|n| watch.lap(f64::from(n)));
        assert!(watch.laps.iter().all(|lap| *lap == 1.0), "{:?}", watch.laps.first());
    }

    #[test]
    fn a_computer_that_slept_counts_right() {
        let clock = Countdown::start(600.0, 1000.0);
        assert_eq!((clock.left(1090.0), clock.is_over(1090.0)), (Some(510.0), false));
        // It wakes an hour later.
        assert_eq!((clock.left(4600.0), clock.is_over(4600.0)), (Some(0.0), true));
        assert_eq!(clock.part(1300.0), 0.5);
    }

    #[test]
    fn held_it_loses_no_second() {
        let mut clock = Countdown::start(60.0, 0.0);
        clock.hold(20.0);
        assert_eq!((clock.left(500.0), clock.is_over(500.0), clock.runs()), (Some(40.0), false, false));
        clock.hold(500.0);
        assert_eq!((clock.left(510.0), clock.is_over(540.0)), (Some(30.0), true));
        clock.add(60.0, 510.0);
        assert_eq!(clock.left(510.0), Some(90.0));
        clock.add(-600.0, 510.0);
        assert_eq!(clock.left(510.0), Some(0.0));
        let mut off = Countdown::Off;
        off.hold(3.0);
        assert_eq!((off, off.left(5.0)), (Countdown::Off, None));
    }

    #[test]
    fn four_rounds_of_work_then_a_long_rest() {
        let mut all = Pomodoro::default();
        let mut phases = vec![all.phase];
        for _ in 0..9 {
            all.next();
            phases.push(all.phase);
        }
        use Phase::*;
        assert_eq!(phases, [Work, Short, Work, Short, Work, Short, Work, Long, Work, Short]);
        assert_eq!((all.done, all.clock, all.left(0.0)), (1, Countdown::Off, 300.0));
        all.press(0.0);
        assert_eq!(all.left(60.0), 240.0);
        all.press(60.0);
        assert_eq!(all.left(900.0), 240.0);
    }

    #[test]
    fn times_are_told_as_on_a_clock() {
        assert_eq!(
            [clock_text(0.2), clock_text(65.0), clock_text(4800.0), clock_text(0.0)],
            ["0:01", "1:05", "1:20:00", "0:00"]
        );
    }

    #[test]
    fn clocks_go_on_after_the_dock_was_closed() {
        let mut clocks = Clocks { timer: Countdown::start(300.0, 1000.0), off: Some(9000.0), ..Clocks::default() };
        clocks.pomodoro.press(1000.0);
        clocks.pomodoro.press(1060.0);
        clocks.pomodoro.done = 2;
        clocks.stopwatch.press(1000.0);
        clocks.stopwatch.lap(1010.5);
        let back = Clocks::read(&clocks.write());
        assert_eq!(back, clocks);
        assert_eq!((back.timer.left(1100.0), back.stopwatch.time(1100.0)), (Some(200.0), 100.0));
        for broken in ["", "7", "{\"timer\":{\"ends\":-3,\"all\":1},\"rounds\":-1,\"off\":\"x\"}"] {
            assert_eq!(Clocks::read(broken), Clocks::default(), "{broken}");
        }
        assert_eq!(Clocks::read("{\"rounds\":999}").pomodoro.done, ROUNDS);
    }
}
