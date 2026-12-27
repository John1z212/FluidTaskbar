//! How long each app was in use, day by day.

use std::{cmp::Ordering, collections::BTreeMap, io, path::Path};

use serde_json::{Value, json};

use crate::{
    file::{self, Object, Reader},
    says,
};

/// So many seconds at once mean that the computer slept.
const LONGEST: f64 = 150.0;

/// What was counted for every name on each day, by days since 1970.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Days<T>(BTreeMap<i64, BTreeMap<String, T>>);

impl<T: Copy + Default> Days<T> {
    /// Without what is damaged.
    pub fn read(all: &Object, read: impl Fn(&Value) -> Option<T>) -> Self {
        let names = |day: &Object| day.iter().filter_map(|(name, v)| Some((name.clone(), read(v)?))).collect();
        Self(all.iter().filter_map(|(day, all)| Some((day.parse().ok()?, names(all.as_object()?)))).collect())
    }

    pub fn write(&self, write: impl Fn(&T) -> Value) -> Object {
        let names = |day: &BTreeMap<String, T>| -> Object { day.iter().map(|(k, v)| (k.clone(), write(v))).collect() };
        self.0.iter().map(|(day, all)| (day.to_string(), Value::Object(names(all)))).collect()
    }

    pub fn at(&mut self, day: i64, name: &str) -> &mut T {
        self.0.entry(day).or_default().entry(name.into()).or_default()
    }

    /// Two weeks are remembered.
    pub fn forget(&mut self, today: i64) {
        self.0.retain(|day, _| *day > today - 14);
    }

    pub fn of(&self, day: i64) -> impl Iterator<Item = (&str, T)> {
        self.0.get(&day).into_iter().flatten().map(|(name, count)| (name.as_str(), *count))
    }

    pub fn sorted(&self, day: i64, order: impl Fn(&T, &T) -> Ordering) -> Vec<(&str, T)> {
        let mut all: Vec<_> = self.of(day).collect();
        all.sort_by(|a, b| order(&a.1, &b.1));
        all
    }
}

/// The seconds of each app.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Usage(Days<f64>);

impl Usage {
    pub fn read(text: &str) -> Self {
        let seconds = |v: &Value| v.as_f64().filter(|v| (0.0..=100_000.0).contains(v));
        Self(Days::read(&Reader::default().all(text), seconds))
    }

    pub fn write(&self) -> String {
        format!("{:#}\n", Value::Object(self.0.write(|time| json!(time.round()))))
    }

    pub fn load(file: &Path) -> Self {
        file::read(file).map(|text| Self::read(&text)).unwrap_or_default()
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        file::replace(file, &self.write())
    }

    /// `app` was in use for so long until now.
    pub fn add(&mut self, day: i64, app: &str, seconds: f64) {
        if (0.0..LONGEST).contains(&seconds) && !app.is_empty() {
            *self.0.at(day, app) += seconds;
            self.0.forget(day);
        }
    }

    /// The apps of a day, the most used first.
    pub fn of(&self, day: i64) -> Vec<(&str, f64)> {
        self.0.sorted(day, |a, b| b.total_cmp(a))
    }

    pub fn total(&self, day: i64) -> f64 {
        self.0.of(day).fold(0.0, |all, (_, time)| all + time)
    }
}

/// Such as "3 giờ 20 phút".
pub fn span_text(seconds: f64) -> String {
    let minutes = (seconds / 60.0) as u64;
    match (minutes / 60, minutes % 60) {
        (0, minutes) => says!("{minutes} phút", "{minutes} min"),
        (hours, 0) => says!("{hours} giờ", "{hours} h"),
        (hours, minutes) => says!("{hours} giờ {minutes} phút", "{hours} h {minutes} min"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_add_up_and_come_back() {
        let mut usage = Usage::default();
        for (day, app, time) in [(5, "a", 60.0), (5, "b", 90.0), (5, "a", 60.0), (6, "b", 30.0)] {
            usage.add(day, app, time);
        }
        assert_eq!((usage.of(5), usage.total(5)), (vec![("a", 120.0), ("b", 90.0)], 210.0));
        assert_eq!((usage.total(6), usage.total(7)), (30.0, 0.0));
        assert_eq!(Usage::read(&usage.write()), usage);
        assert_eq!(Usage::read("{\"5\":{\"a\":-3,\"b\":7},\"x\":1}").of(5), [("b", 7.0)]);
    }

    #[test]
    fn a_sleep_is_no_use_and_old_days_go() {
        let mut usage = Usage::default();
        usage.add(1, "a", 8.0 * 3600.0);
        assert_eq!(usage.total(1), 0.0);
        usage.add(1, "a", 60.0);
        usage.add(14, "a", 60.0);
        assert_eq!(usage.total(1), 60.0);
        usage.add(15, "a", 60.0);
        assert_eq!((usage.total(1), usage.total(14)), (0.0, 60.0));
    }

    #[test]
    fn spans_are_said_in_words() {
        assert_eq!([30.0, 2700.0, 7200.0, 12_000.0].map(span_text), ["0 phút", "45 phút", "2 giờ", "3 giờ 20 phút"]);
    }
}
