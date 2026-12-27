//! Days, months and the Vietnamese lunar calendar.

use std::f64::consts::PI;

/// Rows of a month in a calendar. Every month has room in six.
pub const WEEKS: usize = 6;

/// A month of a year; `month` is 1 to 12.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Month {
    pub year: i32,
    pub month: u8,
}

impl Month {
    pub fn next(self) -> Self {
        self.moved(1)
    }

    pub fn before(self) -> Self {
        self.moved(-1)
    }

    fn moved(self, by: i32) -> Self {
        let months = self.year * 12 + i32::from(self.month) - 1 + by;
        Self { year: months.div_euclid(12), month: months.rem_euclid(12) as u8 + 1 }
    }

    fn first(self) -> i64 {
        day_number(self.year, self.month, 1)
    }

    /// How many days it has.
    pub fn length(self) -> u8 {
        (self.next().first() - self.first()) as u8
    }

    /// Six weeks of seven days that begin on Monday, `None` where another month is.
    pub fn days(self) -> [Option<u8>; WEEKS * 7] {
        let empty = usize::from(weekday(self.year, self.month, 1) + 6) % 7;
        std::array::from_fn(|n| Some((n + 1).checked_sub(empty)? as u8).filter(|day| (1..=self.length()).contains(day)))
    }
}

/// Days since 1 January 1970.
pub fn day_number(year: i32, month: u8, day: u8) -> i64 {
    // Years that begin in March have their odd day at the end.
    let year = i64::from(year) - i64::from(month <= 2);
    let (era, month) = (year.div_euclid(400), (i64::from(month) + 9) % 12);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * month + 2) / 5 + i64::from(day) - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// 0 is Sunday.
pub fn weekday(year: i32, month: u8, day: u8) -> u8 {
    // The first day of 1970 was a Thursday.
    (day_number(year, month, day) + 4).rem_euclid(7) as u8
}

/// The year, the month and the day.
pub fn date_of(number: i64) -> (i32, u8, u8) {
    let days = number + 719_468;
    let (era, of_era) = (days.div_euclid(146_097), days.rem_euclid(146_097));
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    ((year + era * 400 + i64::from(month <= 2)) as i32, month as u8, day as u8)
}

/// Hours Hanoi is ahead of Greenwich.
const ZONE: f64 = 7.0;
/// Days from one new moon to the next, and the new moon they are counted from.
const MOON: f64 = 29.530_588_853;
const FIRST: f64 = 2_415_021.076_998_695;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lunar {
    pub day: u8,
    pub month: u8,
    pub year: i32,
    /// Whether it is the second month of this number.
    pub leap: bool,
}

/// The Julian number of a day.
fn julian(day: u8, month: u8, year: i32) -> i32 {
    day_number(year, month, day) as i32 + 2_440_588
}

/// The day of the `k`th new moon since 1900.
fn new_moon(k: i32) -> i32 {
    let k = f64::from(k);
    let t = k / 1236.85;
    let (t2, t3, rad) = (t * t, t * t * t, PI / 180.0);
    let mean = 2_415_020.759_33 + 29.530_588_68 * k + 0.000_117_8 * t2 - 0.000_000_155 * t3
        + 0.000_33 * ((166.56 + 132.87 * t - 0.009_173 * t2) * rad).sin();
    let sun = (359.2242 + 29.105_356_08 * k - 0.000_033_3 * t2 - 0.000_003_47 * t3) * rad;
    let moon = (306.0253 + 385.816_918_06 * k + 0.010_730_6 * t2 + 0.000_012_36 * t3) * rad;
    let node = (21.2964 + 390.670_506_46 * k - 0.001_652_8 * t2 - 0.000_002_39 * t3) * rad;
    let shift = (0.1734 - 0.000_393 * t) * sun.sin() + 0.0021 * (2.0 * sun).sin() - 0.4068 * moon.sin()
        + 0.0161 * (2.0 * moon).sin()
        - 0.0004 * (3.0 * moon).sin()
        + 0.0104 * (2.0 * node).sin()
        - 0.0051 * (sun + moon).sin()
        - 0.0074 * (sun - moon).sin()
        + 0.0004 * (2.0 * node + sun).sin()
        - 0.0004 * (2.0 * node - sun).sin()
        - 0.0006 * (2.0 * node + moon).sin()
        + 0.0010 * (2.0 * node - moon).sin()
        + 0.0005 * (2.0 * moon + sun).sin();
    let clock = if t < -11.0 {
        0.001 + 0.000_839 * t + 0.000_226_1 * t2 - 0.000_008_45 * t3 - 0.000_000_081 * t * t3
    } else {
        -0.000_278 + 0.000_265 * t + 0.000_262 * t2
    };
    (mean + shift - clock + 0.5 + ZONE / 24.0).floor() as i32
}

