//! Reads days and times the way people write them down.

use crate::{
    clock::{MONTHS, day_at},
    dates::{date_of, day_number, weekday},
    speech::english,
};

const MORNING: i64 = 8 * 3600;
const DAY: i64 = 86_400;

/// "6/2/2027", "6-2-27" or "6/2", which means the next one.
fn date(word: &str, today: i64) -> Option<i64> {
    let parts: Vec<&str> = word.split(['/', '-', '.']).collect();
    let number = |n: usize| parts.get(n)?.parse::<i32>().ok().filter(|n| *n > 0);
    if !(2..=3).contains(&parts.len()) || parts.iter().any(|part| part.is_empty() || part.len() > 4) {
        return None;
    }
    let (first, second) = (u8::try_from(number(0)?).ok()?, u8::try_from(number(1)?).ok()?);
    let year = if parts.len() == 3 { Some(number(2)?) } else { None };
    // shortcut: all who read English put the month first, unless there is no such month; ask
    // Windows for the order if that is wrong for many. What is kept shows the month by its name.
    let turned = english().then(|| day_in(second, first, year, today)).flatten();
    turned.or_else(|| day_in(first, second, year, today))
}

/// Without a year it is the next one.
fn day_in(day: u8, month: u8, year: Option<i32>, today: i64) -> Option<i64> {
    let there = |year: i32| {
        let found = day_number(year, month, day);
        ((1..=12).contains(&month) && date_of(found) == (year, month, day)).then_some(found)
    };
    if let Some(year) = year {
        return there(if year < 100 { 2000 + year } else { year });
    }
    // The 29th of February may be years away.
    let now = date_of(today).0;
    (now..now + 9).filter_map(there).find(|found| *found >= today)
}

/// A name and a day, in either order: "Tết 6/2/2027".
pub fn named_day(text: &str, today: i64) -> Option<(String, i64)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    if english() {
        let low: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
        let found = (0..low.len()).find_map(|at| Some((at, written_day(&low[at..], today)?)));
        if let Some((at, (day, took))) = found {
            let name = [&words[..at], &words[at + took..]].concat();
            return (!name.is_empty()).then(|| (name.join(" "), day));
        }
    }
    let (at, day) = words.iter().enumerate().rev().find_map(|(at, word)| Some((at, date(word, today)?)))?;
    let name: Vec<&str> = words.iter().enumerate().filter(|(n, _)| *n != at).map(|(_, word)| *word).collect();
    (!name.is_empty()).then(|| (name.join(" "), day))
}

/// Something to be reminded of, and when, in seconds since 1970. `east` is how many seconds
/// the clock on the wall is ahead of Greenwich.
///
/// "14:30 họp", "họp 9h", "8h tối gọi mẹ", "30p uống nước", "mai 8h gọi mẹ", "6/2 9:00 chúc Tết",
/// and in English "3pm meeting", "in 10 minutes tea", "call mom tomorrow at 8:30 am".
pub fn reminder(text: &str, now: f64, east: i64) -> Option<(String, f64)> {
    if english() { remind_english(text, None, now, east) } else { remind(text, None, now, east) }
}

/// Like `reminder`, for a day that was chosen: at eight if no time is said.
pub fn reminder_on(day: i64, text: &str, now: f64, east: i64) -> Option<(String, f64)> {
    if english() { remind_english(text, Some(day), now, east) } else { remind(text, Some(day), now, east) }
}

