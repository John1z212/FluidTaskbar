//! Runs what reads the computer and the net for the widgets, as long as something shows it, and
//! passes on what the user wants from it.

use std::{
    cell::Cell,
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Weak,
        atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    cities::zone,
    clock::day_at,
    rates::{COINS, Price, RATES, read_coins, read_rates},
    tray::{Click, Entry, Key, Tray},
    typing::Typing,
    waves::COLUMNS,
    weather::{EVERY, Match, Weather, city_path, read_matches, read_weather, weather_path},
    widgets::{City, Place, Widget, Widgets},
    wifi::Network,
};
use dock_system::{
    actions::open,
    bluetooth::{Paired, watch_friends},
    brightness::Brightness,
    busy::{Looks, watch_busy},
    claude_use,
    clipboard::{ClipWatch, read_copied},
    com::aside,
    icons,
    in_use::{Store, watch_in_use},
    keys::follow_tongue,
    language::{Language as Keyboard, Tongues, is_dark, languages, set_dark, watch_tongue},
    links::{Link, Links, Net, Radios, watch_links},
    log,
    lyrics::{Song, watch_lyrics},
    meters::{HeatMeter, Meters, NetSpeed, battery, machine},
    music::{Cover, Players, Track, Wish, fingerprint, watch_music},
    night::{is_warm, set_warm},
    plugged::{PlugWatch, Plugged},
    power::{Mode, can_rest, keep_awake, mode, set_mode},
    programs::{Program, name_of, program},
    recent::recent_items,
    sound::{Mixer, Sound, watch_mixer},
    state::{ahead, east, unix_now},
    stock,
    strays::{Stray, strays},
    tray::TrayWatch,
    watch::{Feed, Watch},
    waves::WaveWatch,
    web,
    wifi::{Air, Around, watch_air},
    window_list::{double_click, process_of},
};

use crate::{
    board::read_quiet,
    content::Content,
    news::{News, host, tell},
    page::id,
    shelf::Shelf,
    text_field::TextField,
    widgets::{Prices, Room, SMALL, Small, small_wide},
};

/// How often the load is read.
const BEAT: Duration = Duration::from_secs(2);
/// A song that is watched goes on every second.
const SONG_BEAT: Duration = Duration::from_secs(1);
/// Two readings are at least this far apart, however often something else is read.
const APART: Duration = Duration::from_millis(1500);
/// Programs have this long to show their small icons again before anybody looks who did not.
const ANSWERS: Duration = Duration::from_secs(10);
/// So many files are listed, and so many things that were plugged in.
const RECENT: usize = 25;
const PLUGGED: usize = 20;
const FORECAST: &str = "api.open-meteo.com";
const PLACES: &str = "geocoding-api.open-meteo.com";

/// Has the main loop do this, from any thread.
pub fn later(does: impl FnOnce(&mut Content) + Send + 'static) {
    tell(News::Widgets(Box::new(does)));
}

/// Reads something once, away from the main loop.
fn once<T: Send + 'static>(name: &str, read: impl FnOnce() -> T + Send + 'static, set: fn(&mut Shelf, T)) {
    aside(name, move || {
        let it = read();
        later(move |content| set(&mut content.shelf, it));
    });
}

/// Something that runs while it is wanted. What it still says after its end is not heard.
struct Reader<R>(Option<(R, Arc<()>)>);

impl<R> Default for Reader<R> {
    fn default() -> Self {
        Self(None)
    }
}

impl<R> Reader<R> {
    /// Returns whether it ended just now.
    fn want(&mut self, wanted: bool, make: impl FnOnce(Weak<()>) -> Option<R>) -> bool {
        if wanted && self.0.is_none() {
            let alive = Arc::new(());
            self.0 = make(Arc::downgrade(&alive)).map(|reader| (reader, alive));
        }
        !wanted && self.0.take().is_some()
    }

    fn get(&self) -> Option<&R> {
        self.0.as_ref().map(|(reader, _)| reader)
    }

    fn get_mut(&mut self) -> Option<&mut R> {
        self.0.as_mut().map(|(reader, _)| reader)
    }
}

/// What a reader calls with its news.
fn hears<T: Send + 'static>(alive: Weak<()>, set: fn(&mut Shelf, T)) -> impl Fn(T) + Send + Sync + 'static {
    move |news| {
        let alive = alive.clone();
        later(move |content| {
            if alive.strong_count() > 0 {
                set(&mut content.shelf, news);
            }
        });
    }
}

/// Asks for prices again and again.
fn prices(
    name: &'static str,
    from: (&'static str, &'static str),
    read: fn(&str) -> Option<Vec<Price>>,
    on: impl Fn(Option<Vec<Price>>) + Send + 'static,
) -> Feed<()> {
    Feed::new(name, Some(()), true, move |()| {
        let answer = web::get(from).and_then(|answer| read(&answer));
        let came = answer.is_some();
        on(answer);
        came
    })
}