/// Which twelfth of its way around the year the sun is in when this day begins.
fn sun(day: i32) -> i32 {
    let t = (f64::from(day) - 2_451_545.5 - ZONE / 24.0) / 36525.0;
    let (t2, rad) = (t * t, PI / 180.0);
    let around = (357.52910 + 35999.05030 * t - 0.000_155_9 * t2 - 0.000_000_48 * t * t2) * rad;
    let mean = 280.46645 + 36000.76983 * t + 0.000_303_2 * t2;
    let ahead = (1.914_600 - 0.004_817 * t - 0.000_014 * t2) * around.sin()
        + (0.019_993 - 0.000_101 * t) * (2.0 * around).sin()
        + 0.000_290 * (3.0 * around).sin();
    ((mean + ahead).rem_euclid(360.0) / 30.0).floor() as i32
}

/// The first day of the eleventh month of a year.
fn eleventh(year: i32) -> i32 {
    let k = (f64::from(julian(31, 12, year) - 2_415_021) / MOON).floor() as i32;
    let moon = new_moon(k);
    if sun(moon) >= 9 { new_moon(k - 1) } else { moon }
}

/// How many months after the eleventh the leap month comes: the first one in which the
/// sun does not enter another twelfth.
fn leap_after(eleventh: i32) -> i32 {
    let k = ((f64::from(eleventh) - FIRST) / MOON + 0.5).floor() as i32;
    let mut last = sun(new_moon(k + 1));
    for i in 2..15 {
        let now = sun(new_moon(k + i));
        if now == last {
            return i - 1;
        }
        last = now;
    }
    0
}

/// After Hồ Ngọc Đức's method: months begin on the day of the new moon in Hanoi, and the
/// winter solstice always lies in the eleventh.
pub fn lunar(day: u8, month: u8, year: i32) -> Lunar {
    let today = julian(day, month, year);
    let k = ((f64::from(today) - FIRST) / MOON).floor() as i32;
    let start = Some(new_moon(k + 1)).filter(|start| *start <= today).unwrap_or_else(|| new_moon(k));
    // The year from one eleventh month to the next that this one is in.
    let year = if eleventh(year) >= start { year } else { year + 1 };
    let (from, to) = (eleventh(year - 1), eleventh(year));
    let since = (start - from) / 29;
    let leap_at = if to - from > 365 { leap_after(from) } else { i32::MAX };
    let number = (since + 10 - i32::from(since >= leap_at)) % 12 + 1;
    let year = year - i32::from(number >= 11 && since < 4);
    Lunar { day: (today - start + 1) as u8, month: number as u8, year, leap: since == leap_at }
}

