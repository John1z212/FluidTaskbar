//! The words of a song and when each line is sung.

use std::{collections::BTreeSet, slice};

use serde_json::{Value, json};

use crate::{
    find::plain,
    songs::{cleaned, names_artist, same_artist, same_title, sides, song_itself, words},
    weather::encoded,
};

pub const SERVER: &str = "lrclib.net";

/// The lines and the second each begins at, in order.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lyrics {
    pub lines: Vec<(f64, String)>,
}

impl Lyrics {
    /// The line that is sung now. `None` before the first one.
    pub fn line_at(&self, seconds: f64) -> Option<usize> {
        self.lines.partition_point(|(at, _)| *at <= seconds).checked_sub(1)
    }

    /// When the next line begins.
    pub fn next_after(&self, seconds: f64) -> Option<f64> {
        self.lines.get(self.line_at(seconds).map_or(0, |at| at + 1)).map(|(at, _)| *at)
    }
}

/// Reads "[01:02.34] words". A line that comes back has several times.
pub fn read_lrc(text: &str) -> Lyrics {
    let mut lines = Vec::new();
    for line in text.lines() {
        let (mut rest, mut times) = (line.trim(), Vec::new());
        while let Some((stamp, after)) = rest.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
            // Others tell the name of the song and the like.
            let Some(at) = seconds(stamp) else { break };
            times.push(at);
            rest = after.trim_start();
        }
        let words = without_stamps(rest);
        lines.extend(times.into_iter().map(|at| (at, words.clone())));
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    Lyrics { lines: tidied(lines) }
}

/// Some tell of each word when it is sung: "<01:02.34>".
fn without_stamps(line: &str) -> String {
    let (mut words, mut rest) = (String::new(), line);
    while let Some((before, after)) = rest.split_once('<') {
        words.push_str(before);
        match after.split_once('>').filter(|(stamp, _)| seconds(stamp).is_some()) {
            Some((_, after)) => rest = after,
            None => {
                words.push('<');
                rest = after;
            }
        }
    }
    words.push_str(rest);
    words.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn seconds(stamp: &str) -> Option<f64> {
    let (minutes, seconds) = stamp.split_once(':')?;
    let (minutes, seconds): (u32, f64) = (minutes.parse().ok()?, seconds.replace(':', ".").parse().ok()?);
    (0.0..60.0).contains(&seconds).then(|| f64::from(minutes) * 60.0 + seconds)
}

/// Lines that tell who wrote it.
fn is_credit(words: &str) -> bool {
    const ROLES: [&str; 22] = [
        "作词",
        "作曲",
        "编曲",
        "制作人",
        "混音",
        "母带",
        "录音",
        "监制",
        "词",
        "曲",
        "lyrics by",
        "lyrics",
        "composed by",
        "composer",
        "written by",
        "produced by",
        "producer",
        "music by",
        "arranged by",
        "mixed by",
        "nhac si",
        "sang tac",
    ];
    let Some((role, _)) = words.split_once([':', '：']) else { return false };
    let role = plain(role.trim());
    ROLES.iter().any(|known| role == *known || known.contains(' ') && role.starts_with(known))
}

/// How long a line takes to sing at most, by how much there is to sing.
fn sung_for(words: &str) -> f64 {
    let (spaced, tight) = (words.split_whitespace().count() as f64, words.chars().count() as f64);
    // Some languages write no spaces.
    (2.5 + 0.6 * spaced.max(tight / 6.0)).min(12.0)
}

/// Takes out who wrote it, and lets a line go once nobody can be singing it any more.
fn tidied(mut lines: Vec<(f64, String)>) -> Vec<(f64, String)> {
    const PAUSE: f64 = 5.0;
    lines.retain(|(_, words)| !is_credit(words));
    let mut all: Vec<(f64, String)> = Vec::with_capacity(lines.len());
    for (at, words) in lines {
        if let Some((before, last)) = all.last().filter(|(_, last)| !last.is_empty()) {
            let ends = before + sung_for(last);
            if at - ends > PAUSE {
                all.push((ends, String::new()));
            }
        }
        all.push((at, words));
    }
    all
}

/// A song as its player tells of it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// Seconds. 0 if nobody knows.
    pub length: f64,
    /// Whether it comes from the web, where the artist is often only the name of a channel.
    pub web: bool,
}