/// Without an answer the old prices stay, with the time they are from.
fn renew(known: &mut Prices, news: Option<Vec<Price>>) {
    match news {
        Some(list) => *known = Prices { list, at: unix_now(), lost: false },
        None => known.lost = true,
    }
}

/// What of the widgets an open panel shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Seen {
    pub widget: Option<Widget>,
    pub room: Room,
    /// Whether it is that of the small icons, or that of the widgets.
    pub tray: bool,
    pub store: bool,
    /// Nobody can see the dock.
    pub away: bool,
}

#[derive(Default)]
pub struct Readers {
    meters: Reader<Meters>,
    net: Reader<NetSpeed>,
    heat: Reader<HeatMeter>,
    busy: Reader<Watch<Looks>>,
    mixer: Reader<Watch<Mixer>>,
    links: Reader<Watch<Radios>>,
    air: Reader<Watch<Air>>,
    friends: Reader<Watch<Paired>>,
    sound: Reader<Sound>,
    light: Reader<Brightness>,
    music: Reader<Watch<Players>>,
    lyrics: Reader<Feed<Song>>,
    waves: Reader<WaveWatch>,
    weather: Reader<Feed<City>>,
    /// Whose weather is asked for, and when it last came.
    city: Option<City>,
    weather_at: Option<Instant>,
    rates: Reader<Feed<()>>,
    coins: Reader<Feed<()>>,
    clips: Reader<ClipWatch>,
    plugs: Reader<PlugWatch>,
    in_use: Reader<Watch<Store>>,
    tongues: Reader<Watch<Tongues>>,
    /// The window in use, for those who ask what it writes with. 0 if there is none.
    front: Arc<AtomicIsize>,
    tray: Reader<TrayWatch>,
    icons: icons::Small,
    /// Icons that are there, of programs that say nothing of them.
    strays: Vec<Stray>,
    /// The file and the name of the program each of its windows belongs to; empty while that
    /// is looked for.
    names: HashMap<u32, (String, String)>,
    /// The last small icon that was clicked, and when.
    clicked: Option<(Key, Instant)>,
    /// Somebody looks at the small icons: every change counts.
    looks: Arc<AtomicBool>,
    /// Whether the use of Claude Code is being read.
    counts_claude: bool,
    /// When something was last measured.
    read_at: Option<Instant>,
    /// Those that something shows now, and what an open panel shows.
    shown: Vec<Widget>,
    seen: Seen,
}

/// The small icon of the dock itself, which no taskbar needs to hear of.
pub const OWN: Key = Key::Guid(*b"the dock's own i");

fn own() -> Entry {
    Entry { key: OWN, window: 0, id: 0, callback: 0, icon: icons::own(), tip: String::new(), hidden: false, version: 0 }
}

impl Readers {
    /// The small icons there are now, the strays last.
    fn entries(&self) -> Vec<Entry> {
        let Some(tray) = self.tray.get() else { return vec![own()] };
        let (mut all, told) = (tray.entries(), tray.keys());
        let strays = self.strays.iter().filter(|stray| !told.contains(&stray.entry.key) && stray.is_there());
        all.extend(strays.map(|stray| stray.entry.clone()));
        all.push(own());
        all
    }
}

