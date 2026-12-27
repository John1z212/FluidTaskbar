//! Looks for the words of the song that plays. The services hear its title, its artist, its album
//! and how long it is, and nothing else.

use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    time::SystemTime,
};

use dock_core::lyrics::{ASIA, Lyrics, SERVER, asia_lyrics, asia_path, asia_songs, read_lyrics, searches};

pub use dock_core::lyrics::Song;

use crate::{home::data_dir, watch::Feed, web};

/// So many songs are remembered, as one hears an album again and again.
const SONGS: usize = 40;
/// And so many are kept in files, for the next time.
const FILES: usize = 400;

/// What was found for a song. `None` if there is nothing.
pub type Found = (Song, Option<Lyrics>);

/// Turn it to a song. `on` hears on a thread of its own.
pub fn watch_lyrics(on: impl Fn(Found) + Send + 'static) -> Feed<Song> {
    let kept = data_dir().map(|dir| dir.join("lyrics")).ok();
    let get = |server: &str, path: &str| {
        web::look_up((server, path)).map(|answer| String::from_utf8_lossy(&answer).into_owned())
    };
    Feed::new("lyrics", None, false, finder(get, kept.map(Kept), on))
}

/// A file for each song. Its name does not tell which one it is.
struct Kept(PathBuf);

impl Kept {
    fn file(&self, song: &Song) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        (&song.title, &song.artist, song.length as i64).hash(&mut hasher);
        self.0.join(format!("{:016x}.json", hasher.finish()))
    }

    fn load(&self, song: &Song) -> Option<Lyrics> {
        Lyrics::read(&fs::read_to_string(self.file(song)).ok()?)
    }

    /// Without the file it is only asked for again.
    fn keep(&self, song: &Song, lyrics: &Lyrics) {
        let _ = fs::create_dir_all(&self.0).and_then(|()| fs::write(self.file(song), lyrics.write()));
        let files = fs::read_dir(&self.0).into_iter().flatten().flatten();
        let mut files: Vec<_> = files
            .filter(|file| file.path().extension().is_some_and(|kind| kind == "json"))
            .map(|file| {
                (file.metadata().and_then(|about| about.modified()).unwrap_or(SystemTime::UNIX_EPOCH), file.path())
            })
            .collect();
        if files.len() > FILES {
            files.sort();
            files[..files.len() - FILES].iter().for_each(|(_, file)| drop(fs::remove_file(file)));
        }
    }
}

/// Tells whether somebody knows. Without the net nobody does. `get` gives an empty answer where
/// there is nothing.
fn finder(
    get: impl Fn(&str, &str) -> Option<String>,
    kept: Option<Kept>,
    on: impl Fn(Found),
) -> impl FnMut(&Song) -> bool {
    let mut known: Vec<Found> = Vec::new();
    move |song| {
        if let Some(found) = known.iter().find(|(other, _)| other == song) {
            on(found.clone());
            return true;
        }
        let found = kept.as_ref().and_then(|kept| kept.load(song)).map(Some).or_else(|| {
            let lyrics = ask(&get, song)?;
            if let (Some(kept), Some(lyrics)) = (&kept, &lyrics) {
                kept.keep(song, lyrics);
            }
            Some(lyrics)
        });
        let Some(lyrics) = found else { return false };
        known.insert(0, (song.clone(), lyrics));
        known.truncate(SONGS);
        on(known[0].clone());
        true
    }
}

/// Asks one after the other. `None` if somebody did not answer and the others know nothing.
fn ask(get: impl Fn(&str, &str) -> Option<String>, song: &Song) -> Option<Option<Lyrics>> {
    let mut answered = true;
    for search in searches(song) {
        // Whoever does not answer now will not answer the next question either.
        let Some(answer) = get(SERVER, &search.path) else {
            answered = false;
            break;
        };
        if let Some(lyrics) = read_lyrics(&answer, &search, song) {
            return Some(Some(lyrics));
        }
    }
    if let Some(path) = asia_path(song) {
        let answer = get(ASIA, &path);
        for path in asia_songs(answer.as_deref().unwrap_or_default(), song) {
            if let Some(lyrics) = get(ASIA, &path).and_then(|answer| asia_lyrics(&answer)) {
                return Some(Some(lyrics));
            }
        }
    }
    answered.then_some(None)
}