/// Who may have sung what was found.
#[derive(Clone, Debug, PartialEq)]
enum Singer {
    /// The question named the artist already.
    Any,
    /// This one, or one that the title of the video names.
    Named(String),
    /// Several who sing the same words, as for a cover of a known song.
    Agreed,
}

/// A question to the service, and what counts as an answer.
#[derive(Clone, Debug, PartialEq)]
pub struct Search {
    pub path: String,
    title: String,
    singer: Singer,
    /// How many seconds longer or shorter it may be.
    apart: f64,
    /// Nothing but the song itself: it was not asked for as the player plays it.
    faster: Option<bool>,
}

/// What a version that was made slower or faster is called, and whether it is faster.
fn retimed(title: &str) -> Option<(String, bool)> {
    let lower = title.to_lowercase();
    let marks = [("slowed", false), ("daycore", false), ("sped up", true), ("speed up", true), ("nightcore", true)];
    let (at, faster) = marks.iter().filter_map(|(mark, faster)| Some((lower.find(mark)?, *faster))).min()?;
    let song = title.get(..at)?.trim_end_matches(['(', '[', '-', '–', ' ']);
    (!song.is_empty()).then(|| (song.into(), faster))
}

/// What to ask for a song, the most certain way first.
pub fn searches(song: &Song) -> Vec<Search> {
    let (title, artist) = cleaned(&song.title, &song.artist);
    let search =
        |path: String, title: &str, singer, apart| Search { path, title: title.into(), singer, apart, faster: None };
    let by = |title: &str, artist: &str| {
        format!("/api/search?track_name={}&artist_name={}", encoded(title), encoded(artist))
    };
    let find = |words: &str| format!("/api/search?q={}", encoded(words));
    let named = || Singer::Named(artist.clone());
    let mut all = Vec::new();
    if !artist.is_empty() {
        if song.length >= 15.0 {
            let exact = format!("/api/get?track_name={}&artist_name={}", encoded(&title), encoded(&artist));
            let long = song.length.round() as u32;
            if !song.album.trim().is_empty() {
                let path = format!("{exact}&album_name={}&duration={long}", encoded(song.album.trim()));
                all.push(search(path, &title, Singer::Any, 25.0));
            }
            all.push(search(format!("{exact}&duration={long}"), &title, Singer::Any, 25.0));
        }
        all.push(search(by(&title, &artist), &title, Singer::Any, 25.0));
    }
    // A video tells the singer in its title, before the song or after it.
    if let Some((left, right)) = sides(&title) {
        for (song, singer) in [(right, left), (left, right)] {
            all.push(search(by(song, singer), song, Singer::Any, 22.0));
        }
    }
    if !artist.is_empty() {
        all.push(search(find(&format!("{title} {artist}")), &title, named(), 18.0));
        if let Some((of, faster)) = retimed(&song.title) {
            all.push(Search { faster: Some(faster), ..search(by(&of, &artist), &of, Singer::Any, 0.0) });
        }
    }
    if song.length >= 45.0 || song.length <= 0.0 {
        all.push(search(find(&title), &title, named(), 12.0));
        // Somebody else sings it: the song by its name alone.
        let of = song_itself(&title);
        all.push(search(find(&of), &of, Singer::Agreed, 6.0));
    }
    // One that was answered with nothing is not asked again.
    let mut known: Vec<Search> = Vec::new();
    for search in all {
        if !known.contains(&search) {
            known.push(search);
        }
    }
    known
}

/// One of the songs in an answer.
struct Hit {
    title: String,
    artist: String,
    /// How many seconds it is longer or shorter.
    apart: f64,
    length: f64,
    lyrics: Lyrics,
}

impl Hit {
    fn read(song: &Value, length: f64) -> Option<Self> {
        let text = |key: &str| song.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
        let long = song.get("duration").and_then(Value::as_f64);
        let lyrics = read_lrc(&text("syncedLyrics"));
        let apart = if length <= 0.0 { 0.0 } else { long.map_or(f64::MAX, |long| (long - length).abs()) };
        let hit =
            Self { title: text("trackName"), artist: text("artistName"), apart, length: long.unwrap_or(0.0), lyrics };
        (!hit.lyrics.lines.is_empty()).then_some(hit)
    }

    fn words(&self) -> BTreeSet<String> {
        let all = self.lyrics.lines.iter().map(|(_, line)| words(line)).collect::<Vec<_>>().join(" ");
        all.split(' ').filter(|word| !word.is_empty()).map(String::from).collect()
    }
}