impl Shelf {
    /// Starts what is needed now and ends what no longer is. `dyes`: a cover colours the glass.
    pub fn want(&mut self, widgets: &Widgets, seen: Seen, dyes: bool) {
        use Widget::{
            Bin, Cities, Claude, Clips, Coins, Devices, Disks, Files, InUse, Language, Lyrics, Music, Power, Quick,
            Rates, Recent, System, Title, Waves,
        };
        let on = |widget| widgets.place(widget) != Place::Off;
        let needs = |widget: Widget| match widgets.place(widget) {
            Place::Dock => true,
            Place::Drawer if seen.store => true,
            _ => seen.widget == Some(widget),
        };
        // What was switched on by a widget that is gone could not be switched off again.
        if self.known.awake && !on(Quick) {
            self.stay_awake(false);
        }
        let shown = Widget::ALL.iter().copied().filter(|widget| needs(*widget)).collect();
        let was = std::mem::replace(&mut self.readers.shown, shown);
        let opened = seen.widget.filter(|_| seen.widget != self.readers.seen.widget);
        let entered = seen.room != self.readers.seen.room;
        let was_open = &self.readers.seen;
        let looked_in = seen.tray && !was_open.tray || seen.store && !was_open.store;
        self.readers.seen = seen;
        if cfg!(test) {
            return;
        }
        let shown = self.readers.shown.iter().copied();
        let new: Vec<Widget> = shown.filter(|widget| opened == Some(*widget) || !was.contains(widget)).collect();
        let begins = |widget| new.contains(&widget);
        let (known, readers) = (&mut self.known, &mut self.readers);
        if begins(Recent) {
            once("recent files", || recent_items(RECENT), |shelf, files| shelf.known.recent = files);
        }
        if begins(Cities) {
            let cities: Vec<String> = known.things.cities.iter().map(|city| city.it.clone()).collect();
            once("zones", move || zones(cities), |shelf, zones| shelf.known.zones = zones);
        }
        self.titles |= begins(Title);
        if begins(Power) {
            known.sleeps = can_rest().0;
        }
        if begins(Quick) {
            known.dark = is_dark();
            // One thread for all: to begin one takes up to a millisecond of the first frame.
            aside("switches", || {
                let (warm, mode) = (is_warm(), mode());
                later(move |content| (content.shelf.known.warm, content.shelf.known.mode) = (warm, mode));
                read_quiet();
            });
        }
        if begins(System) && known.machine == Default::default() {
            once("machine", machine, |shelf, machine| shelf.known.machine = machine);
        }
        if begins(Language) {
            once("languages", languages, |shelf, all| shelf.known.languages = all);
        }
        let front = readers.front.clone();
        let tongues = |alive| {
            Some(watch_tongue(
                front,
                hears(alive, |shelf, now| {
                    shelf.known.tongue = Some(now);
                    // It was set up a moment ago.
                    if shelf.known.languages.iter().all(|one| one.layout != now.layout) {
                        once("languages", languages, |shelf, all| shelf.known.languages = all);
                    }
                }),
            ))
        };
        if readers.tongues.want(needs(Language) && !seen.away, tongues) {
            known.tongue = None;
        }
        follow_tongue(readers.tongues.get().is_some());
        if begins(Language) {
            readers.tongues.get().into_iter().for_each(Watch::look);
        }
        if begins(Disks) || begins(Bin) {
            let read = || {
                let disks = stock::disks();
                (stock::thrown(&disks), disks)
            };
            once("disks", read, |shelf, (thrown, disks)| {
                if thrown != shelf.known.thrown {
                    shelf.known.weight = None;
                }
                (shelf.known.thrown, shelf.known.disks) = (thrown, disks);
            });
        }
        if opened == Some(Bin) {
            once("bin", stock::weigh_bin, |shelf, weight| shelf.known.weight = weight);
        }
        if begins(Files) {
            let files: Vec<PathBuf> = known.things.files.iter().map(|file| file.it.clone()).collect();
            // A disk that sleeps or is far away may take seconds.
            let gone = move || files.into_iter().filter(|file| !file.exists()).collect::<Vec<_>>();
            once("files", gone, |shelf, gone| shelf.known.missing = gone);
        }
        if begins(Claude) && !readers.counts_claude {
            if let Some(home) = claude_use::home() {
                readers.counts_claude = true;
                let (used, folder) = (known.claude.clone().unwrap_or_default(), self.folder.clone());
                let read = move || {
                    let (east, kept) = (east(), folder.map(|folder| folder.join("claude.json")));
                    claude_use::count(&home, kept.as_deref(), used, day_at(unix_now(), east), east)
                };
                once("use of Claude Code", read, |shelf, used| {
                    (shelf.known.claude, shelf.readers.counts_claude) = (Some(used), false);
                });
            } else {
                known.claude = Some(Default::default());
            }
        }
        if readers.meters.want(needs(System), |_| Some(Meters::default())) {
            known.readings = Default::default();
        }
        let net = |_| {
            // Or it would say for a while that there is no network.
            let mut net = NetSpeed::default();
            net.read().into_iter().for_each(|both| known.flow.add(both));
            Some(net)
        };
        if readers.net.want(needs(Widget::Net), net) {
            known.flow = Default::default();
        }
        let measured = seen.widget == Some(System);
        if readers.heat.want(measured, |_| Some(HeatMeter::default())) {
            known.heat = Default::default();
        }
        let busy = |alive| Some(watch_busy(hears(alive, |shelf, busy| shelf.known.busy = busy)));
        if readers.busy.want(measured, busy) {
            known.busy = Default::default();
        }
        let mix = |alive| Some(watch_mixer(hears(alive, |shelf, mix| shelf.known.mix = mix)));
        if readers.mixer.want(seen.widget == Some(Quick), mix) {
            known.mix = Default::default();
        }
        if opened == Some(Quick) || entered && seen.room == Room::Sound {
            readers.mixer.get().into_iter().for_each(|mixer| mixer.look_at_all());
        }
        // The words go with a song, and the waves tell its name.
        let music = needs(Music) || needs(Lyrics) || seen.widget == Some(Waves) || dyes && !seen.away;
        if readers.music.want(music, |alive| Some(watch_music(hears(alive, Shelf::plays)))) {
            known.track = None;
        }
        let words = |alive| Some(watch_lyrics(hears(alive, |shelf, found| shelf.known.lyrics = Some(found))));
        if readers.lyrics.want(needs(Lyrics), words) {
            known.lyrics = None;
        }
        if begins(Lyrics) {
            readers.find_words(known.track.as_ref());
        }
        let waves = |alive| Some(WaveWatch::new(hears(alive, |shelf, waves| shelf.known.waves = waves)));
        if readers.waves.want(needs(Waves) && !seen.away, waves) {
            known.waves = [0.0; COLUMNS];
        }
        let rates = |alive| {
            let on = hears(alive, |shelf, news| renew(&mut shelf.known.rates, news));
            Some(prices("rates", RATES, read_rates, on))
        };
        if readers.rates.want(on(Rates), rates) {
            known.rates = Default::default();
        }
        let coins = |alive| {
            let on = hears(alive, |shelf, news| renew(&mut shelf.known.coins, news));
            Some(prices("coins", COINS, read_coins, on))
        };
        if readers.coins.want(on(Coins), coins) {
            known.coins = Default::default();
        }
        let no = |e: &windows::core::Error| log!("dock: Windows does not tell a widget its news: {e}");
        if readers.clips.want(on(Clips), |_| ClipWatch::new(host()).inspect_err(no).ok()) {
            known.clips.clear();
        }
        if readers.plugs.want(on(Devices), |_| PlugWatch::new(host()).inspect_err(no).ok()) {
            known.plugged.clear();
        }
        let in_use = |alive| Some(watch_in_use(hears(alive, |shelf, now| shelf.known.in_use = now)));
        if readers.in_use.want(on(InUse), in_use) {
            known.in_use = Default::default();
        }
        readers.looks.store(seen.tray || !widgets.tray.is_empty(), Relaxed);
        if known.kept != widgets.tray {
            known.kept.clone_from(&widgets.tray);
            known.tray.iter_mut().for_each(|small| small.kept = known.kept.contains(&small.program));
        }
        let looks = readers.looks.clone();
        let tray = |alive| {
            let (changed, was) = (hears(alive, |shelf, ()| shelf.read_tray()), Cell::new(0));
            let heard = move |tray: &Tray| {
                let count = tray.entries.iter().filter(|entry| !entry.hidden).count();
                // Some show how things go with a new picture several times a second.
                if was.replace(count) != count || looks.load(Relaxed) {
                    changed(());
                }
            };
            once("strays", || thread::sleep(ANSWERS), |shelf, ()| shelf.look_for_strays());
            TrayWatch::new(heard, |window, said| tell(News::Said(window, said)))
        };
        // Even while nobody looks: apps tell there how far something is.
        readers.tray.want(true, tray);
        let quick = needs(Quick);
        readers.links.want(quick, |alive| Some(watch_links(hears(alive, Shelf::linked))));
        readers.light.want(quick, |_| Brightness::new());
        let air = |alive| Some(watch_air(hears(alive, Shelf::surrounded)));
        if readers.air.want(seen.room == Room::Wifi, air) {
            known.around = Default::default();
        }
        let friends = |alive| {
            Some(watch_friends(hears(alive, |shelf, friends| {
                (shelf.known.friends, shelf.calls) = (Some(friends), None);
            })))
        };
        // Its door says which one is there.
        if readers.friends.want(seen.widget == Some(Quick), friends) {
            known.friends = None;
        }
        readers.sound.want(quick, |alive| {
            let on = hears(alive, |shelf, another| {
                if another {
                    shelf.readers.sound.get_mut().into_iter().for_each(Sound::renew);
                }
                shelf.known.volume = shelf.readers.sound.get().and_then(Sound::get);
            });
            Sound::new(on).inspect_err(no).ok()
        });
        // Without a city nothing is asked.
        let city = widgets.city.as_ref().filter(|_| needs(Widget::Weather));
        if readers.city.as_ref() != city {
            readers.city = city.cloned();
            (known.weather, readers.weather_at) = (None, None);
            readers.weather.get().into_iter().for_each(|feed| feed.turn_to(city.cloned()));
        }
        readers.weather.want(city.is_some(), |alive| {
            let on = hears(alive, |shelf, (city, weather)| shelf.forecast(&city, weather));
            Some(Feed::new("weather", city.cloned(), true, move |city: &City| {
                let weather = web::get((FORECAST, &weather_path(city))).and_then(|answer| read_weather(&answer));
                let came = weather.is_some();
                on((city.clone(), weather));
                came
            }))
        });
        if looked_in {
            self.read_tray();
            self.look_for_strays();
        }
        if begins(Quick) {
            self.look();
        }
    }

