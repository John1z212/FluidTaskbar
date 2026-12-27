//! What Windows says about itself: the time, the battery, whether anything should move.

use std::time::SystemTime;

use dock_core::{clock::Now, dates::day_number};
use windows::{
    Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::{
            Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS},
            SystemInformation::{GetLocalTime, GetSystemTime},
            Time::*,
        },
        UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW},
    },
    core::BOOL,
};

pub fn now() -> Now {
    // SAFETY: Only reads the clock.
    of(&unsafe { GetLocalTime() })
}

fn of(t: &SYSTEMTIME) -> Now {
    Now {
        year: i32::from(t.wYear),
        month: t.wMonth as u8,
        day: t.wDay as u8,
        weekday: t.wDayOfWeek as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
    }
}

/// What the clock on the wall said at a moment.
pub fn local(at: SystemTime) -> Now {
    // Windows counts from 1601, in steps of 100 ns.
    const TO_1970: u64 = 116_444_736_000_000_000;
    let since = at.duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let ticks = since.as_nanos() as u64 / 100 + TO_1970;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    let (mut utc, mut local) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: Reads and fills what is given. A time neither knows stays at zero.
    unsafe {
        let _ = FileTimeToSystemTime(&file, &mut utc);
        let _ = SystemTimeToTzSpecificLocalTime(None, &utc, &mut local);
    }
    of(&local)
}

/// Seconds since 1970.
pub fn unix_now() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0.0, |since| since.as_secs_f64())
}

/// How many seconds the clock on the wall is ahead of Greenwich now.
pub fn east() -> i64 {
    // SAFETY: Only reads the clock.
    let there = unsafe { GetSystemTime() };
    let mut here = SYSTEMTIME::default();
    // SAFETY: Whole structures.
    let known = unsafe { SystemTimeToTzSpecificLocalTime(None, &there, &mut here) };
    known.map_or(0, |()| seconds(&here) - seconds(&there))
}

/// How many seconds the clocks of each of these zones are ahead of Greenwich now. Zero for
/// one that Windows does not know.
pub fn ahead(zones: &[String]) -> Vec<i64> {
    let (mut found, mut zone, mut n) = (vec![0; zones.len()], DYNAMIC_TIME_ZONE_INFORMATION::default(), 0);
    // SAFETY: Only reads the clock.
    let now = unsafe { GetSystemTime() };
    // SAFETY: A valid output. Ends at the first number there is no zone for.
    while unsafe { EnumDynamicTimeZoneInformation(n, &mut zone) } == 0 {
        n += 1;
        let name = String::from_utf16_lossy(zone.TimeZoneKeyName.split(|unit| *unit == 0).next().unwrap_or_default());
        for (at, _) in zones.iter().enumerate().filter(|(_, wanted)| **wanted == name) {
            let mut there = SYSTEMTIME::default();
            // SAFETY: Whole structures.
            if unsafe { SystemTimeToTzSpecificLocalTimeEx(Some(&zone), &now, &mut there) }.is_ok() {
                found[at] = seconds(&there) - seconds(&now);
            }
        }
    }
    found
}

fn seconds(t: &SYSTEMTIME) -> i64 {
    day_number(i32::from(t.wYear), t.wMonth as u8, t.wDay as u8) * 86_400
        + i64::from(t.wHour) * 3600
        + i64::from(t.wMinute) * 60
        + i64::from(t.wSecond)
}

/// Whether the user turned animations off in Windows.
pub fn calm() -> bool {
    let mut animated = BOOL(1);
    let into = Some((&raw mut animated).cast());
    // SAFETY: `animated` is what this question fills.
    let known = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, into, Default::default()) };
    known.is_ok() && !animated.as_bool()
}

/// Whether the computer runs on its battery now.
pub fn on_battery() -> bool {
    let mut status = SYSTEM_POWER_STATUS::default();
    // SAFETY: A valid output.
    unsafe { GetSystemPowerStatus(&mut status) }.is_ok() && status.ACLineStatus == 0
}