fn remind(text: &str, chosen: Option<i64>, now: f64, east: i64) -> Option<(String, f64)> {
    let today = day_at(now, east);
    let words: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|word| word.to_lowercase()).collect();
    let word_at = |n: usize| low.get(n).map_or("", String::as_str);
    let (mut at, mut after, mut day, mut left) = (None, None, None, Vec::new());
    // The part of the day: of the word just before, or of "tối nay".
    let (mut before, mut part) = ("", "");
    let mut n = 0;
    while n < words.len() {
        let (word, next) = (word_at(n), word_at(n + 1));
        let is_time = at.is_none() && after.is_none();
        n += 1;
        if let Some((seconds, both)) = is_time.then(|| span(word, next)).flatten() {
            after = Some(seconds);
            n += usize::from(both);
            n += usize::from(word_at(n) == "nữa");
        } else if let Some(found) = is_time.then(|| time(word)).flatten() {
            if next == "nữa" {
                after = Some(found);
                n += 1;
                continue;
            }
            // "8h tối" is said more often than "20h".
            let said = [next, part, before].into_iter().find(|word| is_part(word));
            at = Some(on_the_clock(found, said.unwrap_or_default()));
            n += usize::from(is_part(next));
            if is_part(next) && day.is_none() && word_at(n) == "nay" {
                day = Some(today);
                n += 1;
            }
        } else if day.is_none() && (is_part(word) || matches!(word, "hôm" | "ngày")) && matches!(next, "nay" | "mai")
        {
            day = Some(today + i64::from(next == "mai"));
            part = word;
            n += 1;
        } else if day.is_none()
            && word == "mai"
            && (words[n - 1] == word || n == 1)
            && (at.is_some() || time(next).is_some())
        {
            day = Some(today + 1);
        } else if let Some(found) = (day.is_none() && is_day(word)).then(|| date(word, today)).flatten() {
            day = Some(found);
        } else {
            before = word;
            left.push(words[n - 1]);
        }
    }
    due(left.join(" "), Told { at, after, day }, chosen, now, east)
}

/// What was said of the time: the second of the day, how many seconds from now, and the day.
#[derive(Clone, Copy, Default)]
struct Told {
    at: Option<i64>,
    after: Option<i64>,
    day: Option<i64>,
}

fn due(what: String, told: Told, chosen: Option<i64>, now: f64, east: i64) -> Option<(String, f64)> {
    if what.is_empty() {
        return None;
    }
    if let Some(seconds) = told.after {
        return Some((what, now + seconds as f64));
    }
    let (today, at) = (day_at(now, east), told.at.or(chosen.map(|_| MORNING))?);
    let second = now as i64 + east - today * DAY;
    // One that has passed today means tomorrow.
    let day = told.day.or(chosen).unwrap_or(today + i64::from(at <= second));
    Some((what, (day * DAY + at - east) as f64)).filter(|(_, at)| *at > now)
}

fn remind_english(text: &str, chosen: Option<i64>, now: f64, east: i64) -> Option<(String, f64)> {
    let words: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|word| word.trim_end_matches(',').to_lowercase()).collect();
    let today = day_at(now, east);
    let (mut told, mut left) = english_parts(&words, &low, today, false);
    if (told.at, told.after) == (None, None) {
        // "tea 10 minutes": nothing else in it is a time.
        (told, left) = english_parts(&words, &low, today, true);
    }
    due(left.join(" "), told, chosen, now, east)
}

/// Parts the words that tell the time from the others. `bare`: whether "10 minutes" is enough to
/// mean in ten minutes.
fn english_parts<'a>(words: &[&'a str], low: &[String], today: i64, bare: bool) -> (Told, Vec<&'a str>) {
    let word_at = |n: usize| low.get(n).map_or("", String::as_str);
    let (mut told, mut left) = (Told::default(), Vec::new());
    // The part of the day, and a time that may still be in either half of it.
    let (mut part, mut open) = ("", false);
    let mut n = 0;
    while n < words.len() {
        // A small word belongs to the time that comes after it.
        let small = match (word_at(n), word_at(n + 1)) {
            ("in", "the") => 2,
            ("in" | "at" | "on" | "by" | "this" | "next", _) => 1,
            _ => 0,
        };
        let (at, rest) = (n + small, low.get(n + small..).unwrap_or_default());
        let word = word_at(at);
        let is_time = told.at.is_none() && told.after.is_none();
        let from_now = |took: usize| match (word_at(at + took), word_at(at + took + 1)) {
            ("from", "now") => 2,
            ("later", _) => 1,
            _ => 0,
        };
        if let Some((seconds, took)) = is_time.then(|| english_span(rest)).flatten()
            && (word_at(n) == "in" || from_now(took) > 0 || bare)
        {
            told.after = Some(seconds);
            n = at + took + from_now(took);
        } else if let Some((second, took, sure)) = is_time.then(|| english_time(rest, word_at(n) == "at")).flatten() {
            (told.at, open) = (Some(second), !sure);
            n = at + took;
        } else if matches!(word, "morning" | "afternoon" | "evening" | "night")
            && (small > 0
                || word_at(at.wrapping_sub(1)) == "tomorrow"
                || at > 0 && told.at.is_some() && left.is_empty())
        {
            part = word;
            if word_at(n) == "this" && told.day.is_none() {
                told.day = Some(today);
            }
            n = at + 1;
        } else if told.day.is_none() && matches!(word, "today" | "tonight" | "tomorrow") {
            told.day = Some(today + i64::from(word == "tomorrow"));
            part = if word == "tonight" { "night" } else { part };
            n = at + 1;
        } else if let Some((day, took)) = told.day.is_none().then(|| written_day(rest, today)).flatten() {
            told.day = Some(day);
            n = at + took;
        } else if let Some(day) = told.day.is_none().then(|| named_weekday(word, today)).flatten() {
            told.day = Some(day);
            n = at + 1;
        } else if let Some(day) = (told.day.is_none() && is_day(word)).then(|| date(word, today)).flatten() {
            told.day = Some(day);
            n = at + 1;
        } else {
            left.push(words[n]);
            n += 1;
        }
    }
    if let (Some(at), true) = (told.at, open) {
        let hour = at / 3600;
        let later = match part {
            "morning" => false,
            "afternoon" => (1..12).contains(&hour),
            "evening" | "night" => (4..12).contains(&hour),
            // "at 3" is said of the afternoon.
            _ => (1..7).contains(&hour) && at % 3600 == 0,
        };
        told.at = Some(at + if later { 12 * 3600 } else { 0 });
    }
    (told, left)
}