    /// The keys go to this window now.
    pub fn follow_front(&mut self, front: Option<WindowId>) {
        let front = front.unwrap_or(0);
        if self.readers.front.swap(front, Relaxed) != front {
            self.look_at_tongue();
        }
    }

    pub fn look_at_tongue(&self) {
        self.readers.tongues.get().into_iter().for_each(Watch::look);
    }

    /// `front`: the window that is to write with it.
    pub fn speak(&self, front: Option<WindowId>, language: &Keyboard) {
        if let (Some(tongues), Some(window)) = (self.readers.tongues.get(), front.filter(|id| *id != 0)) {
            tongues.speak(window, language.clone());
        }
    }

    pub fn write(&self, front: Option<WindowId>, typing: Typing) {
        if let (Some(tongues), Some(window)) = (self.readers.tongues.get(), front.filter(|id| *id != 0)) {
            tongues.write(window, typing);
        }
    }

    /// What an open panel showed the last time `want` was called.
    pub fn seen(&self) -> Seen {
        self.readers.seen
    }

    fn shows(&self, widget: Widget) -> bool {
        self.readers.shown.contains(&widget)
    }

    /// How soon `tick` is wanted. `None` if nothing has to be read again and again.
    pub fn next_beat(&self) -> Option<Duration> {
        let (known, open) = (&self.known, self.readers.seen.widget);
        if self.readers.seen.away {
            return None;
        }
        // Clocks that go on every second somebody sees.
        let clocks = [(Widget::Timer, &known.timer), (Widget::Pomodoro, &known.pomodoro.clock)];
        let down = clocks.into_iter().filter(|(widget, clock)| clock.runs() && self.shows(*widget));
        let down = down.filter_map(|(_, clock)| clock.left(known.now));
        let off = known.off.filter(|_| known.ends());
        let off = off.map(|(at, _)| (at - known.now).max(0.0));
        let watch = known.stopwatch.runs() && self.shows(Widget::Stopwatch);
        let up = watch.then(|| 1.0 - known.stopwatch.time(known.now).fract());
        let line = known.next_line().filter(|_| self.shows(Widget::Lyrics));
        let next = down.chain(off).map(f64::fract).chain(up).chain(line).reduce(f64::min);
        if let Some(next) = next {
            // A little late rather than a little early, or it would have to wait twice.
            return Some(Duration::from_secs_f64(next.clamp(0.0, 1.0) + 0.012));
        }
        let plays = known.track.as_ref().is_some_and(|track| track.playing);
        if plays && matches!(open, Some(Widget::Music | Widget::Waves)) {
            return Some(SONG_BEAT);
        }
        let read = [Widget::System, Widget::Net, Widget::Language, Widget::Title];
        let reads = read.into_iter().any(|widget| self.shows(widget));
        let looks = self.readers.seen.tray || self.readers.seen.store;
        (reads || looks || open == Some(Widget::Quick)).then_some(BEAT)
    }

