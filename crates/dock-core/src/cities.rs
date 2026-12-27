//! Places whose time can be shown.

use crate::{find::plain, says, speech::say};

/// Each with the name of its time, without the words all of those end with. One that is called
/// otherwise in English has that name, too; the first one is kept in the file.
const CITIES: &str = "\
    Hà Nội|Hanoi=SE Asia;Bangkok=SE Asia;Singapore=Singapore;Kuala Lumpur=Singapore;Manila=Singapore;\
    Jakarta=SE Asia;Hồng Kông|Hong Kong=China;Bắc Kinh|Beijing=China;Thượng Hải|Shanghai=China;Đài Bắc|Taipei=Taipei;Seoul=Korea;\
    Tokyo=Tokyo;Osaka=Tokyo;Sydney=AUS Eastern;Melbourne=AUS Eastern;Brisbane=E. Australia;\
    Perth=W. Australia;Auckland=New Zealand;New Delhi=India;Mumbai=India;Dubai=Arabian;Istanbul=Turkey;\
    Moskva|Moscow=Russian;Cairo=Egypt;Johannesburg=South Africa;Athens=GTB;Helsinki=FLE;Paris=Romance;\
    Madrid=Romance;Berlin=W. Europe;Roma|Rome=W. Europe;Amsterdam=W. Europe;Zürich|Zurich=W. Europe;\
    Praha|Prague=Central Europe;Warszawa|Warsaw=Central European;London=GMT;São Paulo=E. South America;\
    New York=Eastern;Toronto=Eastern;Chicago=Central;Denver=Mountain;Los Angeles=Pacific;\
    San Francisco=Pacific;Honolulu=Hawaiian";

/// The name that is kept, the English one, and the time.
fn all() -> impl Iterator<Item = (&'static str, &'static str, &'static str)> {
    CITIES.split(';').filter_map(|city| city.split_once('=')).map(|(names, zone)| {
        let (name, english) = names.split_once('|').unwrap_or((names, names));
        (name, english, zone)
    })
}

/// What a city is called in the language of the dock.
pub fn called(name: &str) -> &str {
    all().find(|(city, ..)| *city == name).map_or(name, |(city, english, _)| say(city, english))
}

/// Those whose name begins with what was typed, in any of its words.
pub fn find(typed: &str) -> impl Iterator<Item = &'static str> {
    let typed = plain(typed.trim());
    let fits = move |name: &str| {
        let name = plain(name);
        !typed.is_empty() && (name.starts_with(&typed) || name.contains(&format!(" {typed}")))
    };
    all().filter(move |(name, english, _)| fits(name) || fits(english)).map(|(name, ..)| name)
}

/// What Windows calls the time there.
pub fn zone(name: &str) -> Option<String> {
    all().find(|(city, ..)| *city == name).map(|(.., zone)| format!("{zone} Standard Time"))
}

/// How far another clock is ahead of this one, in seconds: "+2 giờ", "-6 giờ 30".
pub fn ahead_text(seconds: i64) -> String {
    let (sign, minutes) = (if seconds < 0 { '-' } else { '+' }, seconds.abs() / 60);
    match (minutes / 60, minutes % 60) {
        (0, 0) => say("Cùng giờ", "Same time").into(),
        (hours, 0) => says!("{sign}{hours} giờ", "{sign}{hours} h"),
        (hours, minutes) => says!("{sign}{hours} giờ {minutes}", "{sign}{hours} h {minutes}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_city_is_found_as_people_type_it() {
        let first = |typed: &str| find(typed).next();
        assert_eq!([first("ha"), first("hồng"), first("york")], [Some("Hà Nội"), Some("Hồng Kông"), Some("New York")]);
        assert_eq!([first(""), first("xx")], [None, None]);
        assert!(all().all(|(name, _, zone_name)| zone(name).is_some_and(|known| known.starts_with(zone_name))));
        assert_eq!([0, 7200, -23_400].map(ahead_text), ["Cùng giờ", "+2 giờ", "-6 giờ 30"]);
    }
}