/// Whether at least two singers have these words, and nobody has others for that title.
fn agreed(hits: &[Hit]) -> bool {
    let Some(best) = hits.first() else { return false };
    let words = best.words();
    let same = |hit: &Hit| {
        let other = hit.words();
        2 * words.intersection(&other).count() >= words.union(&other).count()
    };
    words.len() >= 8 && hits.iter().all(same) && hits.iter().any(|hit| !same_artist(&hit.artist, &best.artist))
}

/// The best of the answer to `search`. `None` if there is none.
pub fn read_lyrics(answer: &str, search: &Search, song: &Song) -> Option<Lyrics> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    // Asked for one song it answers with that one.
    let all = answer.as_array().map_or(slice::from_ref(&answer), |all| all);
    let same = |hit: &Hit| {
        // The title of a video may hold the singer as well.
        same_title(&hit.title, &search.title)
            || words(&hit.title) == song_itself(&search.title)
            || sides(&hit.title).is_some_and(|(_, song)| same_title(song, &search.title))
    };
    let mut hits: Vec<Hit> = all.iter().filter_map(|hit| Hit::read(hit, song.length)).filter(same).collect();
    hits.sort_by(|a, b| a.apart.total_cmp(&b.apart));
    if let Some(faster) = search.faster {
        let fits = |by: &f64| if faster { (0.6..0.97).contains(by) } else { (1.03..1.7).contains(by) };
        let (hit, by) = hits.into_iter().find_map(|hit| {
            let by = Some(song.length / hit.length).filter(|by| hit.length > 0.0 && fits(by))?;
            Some((hit, by))
        })?;
        return Some(Lyrics { lines: hit.lyrics.lines.into_iter().map(|(at, words)| (at * by, words)).collect() });
    }
    if search.singer == Singer::Agreed && !agreed(&hits) {
        return None;
    }
    let sings = |hit: &Hit| match &search.singer {
        Singer::Any | Singer::Agreed => true,
        Singer::Named(artist) => {
            same_artist(&hit.artist, artist)
                || song.web
                    && (names_artist(&song.title, &hit.artist)
                        || hit.apart <= 5.0
                            && words(&search.title).split(' ').count() >= 3
                            && words(&hit.title) == words(&search.title))
        }
    };
    hits.into_iter().find(|hit| hit.apart <= search.apart && sings(hit)).map(|hit| hit.lyrics)
}

pub const ASIA: &str = "music.163.com";

/// The second place to ask, which knows songs of Asia.
pub fn asia_path(song: &Song) -> Option<String> {
    let (title, artist) = cleaned(&song.title, &song.artist);
    let known = !artist.is_empty() && song.length >= 15.0;
    known.then(|| format!("/api/cloudsearch/pc?s={}&type=1&limit=10", encoded(&format!("{title} {artist}"))))
}

/// Where the words of the songs in its answer are, no more than two.
pub fn asia_songs(answer: &str, song: &Song) -> Vec<String> {
    let (title, artist) = cleaned(&song.title, &song.artist);
    let Ok(answer) = serde_json::from_str::<Value>(answer) else { return Vec::new() };
    let mut hits: Vec<(f64, u64)> = Vec::new();
    for hit in answer["result"]["songs"].as_array().into_iter().flatten() {
        let singers: Vec<&str> =
            hit["ar"].as_array().into_iter().flatten().filter_map(|a| a["name"].as_str()).collect();
        let apart = hit["dt"].as_f64().map_or(f64::MAX, |ms| (ms / 1000.0 - song.length).abs());
        let same = same_title(hit["name"].as_str().unwrap_or_default(), &title);
        if let Some(id) =
            hit["id"].as_u64().filter(|_| same && apart <= 12.0 && same_artist(&singers.join(","), &artist))
        {
            hits.push((apart, id));
        }
    }
    hits.sort_by(|a, b| a.0.total_cmp(&b.0));
    hits.iter().take(2).map(|(_, id)| format!("/api/song/lyric/v1?id={id}&lv=-1&tv=-1&rv=-1&yv=-1")).collect()
}

