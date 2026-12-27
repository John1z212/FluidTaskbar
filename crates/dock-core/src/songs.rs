//! What a song is called, however a player or a video writes it.

use std::borrow::Cow;

use crate::find::plain;

/// What videos and records add to a title in brackets or after a stroke.
const EXTRAS: [&str; 34] = [
    "official",
    "video",
    "audio",
    "lyric",
    "lyrics",
    "lyrical",
    "mv",
    "m/v",
    "hd",
    "4k",
    "8k",
    "visualizer",
    "visualiser",
    "karaoke",
    "performance",
    "teaser",
    "trailer",
    "full",
    "remaster",
    "remastered",
    "explicit",
    "clean",
    "loi",
    "nhac",
    "vietsub",
    "engsub",
    "sub",
    "premiere",
    "clip",
    "feat",
    "ft",
    "prod",
    "mono",
    "stereo",
];
/// After a stroke these make no other song. In brackets they stay, as "(Live)" has its own times.
const VERSIONS: [&str; 15] = [
    "remix", "mix", "lofi", "live", "ver", "version", "cover", "acoustic", "house", "edit", "drill", "piano", "beat",
    "slowed", "sped",
];
/// Between the names of several artists.
const AND: [&str; 11] =
    [" feat. ", " feat ", " ft. ", " ft ", " featuring ", " with ", " and ", " va ", " x ", " vs ", " vs. "];

/// Small letters and digits, one space between words.
pub fn words(text: &str) -> String {
    let text = plain(text);
    let words = text.split(|c: char| !c.is_alphanumeric()).filter(|word| !word.is_empty());
    words.collect::<Vec<_>>().join(" ")
}

fn has_one_of(text: &str, list: &[&str]) -> bool {
    text.split(' ').any(|word| list.contains(&word))
}

/// Whether nothing but what a video adds stands there, such as "Official Music Video".
fn is_extra(text: &str) -> bool {
    has_one_of(&words(text), &EXTRAS) || plain(text).contains("m/v")
}

/// Takes out the brackets that hold only extras.
fn without_brackets(title: &str) -> String {
    let (mut left, mut rest) = (String::new(), title);
    while let Some(from) = rest.find(['(', '[', '【']) {
        let close = if rest[from..].starts_with('(') {
            ')'
        } else if rest[from..].starts_with('[') {
            ']'
        } else {
            '】'
        };
        let Some(to) = rest[from..].find(close).map(|n| from + n + close.len_utf8()) else { break };
        left.push_str(&rest[..from]);
        if !is_extra(&rest[from..to]) {
            left.push_str(&rest[from..to]);
        }
        rest = &rest[to..];
    }
    left.push_str(rest);
    left.split_whitespace().collect::<Vec<_>>().join(" ")
}

const STROKES: [&str; 3] = [" - ", " – ", " — "];

/// The two sides of "A - B".
pub fn sides(title: &str) -> Option<(&str, &str)> {
    let (a, b) = STROKES.iter().filter_map(|stroke| title.split_once(stroke)).min_by_key(|(a, _)| a.len())?;
    let (a, b) = (a.trim(), b.trim());
    (!a.is_empty() && !b.is_empty()).then_some((a, b))
}

/// The first of the artists, without what a channel or a record adds to the name.
pub fn first_artist(artist: &str) -> String {
    let mut name = artist.trim();
    // "Artist — Album" and "Artist | Channel".
    for sign in [" — ", " – ", " | ", " // "] {
        name = name.split_once(sign).map_or(name, |(first, _)| first.trim());
    }
    for end in [" - Topic", "VEVO", " Official"] {
        name = name.strip_suffix(end).unwrap_or(name).trim();
    }
    let signs = [",", ";", " feat. ", " ft. ", " & ", " x ", " X "];
    let first = signs.iter().filter_map(|sign| name.split_once(sign)).map(|(first, _)| first.trim());
    first.filter(|first| first.chars().count() > 1).min_by_key(|first| first.len()).unwrap_or(name).into()
}

/// The title and the artist as others know them. A video has both in its title.
pub fn cleaned(title: &str, artist: &str) -> (String, String) {
    let visible = |text: &str| text.chars().filter(|c| !matches!(c, '\u{200b}'..='\u{200f}' | '\u{feff}')).collect();
    let (whole, artist): (String, String) = (visible(title), visible(artist));
    let mut artist = first_artist(&artist);
    let parts = whole.split(['|', '｜']).flat_map(|part| part.split(" // ")).map(str::trim);
    let parts: Vec<&str> = parts.filter(|part| !part.is_empty() && !is_extra(&without_brackets(part))).collect();
    // "ARTIST | SONG | OFFICIAL MV" as well as "SONG | ARTIST".
    let part = match parts[..] {
        [first, second, ..] if !artist.is_empty() && same_artist(first, &artist) => second,
        [first, ..] => first,
        [] => whole.trim(),
    };
    let mut title = without_brackets(part);
    if title.is_empty() {
        title = part.into();
    }
    // " - Remastered 2009" and " (feat. somebody)".
    while let Some((song, more)) = STROKES.iter().filter_map(|s| title.rsplit_once(s)).min_by_key(|(_, m)| m.len()) {
        if song.trim().is_empty() || !(is_extra(more) || has_one_of(&words(more), &["live", "version", "edit"])) {
            break;
        }
        title = song.trim().into();
    }
    let lower = title.to_lowercase();
    if lower.len() == title.len()
        && let Some(at) = [" featuring ", " feat. ", " ft. ", " feat "].iter().filter_map(|w| lower.find(w)).min()
        && at > 1
        && title.is_char_boundary(at)
    {
        title.truncate(at);
    }
    if let Some((left, right)) = sides(&title).map(|(l, r)| (l.to_string(), r.to_string())) {
        if artist.is_empty() {
            (artist, title) = (first_artist(&left), right);
        } else if same_artist(&left, &artist) {
            title = right;
        }
    }
    (title.trim().into(), artist)
}

