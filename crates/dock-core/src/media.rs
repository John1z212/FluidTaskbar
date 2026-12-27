//! Which of the programs that play something the dock listens to.

/// Windows and its helpers tell of media that nobody plays.
const GHOSTS: [&str; 8] = [
    "screensketch",
    "snippingtool",
    "shellexperiencehost",
    "startmenuexperiencehost",
    "searchhost",
    "searchapp",
    "lockapp",
    "xboxgamingoverlay",
];
/// Parts of the names of programs that are there for music.
const PLAYERS: [&str; 24] = [
    "spotify",
    "applemusic",
    "itunes",
    "tidal",
    "deezer",
    "qobuz",
    "amazonmusic",
    "amazon music",
    "zunemusic",
    "wmplayer",
    "foobar",
    "musicbee",
    "aimp",
    "winamp",
    "dopamine",
    "mediamonkey",
    "zingmp3",
    "zing mp3",
    "nhaccuatui",
    "cloudmusic",
    "qqmusic",
    "youtube music",
    "youtubemusic",
    "cider",
];
const BROWSERS: [&str; 12] = [
    "chrome",
    "msedge",
    "firefox",
    "brave",
    "opera",
    "vivaldi",
    "coccoc",
    "browser",
    "chromium",
    "librewolf",
    "zen",
    "thorium",
];
/// Firefox goes by this number.
const FIREFOX: &str = "308046b0af4a39cb";
/// Names of sites where clips follow each other, as they stand at the end of a page's title.
const FEEDS: [&str; 14] = [
    "facebook",
    "instagram",
    "threads",
    "tiktok",
    "messenger",
    "zalo",
    "discord",
    "telegram",
    "reddit",
    "twitter",
    "x",
    "linkedin",
    "pinterest",
    "youtube shorts",
];
/// Seconds. A shorter video is a clip, and it takes a longer one to interrupt music.
const CLIP: f64 = 45.0;
const CLIP_IN_MUSIC: f64 = 60.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A program that is there for music.
    Player,
    Browser,
    Other,
}

impl Kind {
    pub fn of(app: &str) -> Self {
        let app = app.to_lowercase();
        // One that a browser installed goes by the number of the site: it is a browser still.
        if app.contains(FIREFOX) {
            return Self::Browser;
        }
        if PLAYERS.iter().any(|name| app.contains(name)) {
            return Self::Player;
        }
        let mut words = app.split(|c: char| !c.is_alphanumeric());
        if words.any(|word| BROWSERS.contains(&word)) { Self::Browser } else { Self::Other }
    }
}

pub fn is_ghost(app: &str) -> bool {
    let app = app.to_lowercase();
    app.starts_with("windows.internal") || GHOSTS.iter().any(|ghost| app.contains(ghost))
}

/// Whether the title is that of a site with clips, such as "(3) Reels | Facebook".
fn is_feed(title: &str) -> bool {
    let title = title.trim().to_lowercase();
    let title = title.strip_prefix('(').and_then(|rest| rest.split_once(')')).map_or(&*title, |(_, rest)| rest.trim());
    let last = [" | ", " - ", " – ", " • ", " / "].iter().filter_map(|sign| title.rsplit_once(sign)).map(|(_, l)| l);
    last.min_by_key(|last| last.len()).is_some_and(|last| FEEDS.contains(&last.trim())) || FEEDS.contains(&title)
}

/// One program that plays something, or did.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub app: String,
    pub playing: bool,
    pub title: String,
    /// Seconds. 0 if it does not tell.
    pub length: f64,
    /// Which one began last: the larger, the later.
    pub began: u64,
}

impl Source {
    /// Something short from the web, that one looks at in passing. Nobody sings it.
    pub fn is_clip(&self, in_music: bool) -> bool {
        let most = if in_music { CLIP_IN_MUSIC } else { CLIP };
        Kind::of(&self.app) == Kind::Browser && (self.length > 0.0 && self.length < most || is_feed(&self.title))
    }
}

/// The one to listen to. `held` is the one it listened to until now, `wanted` one that the user
/// chose, and `windows` the one that Windows would show.
pub fn choose(all: &[Source], held: Option<&str>, wanted: Option<&str>, windows: Option<&str>) -> Option<usize> {
    let of = |app: Option<&str>| all.iter().position(|source| app == Some(&*source.app) && !is_ghost(&source.app));
    let there = || all.iter().enumerate().filter(|(_, source)| !is_ghost(&source.app));
    if let Some(wanted) = of(wanted) {
        return Some(wanted);
    }
    let music = there().any(|(_, source)| source.playing && Kind::of(&source.app) == Kind::Player);
    let held = of(held);
    let best = there().filter(|(_, source)| source.playing).max_by_key(|(n, source)| {
        let kind = Kind::of(&source.app);
        // Whoever plays goes on being heard, whatever else begins, but for music.
        (!source.is_clip(music), kind == Kind::Player, Some(*n) == held, source.began)
    });
    // Nobody plays: the last one stays, to be played again.
    let last = || there().filter(|(_, source)| source.began > 0).max_by_key(|(_, source)| source.began);
    best.map(|(n, _)| n).or(held).or_else(|| of(windows)).or_else(|| last().map(|(n, _)| n)).or_else(|| {
        let mut all = there();
        all.next().map(|(n, _)| n)
    })
}