#[cfg(test)]
mod tests {
    use std::{
        cell::{Cell, RefCell},
        env::temp_dir,
        process,
    };

    use super::*;

    fn song(title: &str) -> Song {
        Song { title: title.into(), artist: "Ai".into(), length: 60.0, ..Song::default() }
    }

    #[test]
    fn a_song_is_asked_for_once_and_kept() {
        let dir = temp_dir().join(format!("dock-lyrics-{}", process::id()));
        let (asked, net, told) = (Cell::new(0), Cell::new(false), RefCell::new(Vec::new()));
        let get = |_: &str, _: &str| {
            asked.set(asked.get() + 1);
            let answer = r#"[{"trackName":"Một","artistName":"Ai","duration":60,"syncedLyrics":"[00:01.00] La"}]"#;
            net.get().then(|| answer.into())
        };
        let on = |found: Found| told.borrow_mut().push(found.1.map(|lyrics| lyrics.lines.len()));
        let mut find = finder(get, Some(Kept(dir.clone())), on);
        assert!(!find(&song("Một")) && told.borrow().is_empty(), "nobody answered");
        net.set(true);
        assert!(find(&song("Một")));
        let before = asked.get();
        assert!(find(&song("Một")) && asked.get() == before);
        // The next dock has it at once, and one it does not know is asked for.
        net.set(false);
        let mut find = finder(get, Some(Kept(dir.clone())), on);
        assert!(find(&song("Một")) && !find(&song("Hai")));
        assert_eq!(*told.borrow(), [Some(1), Some(1), Some(1)]);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn the_second_service_is_asked_where_the_first_knows_nothing() {
        let get = |server: &str, path: &str| {
            Some(match (server, path.contains("cloudsearch")) {
                (ASIA, true) => {
                    r#"{"result":{"songs":[{"id":7,"name":"Một","ar":[{"name":"Ai"}],"dt":60000}]}}"#.into()
                }
                (ASIA, false) => r#"{"lrc":{"lyric":"[00:01.00]a\n[00:02.00]b\n[00:03.00]c\n[00:04.00]d"}}"#.into(),
                _ => String::new(),
            })
        };
        assert_eq!(ask(get, &song("Một")).unwrap().unwrap().lines.len(), 4);
        assert_eq!(ask(get, &song("Khác")), Some(None));
    }

    /// Asks the real services about songs that everybody knows.
    #[test]
    #[ignore = "needs the net"]
    fn known_songs_have_words_and_covers() {
        use dock_core::covers::{Shop, picture_in};
        let get = |server: &str, path: &str| {
            web::look_up((server, path)).map(|answer| String::from_utf8_lossy(&answer).into_owned())
        };
        for (title, artist, length, web) in [
            ("Blinding Lights", "The Weeknd", 200.0, false),
            ("SƠN TÙNG M-TP | NƠI NÀY CÓ ANH | OFFICIAL MUSIC VIDEO", "Sơn Tùng M-TP Official", 280.0, true),
            ("Hai Phút Hơn (KAIZ Remix)", "Pháo", 193.0, false),
            ("夜に駆ける", "YOASOBI", 261.0, false),
            ("Blinding Lights (Slowed + Reverb)", "The Weeknd", 236.0, false),
        ] {
            let song = Song { title: title.into(), artist: artist.into(), length, web, ..Song::default() };
            let lines = ask(get, &song).unwrap().map_or(0, |lyrics| lyrics.lines.len());
            let covers = Shop::ALL.map(|shop| {
                let (server, path) = shop.asks(title, artist).unwrap();
                let answer = web::get((server, &path)).unwrap_or_default();
                let picture = picture_in(shop, &answer, title, artist, "");
                picture.map_or(0, |(server, path)| web::look_up((server, &path)).map_or(0, |file| file.len()))
            });
            println!("{title}: {lines} lines, covers {covers:?}");
        }
    }
}