/// The next day of this name; that of today is a week from now.
fn named_weekday(word: &str, today: i64) -> Option<i64> {
    const NAMES: [&str; 7] = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
    let wanted = NAMES.iter().position(|name| *name == word)? as i64;
    let (year, month, day) = date_of(today);
    Some(today + (wanted - i64::from(weekday(year, month, day)) + 6).rem_euclid(7) + 1)
}

/// "jan 3", "january 3rd, 2027" or "3 jan 2027", and how many words that took.
fn written_day(words: &[String], today: i64) -> Option<(i64, usize)> {
    let word = |n: usize| words.get(n).map_or("", |word| word.trim_end_matches([',', '.']));
    let month = |word: &str| {
        let fits = |name: &&str| {
            word.len() >= 3 && name.to_lowercase().starts_with(word) || word == "sept" && *name == "September"
        };
        MONTHS.iter().position(fits).map(|at| at as u8 + 1)
    };
    let day = |word: &str| {
        let bare = ["st", "nd", "rd", "th"].iter().find_map(|end| word.strip_suffix(end)).unwrap_or(word);
        bare.parse::<u8>().ok().filter(|day| (1..=31).contains(day))
    };
    let (month, day) = match (month(word(0)), day(word(0))) {
        (Some(month), _) => (month, day(word(1))?),
        (_, Some(day)) => (month(word(1))?, day),
        _ => return None,
    };
    let year = word(2).parse::<i32>().ok().filter(|year| (1900..2200).contains(year));
    Some((day_in(day, month, year, today)?, 2 + usize::from(year.is_some())))
}

/// "10 min", "10min", "2 hours", "an hour", "half an hour": how many seconds, and how many words.
fn english_span(words: &[String]) -> Option<(i64, usize)> {
    let word = |n: usize| words.get(n).map_or("", String::as_str);
    if (word(0), word(1), word(2)) == ("half", "an", "hour") {
        return Some((1800, 3));
    }
    let digits = word(0).chars().take_while(char::is_ascii_digit).count();
    let (count, unit, took) = match (word(0), digits) {
        ("a" | "an", _) => (1, word(1), 2),
        (first, 1..) if digits < first.len() => (first[..digits].parse().ok()?, &first[digits..], 1),
        (first, 1..) => (first.parse().ok()?, word(1), 2),
        _ => return None,
    };
    let unit = match unit {
        "m" | "min" | "mins" | "minute" | "minutes" => 60,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3600,
        _ => return None,
    };
    (1..=1000).contains(&count).then_some((count * unit, took))
}

