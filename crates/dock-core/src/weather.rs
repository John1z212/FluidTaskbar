//! What the weather service answers, and how the weather is said.

use std::time::Duration;

use serde_json::Value;

use crate::{
    dates::{Month, weekday},
    speech::say,
    widgets::City,
};

/// How often the weather is asked for.
pub const EVERY: Duration = Duration::from_secs(30 * 60);
pub const HOURS: usize = 12;
pub const DAYS: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Sky {
    Clear,
    Broken,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
}

impl Sky {
    /// From a code of the World Meteorological Organization.
    fn of(code: i64) -> Self {
        match code {
            0 | 1 => Sky::Clear,
            2 => Sky::Broken,
            45 | 48 => Sky::Fog,
            51..=57 => Sky::Drizzle,
            61..=67 | 80..=82 => Sky::Rain,
            71..=77 | 85 | 86 => Sky::Snow,
            95..=99 => Sky::Storm,
            _ => Sky::Cloudy,
        }
    }

    pub fn name(self, night: bool) -> &'static str {
        match self {
            Sky::Clear if night => say("Trời quang", "Clear"),
            Sky::Clear => say("Nắng", "Sunny"),
            Sky::Broken => say("Có mây", "Partly cloudy"),
            Sky::Cloudy => say("Nhiều mây", "Cloudy"),
            Sky::Fog => say("Sương mù", "Fog"),
            Sky::Drizzle => say("Mưa phùn", "Drizzle"),
            Sky::Rain => say("Mưa", "Rain"),
            Sky::Snow => say("Tuyết", "Snow"),
            Sky::Storm => say("Dông", "Thunderstorm"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hour {
    pub hour: u8,
    pub celsius: f32,
    pub sky: Sky,
    pub night: bool,
    /// How likely it rains, in percent.
    pub rain: Option<u8>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Day {
    /// 0 is Sunday.
    pub weekday: u8,
    pub sky: Sky,
    pub low: f32,
    pub high: f32,
}

/// Degrees are Celsius.
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub celsius: f32,
    pub feels: f32,
    /// In percent.
    pub damp: u8,
    /// In kilometres an hour.
    pub wind: f32,
    pub sky: Sky,
    pub night: bool,
    /// From this hour on.
    pub hours: Vec<Hour>,
    /// From today on.
    pub days: Vec<Day>,
}

/// A city that was found, and where it lies, such as "Texas, Hoa Kỳ".
#[derive(Clone, Debug, PartialEq)]
pub struct Match {
    pub city: City,
    pub region: String,
}

/// The path that asks for the weather there. A hundredth of a degree is about a kilometre.
pub fn weather_path(city: &City) -> String {
    format!(
        "/v1/forecast?latitude={:.2}&longitude={:.2}\
         &current=temperature_2m,apparent_temperature,relative_humidity_2m,is_day,weather_code,wind_speed_10m\
         &hourly=temperature_2m,weather_code,is_day,precipitation_probability&forecast_hours={HOURS}\
         &daily=weather_code,temperature_2m_max,temperature_2m_min&forecast_days={DAYS}&timezone=auto",
        city.latitude, city.longitude
    )
}

/// The path that looks for a city.
pub fn city_path(name: &str) -> String {
    format!("/v1/search?name={}&count=5&language={}&format=json", encoded(name.trim()), say("vi", "en"))
}

/// A text as it may stand in a path.
pub fn encoded(text: &str) -> String {
    let safe = |b: u8| b.is_ascii_alphanumeric() || b"-_.~".contains(&b);
    text.bytes().map(|b| if safe(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn read_matches(answer: &str) -> Option<Vec<Match>> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    // Nothing found: the answer has no list at all.
    let Some(list) = answer.as_object()?.get("results") else { return Some(Vec::new()) };
    let found = list.as_array()?.iter().filter_map(|entry| {
        let city = City::read(entry)?;
        let text = |key: &str| entry.get(key).and_then(Value::as_str).filter(|part| *part != city.name);
        let region: Vec<&str> = [text("admin1"), text("country")].into_iter().flatten().collect();
        Some(Match { region: region.join(", "), city })
    });
    Some(found.collect())
}

/// One value of a column of the answer.
fn number(of: &Value, key: &str, at: usize) -> Option<f64> {
    of.get(key)?.get(at)?.as_f64()
}

/// The weekday and the hour of a time such as "2026-12-24T17:00".
fn moment(text: &str) -> Option<(u8, u8)> {
    let mut parts = text.split(['-', 'T', ':']);
    let year = parts.next()?.parse().ok()?;
    let mut next = || parts.next().map_or(Some(0), |part| part.parse().ok());
    let (month, day, hour) = (next()?, next()?, next()?);
    let there = (1..=12).contains(&month) && (1..=Month { year, month }.length()).contains(&day) && hour < 24;
    there.then(|| (weekday(year, month, day), hour))
}

/// `None` if this is no weather. Hours and days that are damaged are left out.
pub fn read_weather(answer: &str) -> Option<Weather> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let now = answer.get("current")?;
    let value = |key: &str| now.get(key).and_then(Value::as_f64);
    let celsius = value("temperature_2m")? as f32;
    let percent = |value: f64| value.clamp(0.0, 100.0) as u8;
    let time = |of: &Value, at: usize| moment(of.get("time")?.get(at)?.as_str()?);
    let (hourly, daily) = (answer.get("hourly").unwrap_or(&Value::Null), answer.get("daily").unwrap_or(&Value::Null));
    let hour = |at| {
        Some(Hour {
            hour: time(hourly, at)?.1,
            celsius: number(hourly, "temperature_2m", at)? as f32,
            sky: Sky::of(number(hourly, "weather_code", at)? as i64),
            night: number(hourly, "is_day", at) == Some(0.0),
            rain: number(hourly, "precipitation_probability", at).map(percent),
        })
    };
    let day = |at| {
        Some(Day {
            weekday: time(daily, at)?.0,
            sky: Sky::of(number(daily, "weather_code", at)? as i64),
            low: number(daily, "temperature_2m_min", at)? as f32,
            high: number(daily, "temperature_2m_max", at)? as f32,
        })
    };
    Some(Weather {
        celsius,
        feels: value("apparent_temperature").map_or(celsius, |v| v as f32),
        damp: value("relative_humidity_2m").map_or(0, percent),
        wind: value("wind_speed_10m").unwrap_or(0.0).max(0.0) as f32,
        sky: Sky::of(value("weather_code")? as i64),
        night: value("is_day") == Some(0.0),
        hours: (0..HOURS).filter_map(hour).collect(),
        days: (0..DAYS).filter_map(day).collect(),
    })
}

/// How long to wait for the next try after `failures` in a row.
pub fn next_try(failures: u32) -> Duration {
    if failures == 0 { EVERY } else { (Duration::from_secs(30) * (1 << (failures - 1).min(6))).min(EVERY) }
}

/// Such as "31°".
pub fn degrees(celsius: f32, fahrenheit: bool) -> String {
    let value = if fahrenheit { celsius * 1.8 + 32.0 } else { celsius };
    // Without the minus of a zero.
    format!("{}°", value.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"{"current":{"time":"2026-12-24T23:00","temperature_2m":10.3,"apparent_temperature":7.6,
        "relative_humidity_2m":77,"is_day":0,"weather_code":3,"wind_speed_10m":11.8},
        "hourly":{"time":["2026-12-24T23:00","2026-12-25T00:00","x"],"temperature_2m":[10.3,-0.4,1],
        "weather_code":[3,61,0],"is_day":[0,0,1],"precipitation_probability":[0,null,5]},
        "daily":{"time":["2026-12-24","2026-12-25","2026-12-27"],"weather_code":[3,95,0],
        "temperature_2m_max":[10.7,13.8,9],"temperature_2m_min":[7.0,10.6,null]}}"#;

    #[test]
    fn an_answer_becomes_weather() {
        let weather = read_weather(ANSWER).unwrap();
        assert_eq!((weather.celsius, weather.feels, weather.damp, weather.wind), (10.3, 7.6, 77, 11.8));
        assert_eq!((weather.sky, weather.night), (Sky::Cloudy, true));
        // The third hour has no time, the third day no low.
        let hours: Vec<_> = weather.hours.iter().map(|h| (h.hour, h.sky, h.rain)).collect();
        assert_eq!(hours, [(23, Sky::Cloudy, Some(0)), (0, Sky::Rain, None)]);
        // The 24th of December 2026 is a Thursday.
        assert_eq!(
            weather.days.iter().map(|d| (d.weekday, d.sky)).collect::<Vec<_>>(),
            [(4, Sky::Cloudy), (5, Sky::Storm)]
        );
    }

    #[test]
    fn what_is_no_weather_is_none() {
        for text in ["", "[]", "{}", r#"{"error":true,"reason":"x"}"#, r#"{"current":{"temperature_2m":"warm"}}"#] {
            assert_eq!(read_weather(text), None, "{text}");
        }
        assert!(read_weather(r#"{"current":{"temperature_2m":1,"weather_code":0}}"#).unwrap().hours.is_empty());
    }

    #[test]
    fn cities_are_found_with_where_they_lie() {
        let found = read_matches(
            r#"{"results":[{"name":"Paris","latitude":48.9,"longitude":2.3,"admin1":"Île-de-France","country":"Pháp"},
                {"name":"Paris","latitude":33.7,"longitude":-95.6,"country":"Hoa Kỳ"},{"name":"","latitude":1,"longitude":1},
                {"name":"Monaco","latitude":43.7,"longitude":7.4,"country":"Monaco"}]}"#,
        );
        let regions: Vec<_> = found.unwrap().into_iter().map(|m| (m.city.name, m.region)).collect();
        let want = [("Paris", "Île-de-France, Pháp"), ("Paris", "Hoa Kỳ"), ("Monaco", "")];
        assert_eq!(regions, want.map(|(name, region)| (name.into(), region.into())));
        assert_eq!(read_matches(r#"{"generationtime_ms":0.3}"#), Some(Vec::new()));
        assert_eq!(read_matches("<html>"), None);
    }

    #[test]
    fn what_was_typed_cannot_change_the_question() {
        assert!(city_path(" Huế & x=1/ ").starts_with("/v1/search?name=Hu%E1%BA%BF%20%26%20x%3D1%2F&count"));
        let city = City { name: "X".into(), latitude: 48.8566, longitude: 2.3522 };
        assert!(weather_path(&city).starts_with("/v1/forecast?latitude=48.86&longitude=2.35&"));
        assert!(!weather_path(&city).contains(' '));
    }

    #[test]
    fn degrees_are_whole() {
        assert_eq!([degrees(-0.4, false), degrees(30.6, false), degrees(30.0, true)], ["0°", "31°", "86°"]);
    }

    #[test]
    fn it_asks_less_and_less_while_the_net_is_gone() {
        let waits: Vec<_> = (0..9).map(|n| next_try(n).as_secs()).collect();
        assert_eq!(waits, [1800, 30, 60, 120, 240, 480, 960, 1800, 1800]);
    }
}
