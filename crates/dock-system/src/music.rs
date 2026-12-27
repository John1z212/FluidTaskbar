//! What is playing, whichever program plays it, as Windows shows it on its lock screen. Several
//! programs may play: it listens to the music, not to whatever began last.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    sync::Arc,
    time::{Duration, Instant, SystemTime},
};

use dock_core::{
    covers::{Shop, picture_in},
    media::{Kind, Source, choose, is_ghost, still_wanted},
    songs::same_artist,
    stain::dominant,
};
use windows::{
    Foundation::TypedEventHandler,
    Media::Control::{
        GlobalSystemMediaTransportControlsSession as Session,
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionMediaProperties as About,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    },
    Storage::Streams::DataReader,
    core::Result,
};

use crate::{
    com::aside,
    gpu::Pixels,
    programs::app_name,
    wallpaper::covering,
    watch::{Again, Watch},
    web,
};

/// The side of a cover in pixels: enough for the panel on a large screen.
const COVER: u32 = 288;
/// Larger files are not looked at.
const LARGEST: u64 = 16 << 20;
/// A program tells about one song in several pieces.
const SETTLE: Duration = Duration::from_millis(60);
/// How light the colour of a cover is at least, to be seen on dark glass.
const LIGHT: f32 = 0.66;
/// Some players change the title first, and the cover up to so many seconds later, or never.
const STALE: f64 = 2.2;
/// Without a cover for so long, there is none.
const BARE: f64 = 4.5;
/// The old cover stays for this long rather than nothing.
const FLASH: f64 = 1.0;
/// When it looks at the cover again, in seconds after the song began.
const AGAIN: [f64; 4] = [0.4, 1.05, 2.25, 4.55];

#[derive(Clone, Debug)]
pub struct Cover {
    /// The same for the same picture.
    pub print: u64,
    pub pixels: Arc<Pixels>,
    /// The liveliest colour in it. Red, green, blue.
    pub tone: [f32; 3],
    /// What it colours the glass with.
    pub dye: [f32; 3],
}