/// "3pm", "3:30 pm", "15:00", "noon" or, after "at", only "3": the second of the day, how many
/// words that took, and whether it can be in no other half of the day.
fn english_time(words: &[String], after_at: bool) -> Option<(i64, usize, bool)> {
    let word = |n: usize| words.get(n).map_or("", String::as_str);
    match word(0) {
        "noon" => return Some((12 * 3600, 1, true)),
        "midnight" => return Some((0, 1, true)),
        _ => {}
    }
    let half = |word: &str| match word {
        "am" | "a.m." => Some(0),
        "pm" | "p.m." => Some(12),
        _ => None,
    };
    let digits = word(0).find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(word(0).len());
    let (number, end) = word(0).split_at(digits);
    let (hour, minute) = number.split_once(':').unwrap_or((number, "00"));
    let (hour, minutes): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
    if minute.len() != 2 || minutes > 59 {
        return None;
    }
    let took = 1 + usize::from(end.is_empty() && half(word(1)).is_some());
    if let Some(later) = half(if took == 2 { word(1) } else { end }) {
        return (1..=12).contains(&hour).then_some((((hour % 12 + later) * 60 + minutes) * 60, took, true));
    }
    let said = end.is_empty() && hour < 24 && (number.contains(':') || after_at);
    said.then_some(((hour * 60 + minutes) * 60, 1, hour == 0 || hour > 12))
}

/// Whether a word is a day also between others: "1.5 kg" and "2-3 quả" are none.
fn is_day(word: &str) -> bool {
    word.contains('/') || word.matches(['-', '.']).count() == 2
}

/// Whether it says which part of the day a time is in.
fn is_part(word: &str) -> bool {
    matches!(word, "sáng" | "trưa" | "chiều" | "tối" | "đêm" | "khuya")
}

/// The second of the day of a time that was said with a part of the day.
fn on_the_clock(second: i64, part: &str) -> i64 {
    const HALF: i64 = 12 * 3600;
    let hours = match part {
        "trưa" => 1..4,
        "chiều" => 1..12,
        // Twelve at night is where the next day begins.
        "tối" => 5..13,
        "đêm" | "khuya" => 9..13,
        _ => 0..0,
    };
    if hours.contains(&(second / 3600)) { second + HALF } else { second }
}

/// "30p", "30 phút", "2 tiếng": how many seconds from now, and whether it took both words.
fn span(word: &str, next: &str) -> Option<(i64, bool)> {
    let digits = word.chars().take_while(char::is_ascii_digit).count();
    let number: i64 = word[..digits].parse().ok().filter(|n| (1..=1000).contains(n))?;
    let (unit, both) = if digits < word.len() { (&word[digits..], false) } else { (next, true) };
    let unit = match unit {
        "p" | "ph" | "phút" | "phut" | "'" => 60,
        "tiếng" | "tieng" => 3600,
        _ => return None,
    };
    Some((number * unit, both))
}

