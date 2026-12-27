//! How much Claude Code was used, from the files it writes on this computer. Only counts
//! are kept: nothing of what was said.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use serde_json::{Value, json};

use crate::{
    dates::day_number,
    file::{Object, Reader},
    speech::{figures, say},
    usage::Days,
};

/// Tokens of a day or of a model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Used {
    pub answers: u64,
    /// New to the model.
    pub read: u64,
    /// Known to it from before, which costs a tenth.
    pub again: u64,
    pub wrote: u64,
}

impl Used {
    pub fn add(&mut self, other: Used) {
        self.answers += other.answers;
        self.read += other.read;
        self.again += other.again;
        self.wrote += other.wrote;
    }

    pub fn all(&self) -> u64 {
        self.read + self.again + self.wrote
    }
}

/// One answer of the model.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub id: String,
    /// In seconds since 1970, to the minute.
    pub at: i64,
    pub model: String,
    pub used: Used,
}

/// Reads one line of such a file. `None` if it is no answer.
pub fn read_answer(line: &str) -> Option<Answer> {
    // Most lines are long and tell nothing: this is a hundred times quicker than to read them.
    if !line.contains("\"usage\"") || !line.contains("\"assistant\"") {
        return None;
    }
    let all: Value = serde_json::from_str(line).ok()?;
    if all.get("type")?.as_str()? != "assistant" {
        return None;
    }
    let message = all.get("message")?;
    let usage = message.get("usage")?;
    let count = |key: &str| usage.get(key).and_then(Value::as_u64).unwrap_or(0);
    let model = message.get("model")?.as_str()?;
    // Those the program wrote itself.
    if model.starts_with('<') {
        return None;
    }
    Some(Answer {
        id: message.get("id")?.as_str()?.into(),
        at: time_of(all.get("timestamp")?.as_str()?)?,
        model: model.into(),
        used: Used {
            answers: 1,
            read: count("input_tokens") + count("cache_creation_input_tokens"),
            again: count("cache_read_input_tokens"),
            wrote: count("output_tokens"),
        },
    })
}

/// When the tokens of five hours or of a week come back, if that is what a line tells: Claude
/// Code writes it down when a limit was reached.
fn read_reset(line: &str) -> Option<(bool, i64)> {
    // In what was said, there would be strokes before these marks.
    if !line.contains("\"rateLimitType\":\"") {
        return None;
    }
    let all: Value = serde_json::from_str(line).ok()?;
    let limits = all.get("quotaLimits")?;
    let week = match limits.get("rateLimitType")?.as_str()? {
        "five_hour" => false,
        "seven_day" => true,
        // Those of a single model.
        _ => return None,
    };
    Some((week, limits.get("resetsAt")?.as_i64()?))
}

/// Seconds since 1970 of a time such as "2026-12-23T17:53:24.238Z", to the minute.
fn time_of(time: &str) -> Option<i64> {
    let number = |range: std::ops::Range<usize>| time.get(range)?.parse::<i64>().ok();
    let (year, month, day) = (number(0..4)?, number(5..7)?, number(8..10)?);
    let seconds = number(11..13)? * 3600 + number(14..16)? * 60;
    let whole = day_number(year as i32, month as u8, day as u8);
    Some(whole * 86_400 + seconds)
}

/// Such as "Opus 5.6" for "claude-opus-5-6".
pub fn model_name(model: &str) -> String {
    let parts: Vec<&str> = model.trim_start_matches("claude-").split('-').collect();
    let (words, numbers): (Vec<&str>, Vec<&str>) =
        parts.into_iter().partition(|part: &&str| part.starts_with(|c: char| !c.is_ascii_digit()));
    // A date at the end says nothing to anybody.
    let version = numbers.into_iter().filter(|n| n.len() < 4).collect::<Vec<_>>().join(".");
    let mut name = words.join(" ");
    if let Some(first) = name.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    format!("{name} {version}").trim().into()
}