    /// Reads what does not tell of itself.
    pub fn tick(&mut self) {
        if self.readers.read_at.is_none_or(|at| at.elapsed() > APART) {
            self.readers.read_at = Some(Instant::now());
            self.measure();
        }
        self.titles |= self.shows(Widget::Title);
        self.look_at_tongue();
        // A program that crashed cannot take its icon away.
        if self.readers.seen.tray && self.readers.entries().len() != self.known.tray.len() {
            self.read_tray();
        }
        self.look();
    }

    fn measure(&mut self) {
        let (known, readers) = (&mut self.known, &mut self.readers);
        readers.meters.get_mut().into_iter().for_each(|meters| known.readings.add(meters.read()));
        if let Some(net) = readers.net.get_mut() {
            match net.read() {
                Some(both) => known.flow.add(both),
                None => known.flow.list.clear(),
            }
        }
        readers.busy.get().into_iter().for_each(|busy| busy.look());
        if let Some(meter) = readers.heat.get_mut() {
            known.heat = meter.read();
        }
        if readers.seen.room == Room::Sound {
            readers.mixer.get().into_iter().for_each(|mixer| mixer.look_at_all());
        }
    }

    /// When the computer was plugged in or unplugged, and now and then.
    pub fn look(&mut self) {
        let (known, readers) = (&mut self.known, &self.readers);
        if readers.links.get().is_some() {
            known.battery = battery();
            known.brightness = readers.light.get().and_then(Brightness::get);
        }
        if readers.sound.get().is_some() {
            known.volume = readers.sound.get().and_then(Sound::get);
        }
    }

    /// Once a minute.
    pub fn minute(&mut self) {
        // Another country, or summer time.
        self.known.east = east();
        let (readers, minute) = (&mut self.readers, (unix_now() / 60.0) as i64);
        readers.mixer.get().into_iter().for_each(|mixer| mixer.look_at_mic());
        // The signal of the Wi-Fi gets stronger and weaker without a word.
        readers.links.get().into_iter().for_each(|links| links.look());
        // `want` reads those again that are not among the shown.
        readers.shown.retain(|widget| match widget {
            Widget::Disks | Widget::Bin => false,
            // Claude Code may be at work, and somewhere summer time may begin.
            Widget::Claude => minute % 5 != 0,
            Widget::Cities => minute % 60 != 0,
            _ => true,
        });
        self.look();
    }

    /// Somebody looks at the dock again.
    pub fn back(&mut self) {
        // What the computer did meanwhile is nobody's concern.
        self.readers.meters.get_mut().into_iter().for_each(|meters| _ = meters.read());
        self.readers.net.get_mut().into_iter().for_each(|net| _ = net.read());
        self.minute();
        let old = |prices: &Prices| unix_now() - prices.at > EVERY.as_secs_f64();
        self.ask_again(self.readers.weather_at.is_none_or(|at| at.elapsed() > EVERY), old);
    }

    fn ask_again(&self, weather: bool, prices: impl Fn(&Prices) -> bool) {
        let readers = &self.readers;
        readers.weather.get().into_iter().filter(|_| weather).for_each(Feed::again);
        readers.rates.get().into_iter().filter(|_| prices(&self.known.rates)).for_each(Feed::again);
        readers.coins.get().into_iter().filter(|_| prices(&self.known.coins)).for_each(Feed::again);
    }