/// The words in the answer for one song there.
pub fn asia_lyrics(answer: &str) -> Option<Lyrics> {
    let answer: Value = serde_json::from_str(answer).ok()?;
    let lyrics = read_lrc(answer["lrc"]["lyric"].as_str()?);
    // An instrumental has one line that says so.
    (lyrics.lines.iter().filter(|(_, words)| !words.is_empty()).count() > 3).then_some(lyrics)
}

impl Lyrics {
    /// For a file of the dock.
    pub fn write(&self) -> String {
        Value::from(self.lines.iter().map(|(at, words)| json!([at, words])).collect::<Vec<_>>()).to_string()
    }

    pub fn read(text: &str) -> Option<Self> {
        let all: Value = serde_json::from_str(text).ok()?;
        let line = |line: &Value| Some((line.get(0)?.as_f64()?, line.get(1)?.as_str()?.to_string()));
        let lines = all.as_array()?.iter().map(line).collect::<Option<Vec<_>>>()?;
        (!lines.is_empty()).then_some(Self { lines })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str, artist: &str, length: f64) -> Song {
        Song { title: title.into(), artist: artist.into(), length, ..Song::default() }
    }

    #[test]
    fn a_line_is_found_by_its_time() {
        let song = read_lrc("[ar: ai đó]\n[00:15.50] một\n[00:26.00][00:20.00] hai\n[00:22]\nrác");
        assert_eq!(song.lines.iter().map(|(at, _)| *at).collect::<Vec<_>>(), [15.5, 20.0, 22.0, 26.0]);
        assert_eq!(
            [0.0, 15.5, 19.9, 21.0, 99.0].map(|at| song.line_at(at)),
            [None, Some(0), Some(0), Some(1), Some(3)]
        );
        assert_eq!([0.0, 15.5, 26.0].map(|at| song.next_after(at)), [Some(15.5), Some(20.0), None]);
        assert_eq!(song.lines[2].1, "", "a pause");
        assert_eq!(Lyrics::default().line_at(3.0), None);
    }

    #[test]
    fn a_line_ends_when_only_the_music_plays_on_and_credits_are_no_lyrics() {
        let song =
            read_lrc("[00:01.00]作词 : Ai đó\n[00:02.00]Lyrics by: Ai\n[00:10.00]Một <00:11.00>hai: ba\n[00:40.00]Hết");
        let lines: Vec<_> = song.lines.iter().map(|(at, words)| (at.round(), &**words)).collect();
        assert_eq!(lines, [(10.0, "Một hai: ba"), (14.0, ""), (40.0, "Hết")]);
        assert_eq!(Lyrics::read(&song.write()), Some(song));
        assert_eq!((Lyrics::read("[]"), Lyrics::read("[[1]]")), (None, None));
    }

    #[test]
    fn the_most_certain_question_comes_first() {
        let album = Song { album: "Đĩa".into(), ..song("a b (Official Video)", "c&d", 100.4) };
        let paths: Vec<_> = searches(&album).into_iter().map(|search| search.path).collect();
        assert_eq!(paths[0], "/api/get?track_name=a%20b&artist_name=c%26d&album_name=%C4%90%C4%A9a&duration=100");
        assert_eq!(paths[1], "/api/get?track_name=a%20b&artist_name=c%26d&duration=100");
        assert_eq!(paths[2], "/api/search?track_name=a%20b&artist_name=c%26d");
        let video = searches(&song("X - Bài", "Kênh", 100.0));
        assert!(video.iter().any(|search| search.path == by("Bài", "X")), "the singer is in the title");
        assert_eq!(searches(&song("a", " ", 0.0)).len(), 2);
    }

    fn by(title: &str, artist: &str) -> String {
        format!("/api/search?track_name={}&artist_name={}", encoded(title), encoded(artist))
    }

    fn hit(name: &str, artist: &str, length: f64, words: &str) -> Value {
        json!({ "trackName": name, "artistName": artist, "duration": length, "syncedLyrics": words })
    }

    fn found(song: &Song, by: &str, answer: Value) -> Option<String> {
        let search = searches(song).into_iter().find(|search| search.path.contains(by)).unwrap();
        read_lyrics(&answer.to_string(), &search, song).map(|lyrics| lyrics.lines[0].1.clone())
    }