impl PartialEq for Cover {
    fn eq(&self, other: &Self) -> bool {
        self.print == other.print
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Track {
    pub title: String,
    pub artist: String,
    pub album: String,
    /// The id of the app that plays it.
    pub app: String,
    pub playing: bool,
    pub previous: bool,
    pub next: bool,
    /// Whether one can go to another place in it.
    pub seeks: bool,
    pub cover: Option<Cover>,
    /// Seconds. 0 if the program does not tell.
    pub length: f64,
    /// How far it was at that moment.
    pub position: (f64, Instant),
    /// How many seconds of it go by in one.
    pub rate: f64,
    /// Whether it comes from a browser, and whether it is only a clip, which nobody sings.
    pub web: bool,
    pub clip: bool,
    /// All programs that one can listen to, this one as well.
    pub sources: Vec<Player>,
}

/// A program that has something to play.
#[derive(Clone, Debug, PartialEq)]
pub struct Player {
    pub app: String,
    pub name: String,
    pub playing: bool,
}

impl Track {
    /// How far it is now, in seconds.
    pub fn now(&self) -> f64 {
        let (position, at) = self.position;
        let now = position + if self.playing { at.elapsed().as_secs_f64() * self.rate } else { 0.0 };
        if self.length > 0.0 { now.min(self.length) } else { now }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Wish {
    PlayPause,
    Next,
    Previous,
    /// To this second.
    Go(f64),
}

pub struct Players {
    manager: Manager,
    changes: [i64; 2],
    again: Again<Players>,
    all: Vec<Heard>,
    /// How many have begun to play so far.
    began: u64,
    /// The one it listens to, and the one the user chose, with how many had begun then.
    held: Option<String>,
    wanted: Option<(String, u64)>,
    names: HashMap<String, String>,
    pictures: Pictures,
}

pub fn watch_music(on: impl Fn(Option<Track>) + Send + 'static) -> Watch<Players> {
    let make = |again: &Again<Players>| {
        let manager = Manager::RequestAsync()?.join()?;
        let changes = [manager.CurrentSessionChanged(&looks(again))?, manager.SessionsChanged(&looks(again))?];
        Ok(Players {
            manager,
            changes,
            again: again.clone(),
            all: Vec::new(),
            began: 0,
            held: None,
            wanted: None,
            names: HashMap::new(),
            pictures: Pictures::default(),
        })
    };
    Watch::new("music", SETTLE, make, Players::look, on)
}

impl Watch<Players> {
    pub fn ask(&self, wish: Wish) {
        self.tell(move |players| {
            // The program tells what comes of it.
            if let Some(heard) = players.listens() {
                let _ = grant(&heard.session, wish);
            }
            false
        });
    }

    /// Listens to this program from now on.
    pub fn listen_to(&self, app: String) {
        self.tell(move |players| {
            players.wanted = Some((app, players.began));
            true
        });
    }
}

/// Has it look again, whatever Windows tells.
fn looks<A, B>(again: &Again<Players>) -> TypedEventHandler<A, B>
where
    A: windows::core::RuntimeType + 'static,
    B: windows::core::RuntimeType + 'static,
{
    let again = again.clone();
    TypedEventHandler::new(move |_, _| {
        again.look();
        Ok(())
    })
}

/// A program that may play, with what tells of its changes.
struct Heard {
    session: Session,
    app: String,
    about: i64,
    playback: i64,
    /// Only of the one that is listened to: some tell every second where they are.
    timeline: Option<i64>,
    playing: bool,
    began: u64,
}

impl Heard {
    fn new(session: Session, again: &Again<Players>) -> Result<Self> {
        let app = session.SourceAppUserModelId()?.to_string();
        let about = session.MediaPropertiesChanged(&looks(again))?;
        let playback = session.PlaybackInfoChanged(&looks(again))?;
        Ok(Self { session, app, about, playback, timeline: None, playing: false, began: 0 })
    }

    fn follow(&mut self, on: bool, again: &Again<Players>) {
        match self.timeline {
            None if on => self.timeline = self.session.TimelinePropertiesChanged(&looks(again)).ok(),
            Some(timeline) if !on => {
                let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
                self.timeline = None;
            }
            _ => {}
        }
    }

    /// What it plays, if it has anything to play. `None` as well if it is gone.
    fn source(&mut self, began: &mut u64) -> Option<Source> {
        let status = self.session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()?;
        // Between two songs it still plays.
        let playing = status == Status::Playing || status == Status::Changing && self.playing;
        if playing && !self.playing {
            *began += 1;
            self.began = *began;
        }
        self.playing = playing;
        if !matches!(status, Status::Playing | Status::Paused | Status::Changing) {
            return None;
        }
        // The rest is only asked of those that may play clips.
        let web = playing && Kind::of(&self.app) == Kind::Browser;
        let title = if web { self.title().unwrap_or_default() } else { String::new() };
        let length = if web { length_of(&self.session).unwrap_or(0.0) } else { 0.0 };
        Some(Source { app: self.app.clone(), playing, title, length, began: self.began })
    }

    fn title(&self) -> Result<String> {
        Ok(self.session.TryGetMediaPropertiesAsync()?.join()?.Title()?.to_string())
    }
}

impl Drop for Heard {
    fn drop(&mut self) {
        // The program may be gone already.
        let _ = self.session.RemoveMediaPropertiesChanged(self.about);
        let _ = self.session.RemovePlaybackInfoChanged(self.playback);
        if let Some(timeline) = self.timeline {
            let _ = self.session.RemoveTimelinePropertiesChanged(timeline);
        }
    }
}

impl Drop for Players {
    fn drop(&mut self) {
        let [current, all] = self.changes;
        let _ = self.manager.RemoveCurrentSessionChanged(current);
        let _ = self.manager.RemoveSessionsChanged(all);
    }
}

fn seconds(ticks: i64) -> f64 {
    ticks as f64 / 1e7
}

fn length_of(session: &Session) -> Result<f64> {
    let timeline = session.GetTimelineProperties()?;
    Ok(seconds(timeline.EndTime()?.Duration - timeline.StartTime()?.Duration).max(0.0))
}

fn grant(session: &Session, wish: Wish) -> Result<()> {
    match wish {
        Wish::PlayPause => session.TryTogglePlayPauseAsync()?,
        Wish::Next => session.TrySkipNextAsync()?,
        Wish::Previous => session.TrySkipPreviousAsync()?,
        Wish::Go(second) => session.TryChangePlaybackPositionAsync((second.max(0.0) * 1e7) as i64)?,
    };
    Ok(())
}

impl Players {
    /// The one it listens to.
    fn listens(&self) -> Option<&Heard> {
        self.all.iter().find(|heard| Some(&heard.app) == self.held.as_ref())
    }

    /// Follows those that came, and lets go of those that went.
    fn meet(&mut self) {
        // Without an answer everything stays as it is.
        let Ok(sessions) = self.manager.GetSessions() else { return };
        let sessions: Vec<Session> = sessions.into_iter().collect();
        self.all.retain(|heard| sessions.contains(&heard.session));
        for session in sessions {
            if !self.all.iter().any(|heard| heard.session == session) {
                self.all.extend(Heard::new(session, &self.again).ok());
            }
        }
    }

    fn look(&mut self) -> Option<Track> {
        self.meet();
        let began = &mut self.began;
        let sources: Vec<Source> = self.all.iter_mut().filter_map(|heard| heard.source(began)).collect();
        self.wanted.take_if(|(app, since)| !still_wanted(&sources, app, *since));
        let windows = self.manager.GetCurrentSession().and_then(|session| session.SourceAppUserModelId()).ok();
        let windows = windows.map(|app| app.to_string());
        let wanted = self.wanted.as_ref().map(|(app, _)| &**app);
        let chosen = choose(&sources, self.held.as_deref(), wanted, windows.as_deref()).map(|n| &sources[n]);
        self.held = chosen.map(|source| source.app.clone());
        for heard in &mut self.all {
            heard.follow(Some(&heard.app) == self.held.as_ref(), &self.again);
        }
        // A program that closes in between plays nothing any more.
        let track = chosen.and_then(|source| self.read(source, &sources).ok().flatten());
        if track.is_none() {
            self.pictures = Pictures::default();
        }
        track
    }

    fn read(&mut self, source: &Source, sources: &[Source]) -> Result<Option<Track>> {
        let Some(heard) = self.listens() else { return Ok(None) };
        let session = heard.session.clone();
        let info = session.GetPlaybackInfo()?;
        let about = session.TryGetMediaPropertiesAsync()?.join()?;
        let artist = [about.Artist()?, about.AlbumArtist()?].into_iter().find(|name| !name.is_empty());
        let (title, artist) = (about.Title()?.to_string(), artist.unwrap_or_default().to_string());
        if title.is_empty() && artist.is_empty() {
            return Ok(None);
        }
        let (controls, timeline, length) = (info.Controls()?, session.GetTimelineProperties()?, length_of(&session)?);
        // Most programs tell nothing about it, and some that it stands still.
        let rate = info.PlaybackRate().and_then(|rate| rate.Value()).ok().filter(|rate| (0.1..=16.0).contains(rate));
        let kind = Kind::of(&source.app);
        let song = Told { title, artist, album: about.AlbumTitle()?.to_string(), player: kind == Kind::Player };
        let cover = self.pictures.of(&song, &about, &self.again);
        let Told { title, artist, album, .. } = song;
        Ok(Some(Track {
            playing: source.playing,
            previous: controls.IsPreviousEnabled().unwrap_or(false),
            next: controls.IsNextEnabled().unwrap_or(false),
            seeks: length > 0.0 && controls.IsPlaybackPositionEnabled().unwrap_or(false),
            cover,
            app: source.app.clone(),
            length,
            position: (seconds(timeline.Position()?.Duration), told_at(timeline.LastUpdatedTime()?.UniversalTime)),
            rate: rate.unwrap_or(1.0),
            web: kind == Kind::Browser,
            clip: source.is_clip(false),
            sources: self.sources(sources),
            title,
            artist,
            album,
        }))
    }

    fn sources(&mut self, all: &[Source]) -> Vec<Player> {
        let mut list: Vec<Player> = Vec::new();
        for Source { app, playing, .. } in all.iter().filter(|source| !is_ghost(&source.app)) {
            match list.iter_mut().find(|known| known.app == *app) {
                Some(known) => known.playing |= playing,
                None => {
                    let own = || app.rsplit('\\').next().unwrap_or(app).trim_end_matches(".exe").to_string();
                    let name = self.names.entry(app.clone()).or_insert_with(|| app_name(app).unwrap_or_else(own));
                    list.push(Player { app: app.clone(), name: name.clone(), playing: *playing });
                }
            }
        }
        list
    }
}

/// What a player tells about a song.
#[derive(Clone, Debug, Default, PartialEq)]
struct Told {
    title: String,
    artist: String,
    album: String,
    /// Whether it is a program for music: only for those a cover is looked for elsewhere.
    player: bool,
}

/// The cover of the song that plays. Players often tell the title first, some never tell the
/// cover, and some leave that of the song before.
#[derive(Default)]
struct Pictures {
    song: Told,
    /// When it began. `None` before the first one.
    since: Option<Instant>,
    /// The last picture that was read, so that it is read once.
    read: (u64, Option<Cover>),
    /// The picture that was there before this song, and whose song that was.
    before: Option<(u64, Told)>,
    /// What was found elsewhere, `Some(None)` as long as it is not there.
    found: Option<Option<Cover>>,
    /// When it looks again.
    due: Option<Instant>,
}

/// What to do with the cover a player tells.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Doubt {
    Good,
    /// It may be the one of the song before: it shows, but another one may come.
    Wait,
    /// It is none, or that of another song.
    Bad,
}

/// `print` is that of the picture, 0 without one; `after` how many seconds the song has been on.
fn doubt(print: u64, before: Option<&(u64, Told)>, song: &Told, after: f64) -> Doubt {
    let old = before.filter(|(old, _)| *old == print).map(|(_, old)| old);
    match old {
        _ if print == 0 && after < FLASH => Doubt::Wait,
        _ if print == 0 => Doubt::Bad,
        None => Doubt::Good,
        Some(old) if !song.album.is_empty() && old.album == song.album => Doubt::Good,
        Some(_) if after < STALE => Doubt::Wait,
        // Songs of one artist may well have the same one.
        Some(old) if same_artist(&old.artist, &song.artist) => Doubt::Good,
        Some(_) => Doubt::Bad,
    }
}

impl Pictures {
    fn of(&mut self, song: &Told, about: &About, again: &Again<Players>) -> Option<Cover> {
        let now = Instant::now();
        if self.since.is_none() || self.song != *song {
            // The first song has none before it, and nothing to wait for.
            self.before = self.since.and(Some((self.read.0, self.song.clone())));
            (self.song, self.since, self.found, self.due) = (song.clone(), Some(now), None, None);
        }
        let after = self.since.map_or(0.0, |since| (now - since).as_secs_f64());
        let file = picture(about).ok();
        let print = file.as_ref().map_or(0, |file| fingerprint(file));
        let doubt = doubt(print, self.before.as_ref(), song, after);
        if print != 0 && self.read.0 != print {
            self.read = (print, file.and_then(|file| cover(&file, print)));
        }
        if doubt != Doubt::Good && after < BARE && self.due.is_none_or(|due| due <= now) {
            // The player may tell nothing when it comes.
            let next = AGAIN.iter().find(|at| **at > after).map(|at| Duration::from_secs_f64(at - after));
            self.due = next.map(|wait| now + wait);
            next.into_iter().for_each(|wait| again.look_in(wait));
        }
        match doubt {
            Doubt::Good | Doubt::Wait => self.read.1.clone(),
            Doubt::Bad => {
                if after >= BARE && self.found.is_none() && song.player {
                    self.found = Some(None);
                    find_cover(song.clone(), again.clone());
                }
                self.found.clone().flatten()
            }
        }
    }
}

fn cover(file: &[u8], print: u64) -> Option<Cover> {
    let pixels = covering(file, (COVER, COVER)).ok()?;
    Some(Cover { print, tone: tone(&pixels), dye: dye(&pixels), pixels: Arc::new(pixels) })
}

/// Looks for the cover of a song on the net. The services hear its title and its artist.
fn find_cover(song: Told, again: Again<Players>) {
    aside("cover", move || {
        let file = Shop::ALL.into_iter().find_map(|shop| {
            let (server, path) = shop.asks(&song.title, &song.artist)?;
            let answer = web::get((server, &path))?;
            let (server, path) = picture_in(shop, &answer, &song.title, &song.artist, &song.album)?;
            web::look_up((server, &path)).filter(|file| !file.is_empty())
        });
        if let Some(cover) = file.and_then(|file| cover(&file, fingerprint(&file))) {
            again.tell(move |players| {
                // Another song may be on by now.
                let same = players.pictures.song == song;
                if same {
                    players.pictures.found = Some(Some(cover));
                }
                same
            });
        }
    });
}

/// When the program said so, in ticks since 1601.
fn told_at(ticks: i64) -> Instant {
    const EPOCH: i64 = 116_444_736_000_000_000;
    let since = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let ago = (since.as_nanos() as i64 / 100 + EPOCH - ticks) as f64 / 1e7;
    // Some programs never say when.
    let ago = if (0.0..86_400.0).contains(&ago) { Duration::from_secs_f64(ago) } else { Duration::ZERO };
    Instant::now().checked_sub(ago).unwrap_or_else(Instant::now)
}

/// A number that is the same for the same picture, and never 0.
pub fn fingerprint(file: &[u8]) -> u64 {
    let mut hasher = DefaultHasher::new();
    file.hash(&mut hasher);
    hasher.finish().max(1)
}

fn dye(pixels: &Pixels) -> [f32; 3] {
    // One in some pixels is enough.
    let some = pixels.bgra.as_chunks::<4>().0.iter().step_by(7);
    dominant(some.map(|p| [p[2], p[1], p[0]].map(|part| f32::from(part) / 255.0)))
}

/// Every colour counts by how lively it is; a grey picture gives a light grey.
fn tone(pixels: &Pixels) -> [f32; 3] {
    let (mut sum, mut all) = ([0.0_f32; 3], 0.0);
    // One in some pixels is enough.
    for p in pixels.bgra.as_chunks::<4>().0.iter().step_by(7) {
        let c = [p[2], p[1], p[0]].map(|v| f32::from(v) / 255.0);
        let (least, most) = (c.into_iter().fold(1.0, f32::min), c.into_iter().fold(0.0, f32::max));
        let weight = (most - least).powi(2) + 1e-4;
        (0..3).for_each(|i| sum[i] += c[i] * weight);
        all += weight;
    }
    let mean = sum.map(|v| v / all.max(1e-6));
    let light = mean[0] * 0.30 + mean[1] * 0.59 + mean[2] * 0.11;
    // Towards white, so that it keeps its hue.
    let by = ((LIGHT - light) / (1.0 - light)).max(0.0);
    if light >= LIGHT { mean } else { mean.map(|v| v + (1.0 - v) * by) }
}

fn picture(about: &About) -> Result<Vec<u8>> {
    let stream = about.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = stream.Size()?.min(LARGEST) as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let mut file = vec![0; reader.LoadAsync(size)?.join()? as usize];
    reader.ReadBytes(&mut file)?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn a_song_goes_on_while_it_plays_and_not_past_its_end() {
        let at = Instant::now().checked_sub(Duration::from_secs(10)).unwrap();
        let track = |playing, length| Track {
            title: String::new(),
            artist: String::new(),
            app: String::new(),
            playing,
            previous: false,
            next: false,
            seeks: false,
            cover: None,
            album: String::new(),
            length,
            position: (30.0, at),
            rate: 1.0,
            web: false,
            clip: false,
            sources: Vec::new(),
        };
        assert!((track(true, 200.0).now() - 40.0).abs() < 0.5);
        assert_eq!((track(false, 200.0).now(), track(true, 35.0).now()), (30.0, 35.0));
        assert!(track(true, 0.0).now() > 39.0);
        // Twice as fast.
        let fast = Track { rate: 2.0, ..track(true, 200.0) };
        assert!((fast.now() - 50.0).abs() < 0.5);
    }

    #[test]
    fn a_cover_that_was_there_before_is_doubted() {
        let song = |artist: &str, album: &str| Told { artist: artist.into(), album: album.into(), ..Told::default() };
        let before = (7, song("Ca", "Đĩa"));
        let ask = |print, now: &Told, after| doubt(print, Some(&before), now, after);
        let (same, other, own) = (song("Ca", "Đĩa"), song("Khác", "Lạ"), song("Ca", "Lạ"));
        assert_eq!([0.0, 9.0].map(|after| ask(7, &same, after)), [Doubt::Good; 2]);
        assert_eq!([0.0, 9.0].map(|after| ask(7, &other, after)), [Doubt::Wait, Doubt::Bad]);
        assert_eq!([0.0, 9.0].map(|after| ask(7, &own, after)), [Doubt::Wait, Doubt::Good]);
        assert_eq!([0.0, 9.0].map(|after| ask(0, &same, after)), [Doubt::Wait, Doubt::Bad]);
        assert_eq!((ask(8, &other, 0.0), doubt(7, None, &other, 0.0)), (Doubt::Good, Doubt::Good));
    }

    #[test]
    fn a_cover_lends_its_liveliest_colour() {
        let of = |colours: &[[u8; 4]]| {
            let bgra = colours.iter().flat_map(|c| c.repeat(70)).collect();
            tone(&Pixels { width: 70, height: colours.len() as u32, bgra })
        };
        let [r, g, b] = of(&[[30, 30, 30, 255], [20, 40, 230, 255]]);
        assert!(r > g + 0.2 && r > b + 0.2, "{r} {g} {b}");
        let [r, g, b] = of(&[[20, 20, 20, 255]]);
        assert!((r - g).abs() < 0.01 && (g - b).abs() < 0.01 && (r - LIGHT).abs() < 0.01);
    }

    #[test]
    fn a_program_that_does_not_say_when_counts_from_now() {
        assert!(told_at(0).elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn it_tells_and_stops() {
        let (tell, told) = channel();
        let music = watch_music(move |track| tell.send(track.is_some()).unwrap_or(()));
        assert!(told.recv_timeout(Duration::from_secs(10)).is_ok());
        drop(music);
        while told.recv_timeout(Duration::from_secs(5)).is_ok() {}
    }
}