/// Whether the choice of the user still counts: not once that program is still, and another one
/// began after it was chosen, or it is gone.
pub fn still_wanted(all: &[Source], wanted: &str, since: u64) -> bool {
    let Some(own) = all.iter().find(|source| source.app == wanted) else { return false };
    own.playing || !all.iter().any(|source| source.playing && source.began > since && !source.is_clip(false))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SPOTIFY: &str = "Spotify.exe";
    const CHROME: &str = "Chrome";
    const PLAYER: &str = "Tool.exe";

    fn source(app: &str, playing: bool, length: f64, began: u64) -> Source {
        Source { app: app.into(), playing, title: "Bài".into(), length, began }
    }

    #[test]
    fn programs_are_told_apart() {
        let kinds = ["SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "Chrome", "308046B0AF4A39CB", "MSEdge", "vlc.exe"];
        assert_eq!(kinds.map(Kind::of), [Kind::Player, Kind::Browser, Kind::Browser, Kind::Browser, Kind::Other]);
        assert_eq!(Kind::of("Frozen.exe"), Kind::Other);
        assert!(is_ghost("Microsoft.ScreenSketch_8wekyb3d8bbwe!App") && !is_ghost(SPOTIFY));
    }

    #[test]
    fn a_feed_is_known_by_the_end_of_its_title() {
        for title in ["(3) Facebook", "Reels | Facebook", "Ai đó / X", "Video - TikTok", "Hay - gì | Instagram"] {
            assert!(is_feed(title), "{title}");
        }
        for title in ["Facebook thay đổi - Tin tức", "X - Bài hát", "Discord (Remix)", ""] {
            assert!(!is_feed(title), "{title}");
        }
    }

    #[test]
    fn music_goes_before_videos_and_clips_do_not_interrupt() {
        let at = |all: &[Source], held| choose(all, held, None, Some(CHROME));
        let music = source(SPOTIFY, true, 200.0, 1);
        assert_eq!(at(&[source(CHROME, true, 500.0, 2), music.clone()], Some(SPOTIFY)), Some(1));
        // One that begins takes over from a video, too.
        assert_eq!(at(&[source(CHROME, true, 500.0, 1), source(SPOTIFY, true, 200.0, 2)], Some(CHROME)), Some(1));
        // Of two that are no players the one that was heard stays.
        let both = [source(CHROME, true, 500.0, 2), source(PLAYER, true, 200.0, 1)];
        assert_eq!((at(&both, Some(PLAYER)), at(&both, None)), (Some(1), Some(0)));
        assert_eq!(at(&[source(CHROME, true, 20.0, 2), source(PLAYER, true, 200.0, 1)], Some(CHROME)), Some(1));
        // While the music rests a video is all there is.
        assert_eq!(at(&[source(CHROME, true, 20.0, 2), source(SPOTIFY, false, 200.0, 1)], Some(SPOTIFY)), Some(0));
    }

    #[test]
    fn what_rests_stays_until_something_plays() {
        let all = [source(CHROME, false, 500.0, 0), source(SPOTIFY, false, 200.0, 3)];
        assert_eq!(choose(&all, Some(SPOTIFY), None, Some(CHROME)), Some(1));
        assert_eq!(choose(&all, None, None, Some(CHROME)), Some(0));
        assert_eq!(choose(&all, None, None, None), Some(1));
        let ghost = source("Microsoft.ScreenSketch_8wekyb3d8bbwe!App", true, 9.0, 9);
        assert_eq!(choose(std::slice::from_ref(&ghost), None, None, Some(&ghost.app)), None);
        assert_eq!(choose(&[], None, None, None), None);
    }

    #[test]
    fn the_choice_of_the_user_counts_until_it_rests_and_another_begins() {
        let all = |chrome, spotify, began| [source(CHROME, chrome, 500.0, 1), source(SPOTIFY, spotify, 200.0, began)];
        assert_eq!(choose(&all(true, true, 2), Some(SPOTIFY), Some(CHROME), None), Some(0));
        assert!(still_wanted(&all(true, true, 9), CHROME, 3), "it plays");
        assert!(still_wanted(&all(false, true, 2), CHROME, 3), "nothing new began");
        assert!(!still_wanted(&all(false, true, 9), CHROME, 3));
        assert!(!still_wanted(&[], CHROME, 3));
    }
}
