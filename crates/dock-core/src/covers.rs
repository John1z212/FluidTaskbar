//! Looks for the picture of a song where its player has none. Only the title and the artist go out.

use serde_json::Value;

use crate::{
    songs::{cleaned, same_artist, song_itself},
    weather::encoded,
};

/// A song that somebody released.
#[derive(Clone, Debug, PartialEq)]
struct Release {
    title: String,
    artist: String,
    album: String,
    picture: String,
}

/// Which service it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shop {
    Asia,
    Apple,
}

impl Shop {
    pub const ALL: [Self; 2] = [Self::Asia, Self::Apple];

    /// Where to ask for a song. `None` without an artist: many songs have the same name.
    pub fn asks(self, title: &str, artist: &str) -> Option<(&'static str, String)> {
        let (title, artist) = cleaned(title, artist);
        let words = encoded(&format!("{title} {artist}"));
        (!title.is_empty() && !artist.is_empty()).then(|| match self {
            Self::Asia => (crate::lyrics::ASIA, format!("/api/cloudsearch/pc?s={words}&type=1&limit=10")),
            Self::Apple => ("itunes.apple.com", format!("/search?term={words}&media=music&entity=song&limit=10")),
        })
    }

    fn read(self, answer: &Value) -> Vec<Release> {
        let text = |value: &Value| value.as_str().unwrap_or_default().to_string();
        let list = match self {
            Self::Asia => &answer["result"]["songs"],
            Self::Apple => &answer["results"],
        };
        let one = |song: &Value| match self {
            Self::Asia => {
                let artists = song["ar"].as_array().into_iter().flatten().map(|artist| text(&artist["name"]));
                Release {
                    title: text(&song["name"]),
                    artist: artists.collect::<Vec<_>>().join(", "),
                    album: text(&song["al"]["name"]),
                    picture: text(&song["al"]["picUrl"]),
                }
            }
            Self::Apple => Release {
                title: text(&song["trackName"]),
                artist: text(&song["artistName"]),
                album: text(&song["collectionName"]),
                picture: text(&song["artworkUrl100"]),
            },
        };
        list.as_array().into_iter().flatten().map(one).collect()
    }
}

/// Where the picture of this song is, by the answer of `shop`: of the same album, if it can be.
/// A wrong picture is worse than none.
pub fn picture_in(shop: Shop, answer: &str, title: &str, artist: &str, album: &str) -> Option<(&'static str, String)> {
    let (title, artist) = cleaned(title, artist);
    let name = song_itself(&title);
    let releases = shop.read(&serde_json::from_str(answer).ok()?);
    let same = |release: &&Release| {
        let (title, by) = cleaned(&release.title, &release.artist);
        song_itself(&title) == name && (same_artist(&by, &artist) || same_artist(&release.artist, &artist))
    };
    let found: Vec<&Release> = releases.iter().filter(same).collect();
    let album = song_itself(album);
    let best = found.iter().find(|release| !album.is_empty() && song_itself(&release.album) == album);
    address(&best.or(found.first())?.picture)
}

/// Server and path of a picture, no larger than it is needed. Only of the servers known here.
fn address(url: &str) -> Option<(&'static str, String)> {
    let (server, path) = url.split_once("://")?.1.split_once('/')?;
    if server.ends_with(".music.126.net") {
        Some(("p1.music.126.net", format!("/{path}?param=300y300")))
    } else if server.ends_with(".mzstatic.com") {
        Some(("is1-ssl.mzstatic.com", format!("/{}", path.replace("/100x100", "/300x300"))))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn only_the_same_song_by_the_same_artist_has_the_picture() {
        let song = |title: &str, artist: &str, album: &str| {
            json!({ "trackName": title, "artistName": artist, "collectionName": album,
                "artworkUrl100": format!("https://is4-ssl.mzstatic.com/{album}/100x100bb.jpg") })
        };
        let songs = [
            song("Bài", "Lạ", "a"),
            song("Bài hai", "Ca", "b"),
            song("Bài (feat. X)", "Ca & X", "c"),
            song("Bài", "Ca", "d"),
        ];
        let answer = json!({ "results": songs }).to_string();
        let ask = |title: &str, artist: &str, album| {
            picture_in(Shop::Apple, &answer, title, artist, album).map(|(_, path)| path)
        };
        assert_eq!(ask("Bài", "Ca", "D").as_deref(), Some("/d/300x300bb.jpg"));
        assert_eq!(ask("Bài", "Ca", "").as_deref(), Some("/c/300x300bb.jpg"));
        assert_eq!((ask("Bài", "Khác", ""), ask("Bài ba", "Ca", "")), (None, None));
    }

    #[test]
    fn pictures_come_from_known_servers_only() {
        let answer = |url: &str| {
            json!({ "result": { "songs": [{ "name": "Bài", "ar": [{ "name": "Ca" }], "al": { "name": "Đ", "picUrl": url } }] } }).to_string()
        };
        let ask = |url: &str| picture_in(Shop::Asia, &answer(url), "Bài", "Ca", "");
        assert_eq!(
            ask("http://p2.music.126.net/a==/1.jpg"),
            Some(("p1.music.126.net", "/a==/1.jpg?param=300y300".into()))
        );
        assert_eq!(
            (ask("https://example.com/x.jpg"), ask("https://evil.com/.music.126.net/x"), ask("")),
            (None, None, None)
        );
        assert_eq!(Shop::Asia.asks("Bài", ""), None);
        assert!(picture_in(Shop::Asia, "x", "Bài", "Ca", "").is_none());
    }
}