    /// Reads this one again with the next `want`.
    pub fn read_again(&mut self, widget: Widget) {
        self.readers.shown.retain(|shown| *shown != widget);
    }

    fn linked(&mut self, links: Links) {
        let had = std::mem::replace(&mut self.known.links, links);
        if had.net == Net::None && self.known.links.net != Net::None {
            self.ask_again(self.known.lost, |prices| prices.lost);
        }
    }

    fn plays(&mut self, track: Option<Track>) {
        self.known.track = track;
        match &self.known.track {
            // Nobody sings a clip, and what is in its title is for nobody.
            Some(track) if track.clip => self.known.lyrics = Some((song_of(track), None)),
            track => self.readers.find_words(track.as_ref()),
        }
    }

    fn forecast(&mut self, city: &City, weather: Option<Weather>) {
        // The answer for another city may come late.
        if self.readers.city.as_ref() == Some(city) {
            self.known.lost = weather.is_none();
            if weather.is_some() {
                (self.known.weather, self.readers.weather_at) = (weather, Some(Instant::now()));
            }
        }
    }

    /// Looks for the places of the name that was typed.
    pub fn find(&mut self) {
        (self.asked, self.cities) = (true, None);
        let name = self.field.text().trim().to_string();
        if !cfg!(test) {
            let read = move || {
                let found = web::get((PLACES, &city_path(&name))).and_then(|answer| read_matches(&answer));
                (name, found)
            };
            once("cities", read, Shelf::found);
        }
    }

    pub fn found(&mut self, (name, found): (String, Option<Vec<Match>>)) {
        // Another name may have been typed since.
        if name == self.field.text().trim() {
            self.cities = Some((name, found));
        }
    }

    /// Something was copied.
    pub fn read_clip(&self) {
        if let Some((_, alive)) = &self.readers.clips.0 {
            let on = hears(Arc::downgrade(alive), |shelf, (text, cut): (String, bool)| shelf.clipped(&text, cut));
            read_copied(move |text, cut| on((text, cut)));
        }
    }

    pub fn clipped(&mut self, text: &str, cut: bool) {
        let (known, open) = (&mut self.known, self.readers.seen.widget == Some(Widget::Clips));
        let same = known.clips.list().iter().find(|clip| clip.text == text.replace("\r\n", "\n"));
        // One that was just taken from the open list stays where it is.
        let taken = same.is_some_and(|clip| known.copied == Some(id(("widget page", ("clip", clip.id)))));
        if !(open && taken) {
            known.clips.add(text, cut);
            known.copied = known.copied.filter(|_| !open);
        }
    }

    pub fn plugged(&mut self, device: Plugged) {
        self.known.plugged.insert(0, (device, unix_now()));
        self.known.plugged.truncate(PLUGGED);
    }

    /// Some programs showed their small icon before the dock came, and do not do it again.
    fn look_for_strays(&self) {
        let Some(tray) = self.readers.tray.get() else { return };
        let known = tray.keys();
        let look = move || {
            let found = strays(&known);
            // Some only missed the question. Those that answer now are strays no longer.
            found.iter().for_each(Stray::ask);
            found
        };
        once("strays", look, |shelf, found| {
            shelf.readers.strays = found;
            shelf.read_tray();
        });
    }

    pub fn read_tray(&mut self) {
        let entries = self.readers.entries();
        // Pictures are only read for somebody who looks.
        let looks = self.readers.looks.load(Relaxed);
        let (scale, icons) = (self.scale, &mut self.readers.icons);
        let strays = &self.readers.strays;
        let mut picture = |entry: &Entry| {
            let side = (SMALL * scale).round() as u32;
            let pixels = match strays.iter().find(|stray| entry.callback == 0 && stray.entry.key == entry.key) {
                Some(stray) => stray.picture.clone()?.within(side),
                None => icons.picture(entry.icon, side)?,
            };
            Some(Cover { print: fingerprint(&pixels.bgra), pixels: Arc::new(pixels), tone: [0.0; 3], dye: [0.0; 3] })
        };
        for stray in strays.iter().filter(|stray| entries.iter().any(|entry| entry.key == stray.entry.key)) {
            let file = stray.exe.rsplit('\\').next().unwrap_or_default().to_lowercase();
            self.readers.names.insert(stray.entry.window, (file, stray.name.clone()));
        }
        let names = &mut self.readers.names;
        // The first is how the settings know it, whatever the file is called.
        names.insert(0, ("dock.exe".into(), "FluidTaskbar".into()));
        names.retain(|window, _| entries.iter().any(|entry| entry.window == *window));
        let mut new = Vec::new();
        for entry in &entries {
            names.entry(entry.window).or_insert_with(|| {
                new.push(entry.window);
                Default::default()
            });
        }
        if !new.is_empty() {
            // The names lie in the files of the programs, which can take a while.
            aside("names", move || {
                let named = new.into_iter().map(|window| {
                    let Program { exe, app_id } = program(process_of(window as isize));
                    let file = exe.rsplit('\\').next().unwrap_or_default().to_lowercase();
                    // What Windows itself shows there says more than the name of its shell.
                    let name = if file == "explorer.exe" { String::new() } else { name_of(app_id.as_deref(), &exe) };
                    (window, (file, name))
                });
                let named: Vec<_> = named.collect();
                later(move |content| {
                    content.shelf.readers.names.extend(named);
                    content.shelf.read_tray();
                });
            });
        }
        let small = |entry: Entry| {
            let (file, name) = self.readers.names.get(&entry.window).cloned().unwrap_or_default();
            // Its shell has several of them.
            let program = if file == "explorer.exe" { format!("{file} {}", entry.id) } else { file };
            let kept = !program.is_empty() && self.known.kept.contains(&program);
            let picture = if looks { picture(&entry) } else { None };
            let wide = picture.as_ref().map_or(0.0, |picture| small_wide(picture.pixels.width, scale));
            Small { entry, picture, wide, name, program, kept }
        };
        self.known.tray = entries.into_iter().map(small).collect();
    }