/// "14:30", "14h30", "9h", "9g": the second of the day.
fn time(word: &str) -> Option<i64> {
    let (hour, minute) = word.split_once([':', 'h', 'g'])?;
    let hour: i64 = hour.parse().ok().filter(|h| (0..24).contains(h))?;
    let minute = match minute {
        "" if !word.ends_with(':') => 0,
        two if two.len() == 2 => two.parse().ok().filter(|m| (0..60).contains(m))?,
        _ => return None,
    };
    Some((hour * 60 + minute) * 60)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::when_text;

    #[test]
    fn a_day_has_a_name() {
        let today = day_number(2026, 12, 25);
        let day = |text: &str| named_day(text, today).map(|(name, day)| (name, date_of(day)));
        assert_eq!(day("Tết 6/2/2027"), Some(("Tết".into(), (2027, 2, 6))));
        assert_eq!(day("6-2-27 Tết Nguyên đán"), Some(("Tết Nguyên đán".into(), (2027, 2, 6))));
        assert_eq!(day("sinh nhật mẹ 3/1"), Some(("sinh nhật mẹ".into(), (2027, 1, 3))), "the next one");
        assert_eq!(day("Giáng sinh 25/12"), Some(("Giáng sinh".into(), (2026, 12, 25))));
        assert_eq!(day("ngày nhuận 29/2"), Some(("ngày nhuận".into(), (2028, 2, 29))));
        for wrong in ["", "Tết", "6/2/2027", "x 31/2/2027", "x 5/13", "x 1/2/3/4", "x 0/1", "x 99999/1"] {
            assert_eq!(day(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_time_is_told_as_short_as_it_can_be() {
        const EAST: i64 = 7 * 3600;
        let now = (day_number(2026, 12, 25) * 86_400 + 6 * 3600) as f64;
        let told =
            [now + 5400.0, now + 86_400.0, now + 3.0 * 86_400.0, now - 86_400.0].map(|at| when_text(at, now, EAST));
        assert_eq!(told, ["14:30", "mai 13:00", "28/12 13:00", "24/12 13:00"]);
        // Midnight comes earlier in the east.
        assert_eq!(day_at(now + 11.0 * 3600.0, EAST) - day_at(now, 0), 1);
    }

    #[test]
    fn eight_in_the_evening_is_not_eight_in_the_morning() {
        const EAST: i64 = 7 * 3600;
        // 13:00 on the 25th of December in Vietnam.
        let now = (day_number(2026, 12, 25) * 86_400 + 6 * 3600) as f64;
        let read = |text: &str| {
            let (what, at) = reminder(text, now, EAST)?;
            let here = at as i64 + EAST;
            Some((what, date_of(here.div_euclid(86_400)).2, here.rem_euclid(86_400) / 60))
        };
        let is = |what: &str, day, hour: i64, minute| Some((what.to_string(), day, hour * 60 + minute));
        assert_eq!(read("8h tối gọi mẹ"), is("gọi mẹ", 25, 20, 0));
        assert_eq!(read("họp 3h30 chiều"), is("họp", 25, 15, 30));
        assert_eq!(read("mai 7h sáng tập thể dục"), is("tập thể dục", 26, 7, 0));
        assert_eq!(read("8h tối mai xem phim"), is("xem phim", 26, 20, 0));
        assert_eq!(read("tối nay 8h xem phim"), is("xem phim", 25, 20, 0));
        assert_eq!(read("sáng mai 8h họp"), is("họp", 26, 8, 0));
        assert_eq!(read("tối nay nhớ 8h30 xem phim"), is("nhớ xem phim", 25, 20, 30));
        assert_eq!(read("hôm nay 18h đá bóng"), is("đá bóng", 25, 18, 0));
        assert_eq!(read("1h trưa mai ăn cơm"), is("ăn cơm", 26, 13, 0));
        assert_eq!(read("11h đêm tắt đèn"), is("tắt đèn", 25, 23, 0));
        assert_eq!(read("12h đêm tắt máy"), is("tắt máy", 26, 0, 0));
        assert_eq!(read("20h tối gọi mẹ"), is("gọi mẹ", 25, 20, 0), "said twice");
        assert_eq!(read("ăn tối 7h"), is("ăn tối", 25, 19, 0));
        assert_eq!(read("đi đón 2h nữa"), is("đi đón", 25, 15, 0));
        assert_eq!(read("sáng nay 8h họp"), None, "that has passed");
        assert_eq!(read("dọn phòng tối 18h"), is("dọn phòng tối", 25, 18, 0));
    }

    #[test]
    fn a_reminder_is_read_as_it_is_said() {
        const EAST: i64 = 7 * 3600;
        // 13:00 on the 25th of December in Vietnam.
        let now = (day_number(2026, 12, 25) * 86_400 + 6 * 3600) as f64;
        let read = |text: &str| {
            let (what, at) = reminder(text, now, EAST)?;
            let here = at as i64 + EAST;
            Some((what, date_of(here.div_euclid(86_400)).2, here.rem_euclid(86_400) / 60))
        };
        let is = |what: &str, day, hour: i64, minute| Some((what.to_string(), day, hour * 60 + minute));
        assert_eq!(read("14:30 họp"), is("họp", 25, 14, 30));
        assert_eq!(read("họp nhóm 9h"), is("họp nhóm", 26, 9, 0), "nine has passed");
        assert_eq!(read("14h05 gọi thợ"), is("gọi thợ", 25, 14, 5));
        assert_eq!(read("30p uống nước"), is("uống nước", 25, 13, 30));
        assert_eq!(read("tắt bếp 5 phút"), is("tắt bếp", 25, 13, 5));
        assert_eq!(read("2 tiếng nữa đi đón"), is("đi đón", 25, 15, 0));
        assert_eq!(read("mai 20h gọi mẹ"), is("gọi mẹ", 26, 20, 0));
        assert_eq!(read("28/12 9:00 nộp bài"), is("nộp bài", 28, 9, 0));
        assert_eq!(read("mua 2 vé 18h"), is("mua 2 vé", 25, 18, 0));
        assert_eq!(read("mua 1.5 kg đường 18h"), is("mua 1.5 kg đường", 25, 18, 0), "no day");
        assert_eq!(read("mua 2-3 quả cam 18h"), is("mua 2-3 quả cam", 25, 18, 0));
        assert_eq!(read("gọi Mai 20h"), is("gọi Mai", 25, 20, 0), "that is somebody");
        for wrong in ["họp", "14:30", "25h họp", "14:7 họp", "1/2/2020 9h họp", ""] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