/// The name of a year, such as "Bính Ngọ".
pub fn year_name(year: i32) -> String {
    const STEMS: [&str; 10] = ["Giáp", "Ất", "Bính", "Đinh", "Mậu", "Kỷ", "Canh", "Tân", "Nhâm", "Quý"];
    const BRANCHES: [&str; 12] = ["Tý", "Sửu", "Dần", "Mão", "Thìn", "Tỵ", "Ngọ", "Mùi", "Thân", "Dậu", "Tuất", "Hợi"];
    let at = |n: usize| (year - 4).rem_euclid(n as i32) as usize;
    format!("{} {}", STEMS[at(10)], BRANCHES[at(12)])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn days_are_counted_both_ways() {
        assert_eq!([day_number(1970, 1, 1), day_number(2000, 3, 1), day_number(2026, 12, 25)], [0, 11_017, 20_812]);
        for number in (-200_000..200_000).step_by(37) {
            let (year, month, day) = date_of(number);
            assert_eq!(day_number(year, month, day), number);
        }
    }

    fn month(year: i32, month: u8) -> Month {
        Month { year, month }
    }

    #[test]
    fn december_2026_starts_on_tuesday() {
        let days = month(2026, 12).days();
        assert_eq!(days[..3], [None, Some(1), Some(2)]);
        assert_eq!((days[31], days[32], days[41]), (Some(31), None, None));
    }

    #[test]
    fn february_in_a_leap_year() {
        assert_eq!([2024, 2026, 1900, 2000].map(|year| month(year, 2).length()), [29, 28, 28, 29]);
        // The first of February 2027 is a Monday, and a month of 28 days fills four weeks.
        let days = month(2027, 2).days();
        assert_eq!((days[0], days[27], days[28]), (Some(1), Some(28), None));
    }

    #[test]
    fn a_month_of_31_days_that_starts_on_sunday_has_room() {
        let days = month(2026, 3).days();
        assert_eq!((days[5], days[6], days[36], days[37]), (None, Some(1), Some(31), None));
    }

    #[test]
    fn the_year_turns() {
        assert_eq!((month(2026, 12).next(), month(2026, 1).before()), (month(2027, 1), month(2025, 12)));
        assert_eq!(month(2026, 5).next().before(), month(2026, 5));
    }

    fn is(date: (u8, u8, i32), day: u8, month: u8, year: i32, leap: bool) {
        assert_eq!(lunar(date.0, date.1, date.2), Lunar { day, month, year, leap }, "{date:?}");
    }

    #[test]
    fn tet_is_on_the_right_day() {
        // 1985 and 2007 differ from the Chinese calendar.
        let days = [
            (21, 1, 1985),
            (5, 2, 2000),
            (17, 2, 2007),
            (12, 2, 2021),
            (1, 2, 2022),
            (22, 1, 2023),
            (10, 2, 2024),
            (29, 1, 2025),
            (17, 2, 2026),
            (6, 2, 2027),
            (26, 1, 2028),
            (13, 2, 2029),
            (2, 2, 2030),
        ];
        for date in days {
            is(date, 1, 1, date.2, false);
        }
        is((16, 2, 2026), 29, 12, 2025, false);
    }

    #[test]
    fn leap_months_are_known() {
        is((22, 3, 2023), 1, 2, 2023, true);
        is((25, 7, 2025), 1, 6, 2025, true);
        is((24, 7, 2025), 30, 6, 2025, false);
        is((23, 8, 2025), 1, 7, 2025, false);
    }

    #[test]
    fn other_days_are_right() {
        is((25, 9, 2026), 15, 8, 2026, false);
        is((24, 12, 2026), 16, 11, 2026, false);
        assert_eq!((year_name(2026), year_name(2024)), ("Bính Ngọ".into(), "Giáp Thìn".into()));
    }

    #[test]
    fn one_day_follows_the_other_for_a_century() {
        let mut last = lunar(31, 12, 1949);
        let mut month = Month { year: 1950, month: 1 };
        while month.year < 2051 {
            for day in 1..=month.length() {
                let now = lunar(day, month.month, month.year);
                let next =
                    now.day == last.day + 1 && (now.month, now.leap, now.year) == (last.month, last.leap, last.year);
                let turns = now.day == 1 && (29..=30).contains(&last.day);
                assert!(next || turns, "{day} {month:?}: {last:?} {now:?}");
                if turns && now.month != last.month {
                    let year = last.year + i32::from(last.month == 12);
                    assert_eq!((now.month, now.year, now.leap), (last.month % 12 + 1, year, false), "{day} {month:?}");
                }
                last = now;
            }
            month = month.next();
        }
    }
}