    /// Tells a program that its small icon was clicked.
    pub fn click_tray(&mut self, key: Key, click: Click) {
        let twice = self.readers.clicked.take().is_some_and(|(last, at)| last == key && at.elapsed() < double_click());
        let click = if twice && click == Click::Left { Click::Twice } else { click };
        self.readers.clicked = (click == Click::Left).then(|| (key, Instant::now()));
        // Nobody knows how to tell such a program of a click; its window is what most show then.
        if let Some(stray) = self.readers.strays.iter().find(|stray| stray.entry.key == key)
            && self.readers.tray.get().is_none_or(|tray| !tray.keys().contains(&key))
        {
            if click != Click::Twice {
                open(&stray.target, |_| {});
            }
        } else if let Some(tray) = self.readers.tray.get() {
            tray.entries().iter().filter(|entry| entry.key == key).for_each(|entry| tray.click(entry, click));
        }
    }

    pub fn ask_music(&mut self, wish: Wish) {
        self.readers.music.get().into_iter().for_each(|music| music.ask(wish));
        if let Some(track) = self.known.track.as_mut().filter(|_| wish == Wish::PlayPause) {
            // The answer takes a moment; the button must not.
            track.position = (track.now(), Instant::now());
            track.playing = !track.playing;
        }
    }

    /// Listens to another of the programs that play something.
    pub fn listen_to(&self, app: String) {
        self.readers.music.get().into_iter().for_each(|music| music.listen_to(app.clone()));
    }

    /// Goes to this part of the song, from 0 to 1.
    pub fn go(&mut self, along: f64) {
        if let Some(track) = self.known.track.as_mut().filter(|track| along.is_finite() && track.length > 0.0) {
            let to = track.length * along.clamp(0.0, 1.0);
            track.position = (to, Instant::now());
            self.readers.music.get().into_iter().for_each(|music| music.ask(Wish::Go(to)));
        }
    }

    /// Switches the Wi-Fi or the Bluetooth. Windows says so itself when that is done.
    pub fn turn(&mut self, link: Link, on: bool) {
        self.readers.links.get().into_iter().for_each(|links| links.turn(link, on));
        match link {
            Link::Wifi => self.known.links.wifi = Some(on),
            Link::Bluetooth => self.known.links.bluetooth = Some(on),
        }
    }

    /// Has every radio be silent, or turns those on again that it silenced: all if it was not this
    /// that did it.
    pub fn fly(&mut self, on: bool) {
        let links = &self.known.links;
        let radios = [(Link::Wifi, links.wifi), (Link::Bluetooth, links.bluetooth)];
        let grounded = std::mem::replace(&mut self.grounded, radios.map(|(_, now)| on && now == Some(true)));
        for ((link, now), was) in radios.into_iter().zip(grounded) {
            let turns = if on { now == Some(true) } else { now.is_some() && (was || grounded == [false; 2]) };
            if turns {
                self.turn(link, !on);
            }
        }
    }

    pub fn set_mode(&mut self, to: Mode) {
        self.known.mode = Some(to);
        let set = move || {
            set_mode(to);
            mode()
        };
        if !cfg!(test) {
            once("power mode", set, |shelf, mode| shelf.known.mode = mode);
        }
    }

    pub fn set_warm(&mut self, on: bool) {
        self.known.warm = Some(on);
        let set = move || {
            set_warm(on);
            is_warm()
        };
        if !cfg!(test) {
            once("night light", set, |shelf, warm| shelf.known.warm = warm);
        }
    }

    fn surrounded(&mut self, around: Around) {
        // One that Windows knew has another password now, or this was the wrong one.
        if let Some((id, true)) = around.failed.as_ref().filter(|_| around.failed != self.known.around.failed) {
            (self.picked, self.field) = (Some(id.clone()), TextField::secret());
        }
        self.known.around = around;
    }