/// Every one who is named in a credit.
fn artists(credit: &str) -> Vec<String> {
    let mut all: Cow<str> = format!(" {} ", credit.to_lowercase()).into();
    for and in AND {
        all = all.replace(and, ",").into();
    }
    let parts = all.split([',', '&', '/', ';', '+', '×', '、', '(', ')', '[', ']', '|']).flat_map(|p| p.split(" - "));
    parts.map(words).filter(|part| !part.is_empty()).collect()
}

/// Whether `text` holds `part` as whole words. Short names are too common to count.
fn holds(text: &str, part: &str) -> bool {
    part.chars().count() >= 4 && format!(" {text} ").contains(&format!(" {part} "))
}

/// Whether both credits name the same artist, whoever else is with them.
pub fn same_artist(a: &str, b: &str) -> bool {
    let close = |text: &str| text.replace(' ', "");
    let (a, b) = (artists(a), artists(b));
    a.iter().any(|a| b.iter().any(|b| close(a) == close(b) || holds(a, b) || holds(b, a)))
}

/// Whether the title of a video names one of these artists.
pub fn names_artist(title: &str, credit: &str) -> bool {
    let title = words(title);
    artists(credit).iter().any(|name| holds(&title, name))
}

/// Whether both are the same song, also where one of them is written with more.
pub fn same_title(a: &str, b: &str) -> bool {
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return false;
    }
    let long = |text: &str| text.chars().count() >= 4;
    if a == b || long(&a) && long(&b) && (holds(&a, &b) || holds(&b, &a)) {
        return true;
    }
    let share = |a: &str, b: &str| {
        let (all, b) = (a.split(' ').count(), b.split(' ').collect::<Vec<_>>());
        a.split(' ').filter(|word| b.contains(word)).count() * 5 >= all * 3
    };
    a.contains(' ') && b.contains(' ') && share(&a, &b) && share(&b, &a)
}

/// The song itself, without "(Remix)" or " - Lofi Ver." at the end.
pub fn song_itself(title: &str) -> String {
    let mut title = title.trim();
    loop {
        let from = match title.rfind(['(', '[']) {
            Some(from) if title.ends_with([')', ']']) => Some(from),
            _ => title.rfind(" - "),
        };
        let extra = |from: &usize| {
            let more = words(&title[*from..]);
            *from > 0 && (has_one_of(&more, &VERSIONS) || has_one_of(&more, &EXTRAS))
        };
        match from.filter(extra) {
            Some(from) => title = title[..from].trim_end(),
            None => return words(title),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_title_is_the_song_and_nothing_else() {
        for (title, artist, song, singer) in [
            ("Tên bài (Official Video) [4K] | Kênh", "Kênh", "Tên bài", "Kênh"),
            ("NGƯỜI ẤY | CA SĨ | OFFICIAL MV", "Kênh nhạc", "NGƯỜI ẤY", "Kênh nhạc"),
            ("CA SĨ ft. KHÁCH | BÀI HÁT | OFFICIAL PERFORMANCE", "Ca Sĩ Official", "BÀI HÁT", "Ca Sĩ"),
            ("Ca Sĩ - Bài hát (Lyrics)", "", "Bài hát", "Ca Sĩ"),
            ("Ca Sĩ - Bài hát", "Ca SĩVEVO", "Bài hát", "Ca Sĩ"),
            ("Song - Remastered 2009", "Band, Other", "Song", "Band"),
            ("Song (Live at Home)", "Band - Topic", "Song (Live at Home)", "Band"),
            ("Song feat. Guest", "Band — Album", "Song", "Band"),
            ("(Chỉ có thế)", "A x B", "(Chỉ có thế)", "A x B"),
            ("[MV]", "Ai", "[MV]", "Ai"),
        ] {
            assert_eq!(cleaned(title, artist), (song.into(), singer.into()), "{title}");
        }
    }

    #[test]
    fn one_artist_in_common_is_enough() {
        assert!(same_artist("Sơn Tùng M-TP", "son tung mtp"));
        assert!(same_artist("A, Khách Mời", "Khách Mời feat. C"));
        assert!(!same_artist("Ann", "Anna") && !same_artist("", "Ann"));
        assert!(names_artist("Khách Mời hát live", "Khách Mời") && !names_artist("Hát live", "Khách Mời"));
    }

    #[test]
    fn titles_are_compared_by_their_words() {
        assert!(same_title("Xuân Ca", "xuan ca") && same_title("Bài hát này", "Bài hát này (Live)"));
        assert!(!same_title("Love", "Lovely") && !same_title("Một", "") && !same_title("Bài hai", "Khác hẳn"));
        assert_eq!(song_itself("Bài Hát (Lofi Ver.) [Official Audio]"), "bai hat");
        assert_eq!((song_itself("Bài - Remix"), song_itself("Em (Của Anh)")), ("bai".into(), "em cua anh".into()));
    }
}