/// Such as "1,2 tr" for a million and a bit.
pub fn tokens_text(count: u64) -> String {
    let with = |value: f64, unit: &str| {
        let places = usize::from(value < 10.0);
        figures(format!("{value:.places$}")) + unit
    };
    match count {
        0..1000 => count.to_string(),
        1000..999_500 => with(count as f64 / 1e3, say(" nghìn", "K")),
        999_500..999_500_000 => with(count as f64 / 1e6, say(" triệu", "M")),
        _ => with(count as f64 / 1e9, say(" tỷ", "B")),
    }
}

/// What was read so far, so that only what is new has to be read again.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ledger {
    /// Of each day, by model.
    pub days: Days<Used>,
    /// How far each file was read, and the last answer in it: one is written in several
    /// parts, each with the same count.
    files: BTreeMap<String, (u64, String)>,
    /// The spans of ten minutes with answers in them, of today and yesterday.
    spans: BTreeSet<i64>,
    /// When the tokens came or come back, as Claude Code last wrote it down. 0: it never did.
    reset: i64,
    /// The same for the tokens of a week.
    week: i64,
}

const SPAN: i64 = 600;
/// So long the tokens of one window have to do.
pub const WINDOW: i64 = 5 * 3600;
pub const WEEK: i64 = 7 * 86_400;

/// The next time it is this `hour` of this `day` of the week, 0 for Monday, where clocks are
/// `east` seconds ahead of Greenwich.
pub fn week_at(day: i64, hour: i64, now: i64, east: i64) -> i64 {
    // 1970 began on a Thursday.
    next_week((day - 3) * 86_400 + hour * 3600 - east, now)
}

/// The next time the tokens of a week come back, if they once did `at` that time: it is always
/// the same day and hour.
pub fn next_week(at: i64, now: i64) -> i64 {
    at + ((now - at).div_euclid(WEEK) + 1) * WEEK
}

/// When the tokens come back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reset {
    pub at: i64,
    /// Whether that was written down, and is no guess.
    pub sure: bool,
}

impl Ledger {
    pub fn read(text: &str) -> Self {
        let from = Reader::default();
        let all = from.all(text);
        let map = |key: &str| from.get(&all, key, Value::as_object).cloned().unwrap_or_default();
        let used = |v: &Value| {
            let n = |at: usize| v.get(at).and_then(Value::as_u64);
            Some(Used { answers: n(0)?, read: n(1)?, again: n(2)?, wrote: n(3)? })
        };
        let file = |v: &Value| Some((v.get(0)?.as_u64()?, v.get(1)?.as_str()?.to_string()));
        let files = map("files").into_iter().filter_map(|(name, v)| Some((name, file(&v)?))).collect();
        let spans = from.list(&all, "spans", Value::as_i64).unwrap_or_default().into_iter().collect();
        let [reset, week] = ["reset", "week"].map(|key| from.get(&all, key, Value::as_i64).unwrap_or(0));
        Self { days: Days::read(&map("days"), used), files, spans, reset, week }
    }

    pub fn write(&self) -> String {
        let days = self.days.write(|u| json!([u.answers, u.read, u.again, u.wrote]));
        let files: Object = self.files.iter().map(|(name, (at, last))| (name.clone(), json!([at, last]))).collect();
        let Self { spans, reset, week, .. } = self;
        format!("{}\n", json!({ "days": days, "files": files, "spans": spans, "reset": reset, "week": week }))
    }

    /// How far a file was read.
    pub fn place(&self, file: &str) -> u64 {
        self.files.get(file).map_or(0, |(at, _)| *at)
    }