    pub fn join(&mut self, network: Network, password: Option<String>) {
        (self.known.around.joining, self.known.around.failed) = (Some(network.id.clone()), None);
        self.readers.air.get().into_iter().for_each(|air| air.join(network.clone(), password.clone()));
    }

    /// Leaves the network that is joined, for ever if it is to be forgotten.
    pub fn leave_network(&mut self, forgets: bool) {
        let Some(air) = self.readers.air.get() else { return };
        let known = self.known.around.list.iter().find(|one| one.on).and_then(|one| one.known.as_deref());
        match known.filter(|_| forgets) {
            Some(known) => air.forget(known),
            None => air.leave(),
        }
    }

    /// Whether Windows joins the network that is joined by itself from now on.
    pub fn set_auto(&mut self, auto: bool) {
        let known = self.known.around.list.iter().find(|one| one.on).and_then(|one| one.known.as_deref());
        if let (Some(air), Some(known)) = (self.readers.air.get(), known) {
            air.set_auto(known, auto);
        }
    }

    /// Connects a Bluetooth device, or lets it go.
    pub fn connect(&mut self, device: u128, on: bool) {
        self.calls = Some((device, on));
        self.readers.friends.get().into_iter().for_each(|friends| friends.connect(device, on));
    }

    pub fn set_volume(&mut self, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        self.readers.sound.get().into_iter().for_each(|sound| sound.set(volume));
        if let Some((now, muted)) = &mut self.known.volume {
            (*now, *muted) = (volume, *muted && volume <= 0.0);
        }
    }

    pub fn mute(&mut self, on: bool) {
        self.readers.sound.get().into_iter().for_each(|sound| sound.mute(on));
        self.known.volume = self.known.volume.map(|(volume, _)| (volume, on));
    }

    pub fn set_brightness(&mut self, percent: u8) {
        // Black is of no use to anybody, and hard to come back from.
        let percent = percent.clamp(5, 100);
        if self.known.brightness.is_some_and(|now| now != percent) {
            self.known.brightness = Some(percent);
            if let Some(Err(e)) = self.readers.light.get().map(|light| light.set(percent)) {
                log!("dock: the brightness could not be set: {e}");
            }
        }
    }

    pub fn set_voice(&mut self, exe: &str, volume: f32) {
        let volume = volume.clamp(0.0, 1.0);
        if let Some(voice) = self.known.mix.voices.iter_mut().find(|voice| voice.exe == exe) {
            (voice.volume, voice.muted) = (volume, voice.muted && volume <= 0.0);
        }
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.set(exe, volume));
    }

    pub fn mute_voice(&mut self, exe: &str, on: bool) {
        self.known.mix.voices.iter_mut().filter(|voice| voice.exe == exe).for_each(|voice| voice.muted = on);
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.mute(exe, on));
    }

    pub fn choose_output(&mut self, id: &str) {
        self.known.mix.outputs.iter_mut().for_each(|output| output.on = output.id == id);
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.choose(id));
    }

    pub fn choose_input(&mut self, id: &str) {
        self.known.mix.inputs.iter_mut().for_each(|input| input.on = input.id == id);
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.choose(id));
    }

    pub fn set_mic(&mut self, level: f32) {
        (self.known.mix.mic_level, self.known.mix.mic) = (level, self.known.mix.mic.map(|muted| muted && level <= 0.0));
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.set_mic(level));
    }

    pub fn mute_mic(&mut self, on: bool) {
        self.known.mix.mic = self.known.mix.mic.map(|_| on);
        self.readers.mixer.get().into_iter().for_each(|mixer| mixer.mute_mic(on));
    }

    pub fn go_dark(&mut self, on: bool) {
        self.known.dark = on;
        if !cfg!(test) {
            aside("theme", move || set_dark(on));
        }
    }

    pub fn stay_awake(&mut self, on: bool) {
        self.known.awake = on;
        if !cfg!(test) {
            keep_awake(on);
        }
    }

    /// Windows asks the user whether they mean it.
    pub fn empty_bin(&self) {
        if !cfg!(test) {
            once("bin", stock::empty_bin, |shelf, ()| shelf.read_again(Widget::Bin));
        }
    }
}

impl Readers {
    /// Looks for the words of the song that plays, once for each.
    fn find_words(&self, track: Option<&Track>) {
        let (Some(track), Some(words)) = (track, self.lyrics.get()) else { return };
        if !track.title.is_empty() {
            words.turn_to(Some(song_of(track)));
        }
    }
}

fn song_of(track: &Track) -> Song {
    let Track { title, artist, album, length, web, .. } = track.clone();
    Song { title, artist, album, length: length.round(), web }
}

/// How many seconds the clocks of these cities are ahead of Greenwich.
fn zones(cities: Vec<String>) -> Vec<(String, i64)> {
    let known = cities.into_iter().filter_map(|city| zone(&city).map(|zone| (city, zone)));
    let (cities, zones): (Vec<_>, Vec<_>) = known.unzip();
    cities.into_iter().zip(ahead(&zones)).collect()
}