    #[test]
    fn the_version_as_long_as_the_song_wins() {
        let all = json!([
            hit("Bài", "Ca", 200.0, "[00:01.00] dài"),
            hit("Bài", "Ca", 181.0, "[00:01.00] đúng"),
            hit("Bài", "Ca", 180.0, ""),
            hit("Khác", "Ca", 180.0, "[00:01.00] khác"),
            { "trackName": "Bài", "duration": 180.0, "syncedLyrics": null },
        ]);
        let ask = |title: &str, length| found(&song(title, "Ca", length), "artist_name=Ca", all.clone());
        assert_eq!(ask("Bài (Live)", 180.0).as_deref(), Some("đúng"));
        assert_eq!(ask("Bài", 90.0), None);
        let one = searches(&song("Bài", "Ca", 180.0)).remove(0);
        assert!(read_lyrics("x", &one, &song("Bài", "Ca", 0.0)).is_none());
        let get = hit("Bài", "Ca", 180.0, "[00:01.00] một mình").to_string();
        assert!(read_lyrics(&get, &one, &song("Bài", "Ca", 180.0)).is_some(), "the answer for one song is no list");
    }

    #[test]
    fn a_song_of_the_same_name_by_somebody_else_is_none() {
        let all = json!([hit("Yêu", "Người Khác", 100.0, "[00:01.00] khác")]);
        assert_eq!(found(&song("Yêu", "Ca Sĩ", 100.0), "?q=", all.clone()), None);
        // A video may name the singer in its title only.
        let video = Song { web: true, ..song("Yêu | Người Khác hát", "Kênh", 100.0) };
        assert!(found(&video, "?q=", all).is_some());
    }

    #[test]
    fn a_cover_takes_the_words_that_others_agree_on() {
        let words = "[00:01.00] một hai ba bốn\n[00:05.00] năm sáu bảy tám chín";
        let covered = song("Bài Quen (Cover)", "Mới Hát", 100.0);
        let all = |artist: &str, other: &str| {
            json!([hit("Bài Quen", "Gốc", 101.0, words), hit("Bài Quen", artist, 99.0, other)])
        };
        let ask = |answer| {
            let search = searches(&covered).pop().unwrap();
            read_lyrics(&Value::to_string(&answer), &search, &covered).is_some()
        };
        assert!(ask(all("Khác Nữa", words)));
        assert!(!ask(all("Gốc", words)), "only one singer");
        assert!(!ask(all("Khác Nữa", "[00:01.00] lời hoàn toàn chẳng giống gì với bài kia đâu nhé bạn")));
    }

    #[test]
    fn a_slowed_version_is_sung_later() {
        let slow = song("Bài (Slowed + Reverb)", "Ca", 200.0);
        let search = searches(&slow).into_iter().find(|search| search.faster == Some(false)).unwrap();
        let lyrics =
            read_lyrics(&json!([hit("Bài", "Ca", 160.0, "[00:08.00] a")]).to_string(), &search, &slow).unwrap();
        assert_eq!(lyrics.lines[0].0, 10.0);
        let answer = json!([hit("Bài", "Ca", 200.0, "[00:08.00] a")]).to_string();
        assert!(read_lyrics(&answer, &search, &slow).is_none(), "that one is no slower");
    }

    #[test]
    fn the_second_service_answers_in_two_steps() {
        let own = song("Bài", "Ca", 100.0);
        assert!(asia_path(&own).unwrap().starts_with("/api/cloudsearch/pc?s=B%C3%A0i%20Ca&"));
        assert_eq!(asia_path(&song("Bài", "", 100.0)), None);
        let hit =
            |id, name: &str, singer: &str, ms| json!({ "id": id, "name": name, "ar": [{ "name": singer }], "dt": ms });
        let songs = [
            hit(1, "Bài", "Ca", 109_000),
            hit(2, "Bài", "Ca", 101_000),
            hit(3, "Bài", "Lạ", 100_000),
            hit(4, "Bài", "Ca", 200_000),
        ];
        let answer = json!({ "result": { "songs": songs } }).to_string();
        let paths = asia_songs(&answer, &own);
        assert!(paths.len() == 2 && paths[0].contains("id=2&") && paths[1].contains("id=1&"));
        assert!(asia_songs("x", &own).is_empty());
        let words = |lines: &str| json!({ "lrc": { "lyric": lines } }).to_string();
        assert!(asia_lyrics(&words("[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d")).is_some());
        assert!(asia_lyrics(&words("[00:01.00]纯音乐")).is_none() && asia_lyrics("{}").is_none());
    }
}