    /// Takes over the lines of a file from where it was read to; it is read up to `to` now.
    pub fn take<'a>(&mut self, file: &str, lines: impl Iterator<Item = &'a str>, to: u64, east: i64) {
        let (at, last) = self.files.entry(file.into()).or_default();
        for line in lines {
            if let Some((week, at)) = read_reset(line) {
                let known = if week { &mut self.week } else { &mut self.reset };
                *known = at.max(*known);
            }
            let Some(answer) = read_answer(line) else { continue };
            if answer.id != *last {
                self.days.at((answer.at + east).div_euclid(86_400), &answer.model).add(answer.used);
                self.spans.insert(answer.at / SPAN);
                *last = answer.id;
            }
        }
        *at = to;
    }

    /// Forgets old days, and files that are gone.
    pub fn tidy(&mut self, today: i64, files: &[String]) {
        self.days.forget(today);
        self.files.retain(|name, _| files.contains(name));
        self.spans.retain(|span| span * SPAN >= (today - 1) * 86_400);
    }

    /// When the tokens of the window come back that is open now. `None` if none is: the next
    /// question opens one. The use in a browser or on a phone is not known here.
    pub fn resets(&self, now: i64) -> Option<Reset> {
        let mut last = None;
        for at in self.spans.iter().map(|span| span * SPAN).take_while(|at| *at <= now) {
            // The first question opens a window, and the first one after its end the next.
            if last.is_none_or(|Reset { at: end, .. }| at >= end) {
                last = Some(Reset { at: at + WINDOW, sure: false });
            }
            if (self.reset - WINDOW..self.reset).contains(&at) {
                last = Some(Reset { at: self.reset, sure: true });
            }
        }
        last.filter(|reset| reset.at > now)
    }

    /// Whether Claude Code has written down when a week ends.
    pub fn knows_week(&self) -> bool {
        self.week > 0
    }

    /// When the tokens of this week come back. `told`: when they once did, as the user said.
    pub fn week_resets(&self, told: Option<i64>, now: i64) -> Option<i64> {
        let known = self.week.max(told.unwrap_or(0));
        (known > 0).then(|| next_week(known, now))
    }

    pub fn day(&self, day: i64) -> Used {
        let mut all = Used::default();
        self.days.of(day).for_each(|(_, used)| all.add(used));
        all
    }

    /// The models of a day, the busiest first.
    pub fn models(&self, day: i64) -> Vec<(&str, Used)> {
        self.days.sorted(day, |a, b| Reverse(a.all()).cmp(&Reverse(b.all())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(id: &str, time: &str, wrote: u64) -> String {
        let usage = json!({ "input_tokens": 2, "cache_creation_input_tokens": 30, "cache_read_input_tokens": 400, "output_tokens": wrote });
        let message = json!({ "id": id, "model": "claude-opus-5-6", "usage": usage });
        json!({ "type": "assistant", "timestamp": time, "message": message }).to_string()
    }

    #[test]
    fn an_answer_in_parts_counts_once() {
        let mut ledger = Ledger::default();
        let (a, b) = (line("a", "2026-12-23T17:53:24.238Z", 5), line("b", "2026-12-23T16:59:00Z", 7));
        let noise = "{\"type\":\"user\",\"text\":\"\\\"usage\\\" \\\"assistant\\\"\"}";
        ledger.take("f", [a.as_str(), &a, noise, "half a li"].into_iter(), 100, 7 * 3600);
        ledger.take("f", [a.as_str(), &b].into_iter(), 200, 7 * 3600);
        // It was after midnight here when the first was written.
        let today = day_number(2026, 12, 24);
        assert_eq!(ledger.day(today), Used { answers: 1, read: 32, again: 400, wrote: 5 });
        assert_eq!((ledger.day(today - 1).wrote, ledger.place("f"), ledger.place("g")), (7, 200, 0));
        assert_eq!(Ledger::read(&ledger.write()), ledger);
        assert_eq!(ledger.models(today)[0].0, "claude-opus-5-6");
        ledger.tidy(today + 13, &[]);
        assert_eq!((ledger.day(today).answers, ledger.day(today - 1).answers, ledger.place("f")), (1, 0, 0));
    }

    #[test]
    fn the_tokens_come_back_five_hours_after_the_first_question() {
        let mut ledger = Ledger::default();
        let at = |hour: i64, minute: i64| day_number(2026, 12, 23) * 86_400 + hour * 3600 + minute * 60;
        let resets = |ledger: &Ledger, hour, minute| ledger.resets(at(hour, minute)).map(|r| (r.at, r.sure));
        let first = [line("a", "2026-12-23T10:35:24.238Z", 5), line("b", "2026-12-23T14:59:00Z", 7)];
        ledger.take("f", first.iter().map(String::as_str), 100, 0);
        assert_eq!(resets(&ledger, 15, 0), Some((at(15, 30), false)));
        assert_eq!(resets(&ledger, 15, 30), None, "it is over");
        ledger.take("g", [&*line("c", "2026-12-23T15:41:00Z", 7)].into_iter(), 100, 0);
        assert_eq!(resets(&ledger, 16, 0), Some((at(20, 40), false)));
        // It was written down, and what somebody says about it does not count.
        let hit = json!({ "type": "assistant", "error": "rate_limit",
            "quotaLimits": { "status": "rejected", "resetsAt": at(20, 30), "rateLimitType": "five_hour" } });
        let said = json!({ "type": "user", "text": hit.to_string().replace(&at(20, 30).to_string(), "9999999999") });
        let week = json!({ "quotaLimits": { "resetsAt": at(23, 0), "rateLimitType": "seven_day" } });
        let lines = [hit.to_string(), said.to_string(), week.to_string()];
        ledger.take("g", lines.iter().map(String::as_str), 200, 0);
        assert_eq!(resets(&ledger, 16, 0), Some((at(20, 30), true)));
        // The next window begins where that one ended.
        ledger.take("f", [&*line("d", "2026-12-23T20:33:00Z", 7)].into_iter(), 300, 0);
        assert_eq!(resets(&ledger, 21, 0), Some((at(25, 30), false)));
        assert_eq!(Ledger::read(&ledger.write()), ledger);
        ledger.tidy(day_number(2026, 12, 25), &[]);
        assert_eq!(resets(&ledger, 21, 0), None);
    }

    #[test]
    fn the_tokens_of_a_week_come_back_on_the_same_day_and_hour() {
        let (mut ledger, day) = (Ledger::default(), 86_400);
        assert_eq!(ledger.week_resets(None, 5 * day), None);
        assert_eq!(ledger.week_resets(Some(10 * day), 5 * day), Some(10 * day));
        assert_eq!(ledger.week_resets(Some(10 * day), 10 * day), Some(17 * day));
        assert_eq!(ledger.week_resets(Some(10 * day), 30 * day), Some(31 * day));
        // 26/12/2026 is a Saturday, 15:00 in Vietnam; the next Tuesday at 19:00 is the 29th.
        assert_eq!(week_at(1, 19, 1_798_272_000, 7 * 3600), 1_798_545_600);
        assert_eq!(week_at(5, 15, 1_798_272_000, 7 * 3600), 1_798_272_000 + WEEK);
        // What Claude Code wrote down later counts more than what the user said once.
        let hit = json!({ "quotaLimits": { "resetsAt": 40 * day + 60, "rateLimitType": "seven_day" } }).to_string();
        let one = json!({ "quotaLimits": { "resetsAt": 90 * day, "rateLimitType": "seven_day_opus" } }).to_string();
        ledger.take("f", [&*hit, &*one].into_iter(), 9, 0);
        assert_eq!(ledger.week_resets(Some(10 * day), 41 * day), Some(47 * day + 60));
        assert_eq!(ledger.resets(41 * day), None, "that is another limit");
        assert_eq!(Ledger::read(&ledger.write()), ledger);
    }

    #[test]
    fn counts_and_models_are_said_shortly() {
        assert_eq!(
            [7, 1234, 56_789, 1_200_000, 45_000_000, 2_100_000_000].map(tokens_text),
            ["7", "1,2 nghìn", "57 nghìn", "1,2 triệu", "45 triệu", "2,1 tỷ"]
        );
        let names = ["claude-opus-5-6", "claude-haiku-4-5-20251001", "claude-fable-5"].map(model_name);
        assert_eq!(names, ["Opus 5.6", "Haiku 4.5", "Fable 5"]);
    }
}
