//! What the widgets know, and the faces they have on the bar and in their panel. Lengths are in
//! units of 1/96 inch, from the left end of the widget and the top of the bar.

mod large;
mod links;
mod sheet;
mod small;
mod watch;

use std::{collections::VecDeque, path::PathBuf};

use dock_core::{
    WindowId,
    cities::called,
    claude::{Ledger, tokens_text},
    clips::Clips,
    clock::{Countdown, Pomodoro, Stopwatch, clock_text, day_at, hour_text, passed_text, weekday_short, when_text},
    colour::hex_text,
    dates::{date_of, weekday},
    desk::{Desk, size_text},
    geometry::HEIGHT,
    kept::Kept,
    lyrics::Lyrics,
    rates::{Price, worth_text},
    row::ItemKey,
    says,
    signs::Sign,
    speech::{english, say},
    tray::{Entry, Key},
    typing::{Method, Typing, method},
    usage::{Usage, span_text},
    waves::COLUMNS,
    weather::{Sky, Weather, degrees},
    widgets::{Detail, Widget, Widgets},
};
use dock_render::{Align, SpriteKey, TextBlock, TextLine};
use dock_system::{
    bluetooth::Friend,
    busy::Busy,
    in_use::InUse,
    language::{Language, Tongue},
    links::{Links, Net},
    lyrics::Found,
    meters::{Battery, Heat, Reading},
    music::{Cover, Track},
    plugged::Plugged,
    power::Power,
    sound::Mix,
    stock::Disk,
    wifi::Around,
};

pub use self::{large::NOTCH, links::Room, small::is_typed};
use crate::{
    content::Content,
    page::{Face, INK, Page, Part, PartId, SOFT, Width, block, drawn, id, symbol, text},
    sources::OWN,
};

/// Free space at both ends of a widget.
const PAD: f32 = 10.0;
/// How far a tube is from the next one, and how large it is.
const STEP: f32 = 25.0;
const TUBE: (f32, f32) = (13.0, 28.0);
const COVER: f32 = 38.0;
/// The texts beside a cover are at least and at most this wide.
const SONG: (f32, f32) = (54.0, 124.0);
const PLAY: f32 = 30.0;
const SIGN: f32 = 24.0;
/// From the ink of one of the signs the dock draws to that of the next.
const APART: f32 = 11.0;
/// The words beside a sign are at most this wide.
const WORDS: f32 = 180.0;
/// The line of a song has this much room.
const LINE_WIDE: f32 = 205.0;
pub const EMPTY: [f32; 4] = [1.0, 1.0, 1.0, 0.12];
/// Almost full, or something the user has to see.
pub const HOT: [f32; 4] = [0.98, 0.50, 0.38, 1.0];
/// A card is too warm from here on.
pub const TOO_WARM: f32 = 87.0;
/// A column of the waves, and how far it is to the next one.
const COLUMN: (f32, f32) = (3.0, 6.0);
/// So long something that was plugged in is news, in seconds.
const NEWS: f64 = 50.0;
/// How long before the computer is turned off the user is told, and how late it may be.
pub const WARNING: f64 = 60.0;
const LATE: f64 = 30.0;
/// So many readings are remembered: a minute.
pub const PAST: usize = 30;

/// The last readings, the latest at the end, and how many there have been.
#[derive(Clone, Debug)]
pub struct Past<T> {
    pub list: VecDeque<T>,
    pub count: u64,
}

impl<T> Default for Past<T> {
    fn default() -> Self {
        Self { list: VecDeque::with_capacity(PAST), count: 0 }
    }
}

impl<T> Past<T> {
    pub fn add(&mut self, reading: T) {
        if self.list.len() == PAST {
            self.list.pop_front();
        }
        self.list.push_back(reading);
        self.count += 1;
    }
}

/// What things were worth the last time the net answered.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prices {
    pub list: Vec<Price>,
    /// When that was, in seconds since 1970.
    pub at: f64,
    /// It did not answer since.
    pub lost: bool,
}

/// What is known now. Times are in seconds since 1970.
#[derive(Clone, Debug, Default)]
pub struct Known {
    pub readings: Past<Reading>,
    pub battery: Option<Battery>,
    /// From 0 to 1, and whether it is muted.
    pub volume: Option<(f32, bool)>,
    /// In percent.
    pub brightness: Option<u8>,
    pub links: Links,
    /// The networks around, and the paired devices once they are known.
    pub around: Around,
    pub friends: Option<Vec<Friend>>,
    pub track: Option<Track>,
    pub weather: Option<Weather>,
    /// The net did not answer the last time.
    pub lost: bool,
    /// How many bytes came and went in a second.
    pub flow: Past<(f64, f64)>,
    pub disks: Vec<Disk>,
    /// How many things lie in the recycle bin, and how many bytes they have.
    pub thrown: u64,
    pub weight: Option<u64>,
    pub mix: Mix,
    pub dark: bool,
    pub languages: Vec<Language>,
    /// What the window in use writes with.
    pub tongue: Option<Tongue>,
    pub now: f64,
    pub timer: Countdown,
    /// Whether the user was told that it is over.
    pub rung: bool,
    pub pomodoro: Pomodoro,
    /// Those whose time is up, until the user has seen it.
    pub rings: Vec<Widget>,
    pub things: Desk,
    /// The files among them that are gone.
    pub missing: Vec<PathBuf>,
    /// The part of the open panel that was copied a moment ago.
    pub copied: Option<PartId>,
    /// How many seconds the clock on the wall is ahead of Greenwich.
    pub east: i64,
    /// Whether the computer is kept from falling asleep, and whether it can sleep.
    pub awake: bool,
    pub sleeps: bool,
    /// What the user was asked to confirm.
    pub asks: Option<Power>,
    /// When the computer is to be turned off, and whether the user was told that it is about to.
    pub off: Option<(f64, bool)>,
    pub front: Option<WindowId>,
    /// The name of the window in use.
    pub title: String,
    pub windows: Vec<(WindowId, String)>,
    pub stopwatch: Stopwatch,
    /// Sums that were worked out, the latest first.
    pub sums: Vec<Kept<(String, f64)>>,
    pub busy: Busy,
    pub heat: Heat,
    pub heats: Past<f32>,
    pub clips: Clips,
    /// The programs in the background, in the order they came, and the icons of those that
    /// were read.
    pub tray: Vec<Small>,
    /// The programs whose small icons always stand on the bar.
    pub kept: Vec<String>,
    pub recent: Vec<(String, PathBuf)>,
    pub usage: Usage,
    pub in_use: InUse,
    /// With the time it happened, the latest first.
    pub plugged: Vec<(Plugged, f64)>,
    /// How many seconds the clocks of the user's cities are ahead of Greenwich.
    pub zones: Vec<(String, i64)>,
    /// The song whose words were looked for last, and what was found.
    pub lyrics: Option<Found>,
    /// How high the columns stand, from 0 to 1.
    pub waves: [f32; COLUMNS],
    pub rates: Prices,
    pub coins: Prices,
    /// How much Claude Code was used. `None` until its files were read.
    pub claude: Option<Ledger>,
}

/// What the clocks have brought about.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rang {
    /// One began to ring.
    pub calls: bool,
    /// A reminder is due, which is to be remembered.
    pub reminds: bool,
    /// Now is the time to turn the computer off.
    pub off: bool,
}

impl Known {
    /// The keyboard of the window in use.
    pub fn language(&self) -> Option<&Language> {
        let layout = self.tongue?.layout;
        let all = || self.languages.iter().filter(|one| one.layout == layout);
        // Input methods of one language look the same from outside.
        all().find(|one| one.usual).or_else(|| all().next())
    }

    /// The user chose this one.
    pub fn take_language(&mut self, language: &Language) {
        for one in self.languages.iter_mut().filter(|one| one.layout == language.layout) {
            one.usual = *one == *language;
        }
        self.tongue = Some(Tongue { layout: language.layout, typing: None });
    }

    /// What the input method of the window in use can write, and what it says now.
    pub fn method(&self) -> Option<(&'static Method, Typing)> {
        let tongue = self.tongue?;
        Some((method(tongue.layout)?, tongue.typing?))
    }

    pub fn today(&self) -> i64 {
        day_at(self.now, self.east)
    }

    /// How many seconds the clock of a city is ahead of Greenwich.
    pub fn zone(&self, city: &str) -> i64 {
        self.zones.iter().find(|(name, _)| name == city).map_or(0, |(_, ahead)| *ahead)
    }

    /// The words of the song that plays, if they were found.
    pub fn sung(&self) -> Option<(&Track, &Lyrics)> {
        let (track, (song, lyrics)) = (self.track.as_ref()?, self.lyrics.as_ref()?);
        (song.title == track.title && song.artist == track.artist).then_some(())?;
        Some((track, lyrics.as_ref()?))
    }

    /// In how many seconds the next line is sung. `None` if nobody sings on.
    pub fn next_line(&self) -> Option<f64> {
        let (track, lyrics) = self.sung().filter(|(track, _)| track.playing)?;
        let now = track.now();
        lyrics.next_after(now).map(|at| at - now)
    }

    /// Whether there is something about it that is to be seen, even if it is not on the bar.
    pub fn has_news(&self, widget: Widget) -> bool {
        match widget {
            Widget::InUse => self.in_use != InUse::default(),
            Widget::Devices => self.plugged.first().is_some_and(|(_, at)| self.now - at < NEWS),
            _ => false,
        }
    }

    /// Has the clocks ring whose time is up; `open` is the one whose panel is seen.
    pub fn mind_clocks(&mut self, open: Option<Widget>) -> Rang {
        let had = self.rings.len();
        let off = self.mind_off();
        let reminds = self.things.mind_reminders(self.now);
        if reminds && !self.rings.contains(&Widget::Reminders) {
            self.rings.push(Widget::Reminders);
        }
        if !self.timer.is_over(self.now) {
            self.rung = false;
        } else if !std::mem::replace(&mut self.rung, true) {
            self.rings.push(Widget::Timer);
        } else if open != Some(Widget::Timer) && !self.rings.contains(&Widget::Timer) {
            // The user has seen it and went away.
            self.timer = Countdown::Off;
        }
        if self.pomodoro.clock.is_over(self.now) {
            self.pomodoro.next();
            self.rings.push(Widget::Pomodoro);
        }
        let calls = self.rings.len() > had || reminds;
        self.rings.retain(|widget| Some(*widget) != open);
        Rang { calls, reminds, off }
    }

    /// Whether the computer is to be turned off now: never without a warning, and not when it
    /// slept in the meantime.
    fn mind_off(&mut self) -> bool {
        let Some((at, warned)) = &mut self.off else { return false };
        if self.now >= *at {
            let now = *warned && self.now <= *at + LATE;
            self.off = None;
            self.rings.retain(|widget| *widget != Widget::Power);
            return now;
        }
        if self.now >= *at - WARNING && !std::mem::replace(warned, true) {
            self.rings.push(Widget::Power);
        }
        false
    }

    /// When the next clock rings.
    pub fn next_ring(&self) -> Option<f64> {
        let ends = [self.timer, self.pomodoro.clock].into_iter().filter_map(|clock| match clock {
            Countdown::Runs { ends, .. } if ends > self.now => Some(ends),
            _ => None,
        });
        let reminders = self.things.to_do().filter(|reminder| !reminder.rang).map(|reminder| reminder.at);
        let off = self.off.map(|(at, warned)| if warned { at } else { at - WARNING });
        ends.chain(reminders).chain(off).reduce(f64::min)
    }

    /// Whether the last minute before the computer is turned off has begun.
    pub fn ends(&self) -> bool {
        self.off.is_some_and(|(at, _)| at - self.now <= WARNING)
    }
}

/// Names the picture of a cover.
pub fn cover_key(cover: &Cover) -> SpriteKey {
    SpriteKey::of(&("cover", cover.print))
}

pub fn emoji(sky: Sky, night: bool) -> &'static str {
    match sky {
        Sky::Clear if night => "🌙",
        Sky::Clear => "☀️",
        Sky::Broken if night => "☁️",
        Sky::Broken => "⛅",
        Sky::Cloudy => "☁️",
        Sky::Fog => "🌫️",
        Sky::Drizzle if !night => "🌦️",
        Sky::Drizzle | Sky::Rain => "🌧️",
        Sky::Snow => "🌨️",
        Sky::Storm => "⛈️",
    }
}

/// The sign of the net on a panel, and the one on the bar, where it stands next to others that
/// the dock draws.
pub fn net_signs(net: &Net) -> (char, Sign) {
    match net {
        Net::None => ('\u{F384}', Sign::Offline),
        Net::Wired => ('\u{E839}', Sign::Wired),
        Net::Local => ('\u{EB55}', Sign::Local),
        Net::Wifi(bars, _) => (wifi_sign(*bars), Sign::Wifi((*bars).clamp(1, 4))),
    }
}

fn wifi_sign(bars: u8) -> char {
    let signs = ['\u{E872}', '\u{E872}', '\u{E873}', '\u{E874}'];
    signs.get(usize::from(bars)).copied().unwrap_or('\u{E701}')
}

pub fn net_name(net: &Net) -> &str {
    match net {
        Net::None => say("Không có mạng", "No network"),
        Net::Wired => say("Mạng dây", "Wired network"),
        Net::Local => say("Không có Internet", "No internet"),
        Net::Wifi(_, name) if name.is_empty() => "Wi-Fi",
        Net::Wifi(_, name) => name,
    }
}

/// As `net_signs`.
pub fn volume_signs(volume: Option<(f32, bool)>) -> (char, Sign) {
    let Some((volume, false)) = volume else { return ('\u{E74F}', Sign::Muted) };
    let sign = match volume {
        ..=0.0 => '\u{E992}',
        ..0.34 => '\u{E993}',
        ..0.67 => '\u{E994}',
        _ => '\u{E995}',
    };
    (sign, Sign::Volume(if volume <= 0.0 { 0 } else { 1 + u8::from(volume >= 0.5) }))
}

pub fn battery_sign(battery: Battery) -> Sign {
    Sign::Battery { percent: battery.percent.min(100), plugged: battery.plugged }
}

pub fn percent(part: f32) -> String {
    format!("{}%", (part * 100.0).round() as i32)
}

/// Such as "1,2 MB/s".
pub fn speed(bytes: f64) -> String {
    // Less than that is only the computer talking to itself.
    if bytes < 1024.0 { "0 KB/s".into() } else { format!("{}/s", size_text(bytes)) }
}

/// Such as "43 ngày".
pub fn days_text(days: i64) -> String {
    match days {
        0 => say("Hôm nay", "Today").into(),
        1 => say("Ngày mai", "Tomorrow").into(),
        -1 => say("Hôm qua", "Yesterday").into(),
        2.. => says!("{days} ngày", "{days} days"),
        _ => says!("Qua {} ngày", "{} days ago", -days),
    }
}

pub fn is_almost_full(disk: &Disk) -> bool {
    disk.free as f64 <= disk.all as f64 * 0.05
}

pub fn device_name(device: &Plugged) -> &str {
    if device.name.is_empty() { say("Thiết bị USB", "USB device") } else { &device.name }
}

/// The columns, `tall` at most, around a line at `middle`.
pub fn columns(waves: &[f32; COLUMNS], l: f32, middle: f32, tall: f32, (wide, step): (f32, f32)) -> Vec<[f32; 4]> {
    let one = |(n, level): (usize, &f32)| {
        // What looks the same is no new frame.
        let (l, half) = (l + n as f32 * step, (level * tall / 2.0).round().max(wide / 2.0));
        [l, middle - half, l + wide, middle + half]
    };
    waves.iter().enumerate().map(one).collect()
}

/// A widget at a glance.
#[derive(Clone, Debug, PartialEq)]
pub struct Glance {
    pub sign: char,
    /// The one thing worth knowing, in a word or two.
    pub says: String,
    /// Whether that is to stand on the bar, too.
    pub aloud: bool,
    /// Whether it is on.
    pub on: bool,
    /// It wants to be seen.
    pub calls: bool,
}

impl Glance {
    fn aloud(self, aloud: bool) -> Self {
        Self { aloud, ..self }
    }

    fn on(self, on: bool) -> Self {
        Self { on, ..self }
    }

    fn calls(self, calls: bool) -> Self {
        Self { calls, ..self }
    }
}

/// `None` if there is nothing of the kind, or it is one of the large widgets.
pub fn glance(widget: Widget, known: &Known) -> Option<Glance> {
    let (now, things, rings) = (known.now, &known.things, known.rings.contains(&widget));
    let plain = |sign, says: &str| Glance { sign, says: says.into(), aloud: false, on: false, calls: rings };
    let count = |n: usize, what: &str, none: &str| match n {
        0 => none.into(),
        2.. if english() => format!("{n} {what}s"),
        _ => format!("{n} {what}"),
    };
    let price = |sign, prices: &Prices, unit: char| match prices.list.first() {
        Some(price) => plain(sign, &format!("{} {unit}", worth_text(price.worth))).aloud(true),
        None => plain(sign, say("Đang hỏi", "Loading")),
    };
    Some(match widget {
        Widget::Music | Widget::System | Widget::Weather | Widget::Quick | Widget::Waves => return None,
        Widget::Net => {
            let says = known.flow.list.back().map_or(say("Mất mạng", "Offline").into(), |(down, _)| speed(*down));
            plain('\u{EC05}', &says).aloud(true)
        }
        Widget::Disks => {
            // The one Windows is on fills up first, and matters most.
            let first = known.disks.first();
            let says = first.map_or(String::new(), |disk| says!("{} trống", "{} free", size_text(disk.free as f64)));
            plain('\u{EDA2}', &says).calls(first.is_some_and(is_almost_full))
        }
        Widget::Sound => plain('\u{E9E9}', &count(known.mix.voices.len(), "app", say("Yên lặng", "Quiet"))),
        Widget::Mic if known.mix.mic? => plain('\u{EC54}', say("Đã tắt", "Muted")).calls(true),
        Widget::Mic => plain('\u{E720}', say("Đang bật", "On")),
        Widget::Theme if known.dark => plain('\u{E708}', say("Tối", "Dark")),
        Widget::Theme => plain('\u{E706}', say("Sáng", "Light")),
        Widget::Language => {
            let mode = known.method().and_then(|(method, now)| method.mode(now));
            // As in the taskbar: with one keyboard there is nothing to tell.
            if known.languages.len() < 2 && mode.is_none() {
                return None;
            }
            let short = known.language().map_or("", |one| &one.short);
            plain('\u{E765}', &mode.map_or(short.into(), |mode| format!("{short} {}", mode.sign))).aloud(true)
        }
        Widget::Bin => plain('\u{E74D}', &count(known.thrown as usize, say("mục", "item"), say("Trống", "Empty"))),
        Widget::Desktop => plain('\u{E7F4}', say("Ẩn / hiện", "Hide / show")),
        Widget::Timer if known.timer.is_over(now) => {
            plain('\u{ECC5}', say("Hết giờ", "Time's up")).aloud(true).calls(true)
        }
        Widget::Timer => match known.timer.left(now) {
            Some(left) => plain('\u{ECC5}', &clock_text(left)).aloud(true).on(known.timer.runs()),
            None => plain('\u{ECC5}', say("Đặt giờ", "Set a timer")),
        },
        Widget::Pomodoro => {
            let all = &known.pomodoro;
            let says = if rings { all.phase.name().into() } else { clock_text(all.left(now)) };
            plain('\u{E823}', &says).aloud(all.clock != Countdown::Off || rings).on(all.clock.runs())
        }
        Widget::Tasks => {
            let left = things.left_to_do();
            let none =
                if things.tasks.is_empty() { say("Thêm việc", "Add a task") } else { say("Xong hết", "All done") };
            plain('\u{E9D5}', &count(left, say("việc", "task"), none)).aloud(left > 0)
        }
        Widget::Notes => plain('\u{E70B}', &count(things.notes.len(), say("mẩu", "note"), say("Viết", "Write"))),
        Widget::Files => {
            let n = things.files.len();
            plain('\u{E8B7}', &count(n, "file", say("Trống", "Empty"))).aloud(n > 0)
        }
        Widget::Awake => {
            let says = if known.awake { say("Đang thức", "Staying awake") } else { say("Đang tắt", "Off") };
            plain('\u{EC32}', says).aloud(known.awake).on(known.awake)
        }
        Widget::Power => match known.off {
            Some((at, _)) if known.ends() => plain('\u{E7E8}', &clock_text(at - now)).aloud(true).calls(true),
            Some((at, _)) => {
                plain('\u{E7E8}', &says!("Tắt {}", "Off in {}", hour_text(at, known.east))).aloud(true).on(true)
            }
            None => plain('\u{E7E8}', say("Khóa, tắt", "Shut down")),
        },
        Widget::Shot => plain('\u{EF20}', say("Chọn vùng", "Pick an area")),
        Widget::Title if known.title.is_empty() => plain('\u{E737}', "Desktop"),
        Widget::Title => plain('\u{E737}', &known.title).aloud(true),
        Widget::Stopwatch => {
            let (time, runs) = (known.stopwatch.time(now), known.stopwatch.runs());
            plain('\u{E916}', &passed_text(time)).aloud(runs || time > 0.0).on(runs)
        }
        Widget::Calc => plain('\u{E8EF}', say("Gõ để tính", "Type a sum")),
        Widget::Days => match things.next_day(known.today()) {
            Some((_, days)) => plain('\u{E787}', &days_text(days)).aloud(true),
            None => plain('\u{E787}', say("Thêm ngày", "Add a date")),
        },
        Widget::Reminders => {
            let due = things.to_do().filter(|reminder| reminder.rang).count();
            match things.to_do().next() {
                _ if due > 0 => plain('\u{EA8F}', &says!("{due} việc tới giờ", "{due} due now")).aloud(true),
                Some(next) => {
                    let says = when_text(next.at, now, known.east);
                    // What is due another day can wait.
                    plain('\u{EA8F}', &says).aloud(!says.contains(' '))
                }
                None => plain('\u{EA8F}', say("Thêm nhắc", "Add one")),
            }
        }
        Widget::Busy => match known.busy.cpu.first() {
            Some(load) => plain('\u{E9D9}', &format!("{} {}", percent(load.cpu), load.name)).calls(load.cpu > 0.5),
            None => plain('\u{E9D9}', say("Đang đo", "Measuring")),
        },
        Widget::Heat => match known.heat {
            Heat::Celsius(warm) => plain('\u{E9CA}', &format!("{}°", warm.round())).aloud(true).calls(warm >= TOO_WARM),
            Heat::Rests => plain('\u{E9CA}', say("Đang nghỉ", "Asleep")),
            Heat::Unknown => plain('\u{E9CA}', say("Không rõ", "Unknown")),
        },
        Widget::Clips => plain('\u{F0E3}', &count(known.clips.list().len(), say("mẩu", "clip"), say("Trống", "Empty"))),
        Widget::Recent => plain('\u{E81C}', say("Mở lại", "Open again")),
        Widget::Usage => plain('\u{E9D2}', &span_text(known.usage.total(known.today()))),
        Widget::InUse => {
            let InUse { camera, mic } = &known.in_use;
            match (camera.first(), mic.first()) {
                (Some(app), _) => plain('\u{E722}', app).aloud(true).on(true),
                (None, Some(app)) => plain('\u{E720}', app).aloud(true).on(true),
                _ => plain('\u{E714}', say("Không dùng", "Not in use")),
            }
        }
        Widget::Devices => match known.plugged.first() {
            Some((device, _)) => plain('\u{E88E}', device_name(device)).aloud(known.has_news(widget)),
            None => plain('\u{E88E}', say("Chưa có gì", "Nothing yet")),
        },
        Widget::Cities => match things.cities.first() {
            // The time first: a long name is cut off at its end.
            Some(city) => {
                let says = format!("{} {}", hour_text(now, known.zone(city)), called(city));
                plain('\u{E774}', &says).aloud(true)
            }
            None => plain('\u{E774}', say("Thêm nơi", "Add a city")),
        },
        // Not the arrow Windows has there: the drawer has it.
        Widget::Lyrics => match known.sung() {
            Some((track, lyrics)) => {
                let line = lyrics.line_at(track.now()).map_or("", |at| &lyrics.lines[at].1);
                plain('\u{E90B}', if line.is_empty() { "♪" } else { line }).aloud(true)
            }
            None => plain('\u{E90B}', say("Chưa có lời", "No lyrics")),
        },
        Widget::Rates => price('\u{E825}', &known.rates, '₫'),
        Widget::Coins => price('\u{E8C7}', &known.coins, '$'),
        Widget::Claude => {
            let used = known.claude.as_ref().map(|used| tokens_text(used.day(known.today()).wrote));
            plain('\u{E99A}', used.as_deref().unwrap_or(say("Đang đọc", "Reading")))
        }
        Widget::Colour => {
            let last = things.colours.first().map(|last| hex_text(**last));
            plain('\u{EF3C}', last.as_deref().unwrap_or(say("Lấy màu", "Pick a color")))
        }
    })
}

impl Known {
    pub fn small(&self, key: Key) -> Option<&Small> {
        self.tray.iter().find(|small| small.entry.key == key)
    }

    /// Whether nobody can tell the program of this one that it was clicked.
    pub fn is_deaf(&self, key: Key) -> bool {
        key != OWN && self.small(key).is_some_and(|small| small.entry.callback == 0)
    }

    /// The small icons that stand on the bar, with their pictures.
    pub fn on_bar(&self) -> impl Iterator<Item = (Key, SpriteKey, f32)> + '_ {
        let small = self.kept.iter().flat_map(|name| self.tray.iter().filter(move |small| small.program == *name));
        small.filter_map(|small| Some((small.entry.key, cover_key(small.picture.as_ref()?), small.wide)))
    }
}

/// The side of a small icon at 96 dpi.
pub const SMALL: f32 = 20.0;

/// How wide a picture of so many pixels is shown at 96 dpi: as it is, unless it is much too small
/// for its place.
pub fn small_wide(pixels: u32, scale: f32) -> f32 {
    let side = (SMALL * scale).round();
    (if (pixels as f32) < 0.7 * side { side } else { pixels as f32 }) / scale
}

/// The small icon of a program in the background.
#[derive(Clone, Debug)]
pub struct Small {
    pub entry: Entry,
    pub picture: Option<Cover>,
    /// How wide that is shown at 96 dpi.
    pub wide: f32,
    /// What the program is called. Empty until that is known.
    pub name: String,
    /// Names it in the settings.
    pub program: String,
    /// Whether it always stands on the bar.
    pub kept: bool,
}

impl Small {
    /// What an icon of Windows itself is about that says nothing.
    fn by_windows(&self) -> &'static str {
        const REST: [u8; 15] =
            [0xae, 0x20, 0x78, 0xe3, 0x23, 0x29, 0x42, 0x82, 0xc1, 0xe4, 0x1c, 0xb6, 0x7d, 0x5b, 0x9c];
        match self.entry.key {
            Key::Guid([which, rest @ ..]) if rest == REST => match which {
                0x73 => say("Âm lượng", "Volume"),
                0x74 => say("Mạng", "Network"),
                0x75 => say("Pin và nguồn điện", "Power and battery"),
                0x76 => say("Bảo mật và bảo trì", "Security and maintenance"),
                0x78 => say("Tháo thiết bị an toàn", "Safely remove hardware"),
                _ => "Windows",
            },
            _ => say("Không tên", "No name"),
        }
    }

    /// Its name, and what it says about itself.
    pub fn says(&self) -> (String, String) {
        let tip = self.entry.tip.split_whitespace().collect::<Vec<_>>().join(" ");
        if self.name.is_empty() {
            let first = self.entry.tip.lines().next().unwrap_or_default().trim();
            let rest = self.entry.tip.lines().skip(1).flat_map(str::split_whitespace).collect::<Vec<_>>().join(" ");
            return (if first.is_empty() { self.by_windows() } else { first }.into(), rest);
        }
        let says = if tip.to_lowercase() == self.name.to_lowercase() { String::new() } else { tip };
        (self.name.clone(), says)
    }
}

/// The tubes that are wanted, and how full they are.
fn tubes(widgets: &Widgets, known: &Known) -> Vec<(Detail, f32)> {
    let now = known.readings.list.back().copied().unwrap_or_default();
    let all = [(Detail::Processor, now.cpu), (Detail::Memory, now.ram), (Detail::Graphics, now.gpu)];
    all.into_iter().filter(|(detail, _)| widgets.shows(*detail)).collect()
}

/// How wide a widget is, and what it is made of. `None` if there is nothing to show now.
pub fn face(
    widget: Widget,
    widgets: &Widgets,
    known: &Known,
    accent: [f32; 4],
    width: Width,
) -> Option<(f32, Vec<Part>)> {
    let mut page = Page::default();
    let whole = |l: f32, wide: f32| [l, 0.0, l + wide, HEIGHT];
    let middle = HEIGHT / 2.0;
    // One text above the other, and how wide both are.
    let two = |first: &str, second: &str, widest: f32| {
        let line =
            |text: &str, size, weight, colour| TextLine { text: text.into(), size, weight, colour, symbol: false };
        let lines = vec![line(first, 13.0, 600, INK), line(second, 12.0, 400, SOFT)];
        Face::Text(TextBlock { lines, align: Align::Left, widest: Some(widest), ..Default::default() })
    };
    let mut wide = |first: &str, second: &str| width(first, 13.0, 600).max(width(second, 12.0, 400)).ceil() + 1.0;
    let end = match widget {
        Widget::System => {
            let tubes = tubes(widgets, known);
            if tubes.is_empty() {
                return None;
            }
            for (n, (detail, full)) in tubes.iter().enumerate() {
                let x = PAD + (n as f32 + 0.5) * STEP;
                // Nobody has to read a number to see that it is too much, and what looks the
                // same is no new frame.
                let colour = if *full > 0.9 { HOT } else { accent };
                let level = (full.clamp(0.0, 1.0) * TUBE.1).round() / TUBE.1;
                let tube = [x - TUBE.0 / 2.0, 9.0, x + TUBE.0 / 2.0, 9.0 + TUBE.1];
                page.put((widget, detail), tube, Face::Vial { level, colour });
                let name = text(detail.name(), 9.5, 600, SOFT, STEP, Align::Middle);
                page.put((widget, detail, "name"), [x - STEP / 2.0, 38.0, x + STEP / 2.0, 52.0], name);
            }
            PAD + tubes.len() as f32 * STEP
        }
        Widget::Music => {
            let track = known.track.as_ref()?;
            let cover = [PAD, middle - COVER / 2.0, PAD + COVER, middle + COVER / 2.0];
            if let Some(picture) = &track.cover {
                page.put((widget, "cover"), cover, Face::Cover { key: cover_key(picture), radius: 9.0 });
            } else {
                page.put((widget, "no cover"), cover, block(9.0, EMPTY));
                page.put((widget, "note"), cover, symbol('\u{E8D6}', 16.0, INK));
            }
            let words = wide(&track.title, &track.artist).clamp(SONG.0, SONG.1);
            let l = cover[2] + 9.0;
            let song = if track.artist.is_empty() {
                text(&track.title, 13.0, 600, INK, words, Align::Left)
            } else {
                two(&track.title, &track.artist, words)
            };
            page.put((widget, "song"), [l, 8.0, l + words, HEIGHT - 8.0], song);
            let l = l + words + 4.0;
            let sign = if track.playing { '\u{F8AE}' } else { '\u{F5B0}' };
            let button = [l, middle - PLAY / 2.0, l + PLAY, middle + PLAY / 2.0];
            page.put((widget, "play"), button, symbol(sign, 14.0, INK));
            l + PLAY + 6.0 - PAD
        }
        Widget::Weather => {
            let (sign, first, second) = match (&known.weather, &widgets.city) {
                (_, None) => ("⛅", say("Thời tiết", "Weather").into(), say("Chọn nơi", "Choose a place")),
                (None, _) if known.lost => ("⛅", say("Thời tiết", "Weather").into(), say("Mất mạng", "Offline")),
                (None, _) => ("⛅", say("Thời tiết", "Weather").into(), say("Đang xem", "Loading")),
                (Some(now), _) => {
                    let first = degrees(now.celsius, widgets.shows(Detail::Fahrenheit));
                    (emoji(now.sky, now.night), first, now.sky.name(now.night))
                }
            };
            let (l, words) = (PAD + 35.0, wide(&first, second));
            page.put((widget, "sky"), whole(PAD - 2.0, 32.0), text(sign, 23.0, 400, INK, 40.0, Align::Middle));
            page.put((widget, "now"), [l, 8.0, l + words, HEIGHT - 8.0], two(&first, second, words));
            l + words
        }
        Widget::Quick => {
            let mut signs = vec![net_signs(&known.links.net).1, volume_signs(known.volume).1];
            signs.extend(known.battery.map(battery_sign));
            let mut l = PAD + 2.0;
            for (n, sign) in signs.into_iter().enumerate() {
                page.put((widget, n), whole(l, sign.wide()), drawn(sign, INK));
                l += sign.wide() + APART;
            }
            l -= APART;
            if let Some(battery) = known.battery {
                // As wide for every charge of as many digits, or the bar would twitch.
                let (says, l) = (format!("{}%", battery.percent), l + 5.0);
                let words = width(&says.replace(|c: char| c.is_ascii_digit(), "0"), 12.5, 600).ceil() + 1.0;
                page.put((widget, "percent"), whole(l, words), text(says, 12.5, 600, INK, words, Align::Left));
                l + words
            } else {
                l + 2.0
            }
        }
        Widget::Net => {
            let (down, up) = known.flow.list.back().copied().unwrap_or_default();
            // As wide as it ever gets: the bar must not breathe with the traffic.
            let words = wide("↓ 999 KB/s", "↑ 999 KB/s");
            let both = two(&format!("↓ {}", speed(down)), &format!("↑ {}", speed(up)), words);
            page.put((widget, "flow"), [PAD, 8.0, PAD + words, HEIGHT - 8.0], both);
            PAD + words
        }
        Widget::Waves => {
            let colour = [accent[0], accent[1], accent[2], if known.waves == [0.0; COLUMNS] { 0.45 } else { 1.0 }];
            for (n, rect) in columns(&known.waves, PAD, middle, 30.0, COLUMN).into_iter().enumerate() {
                page.put((widget, n), rect, block(COLUMN.0 / 2.0, colour));
            }
            PAD + (COLUMNS - 1) as f32 * COLUMN.1 + COLUMN.0
        }
        Widget::Claude if let Some([first, second]) = come_back(widgets, known) => {
            page.put((widget, "sign"), whole(PAD, SIGN), symbol('\u{E99A}', 17.0, INK));
            let (l, zeros) = (PAD + SIGN + 5.0, |says: &str| says.replace(|c: char| c.is_ascii_digit(), "0"));
            let words = wide(&zeros(&first), &zeros(&second));
            page.put((widget, "resets"), [l, 8.0, l + words, HEIGHT - 8.0], two(&first, &second, words));
            l + words
        }
        _ => {
            let seen = glance(widget, known)?;
            let ink = if seen.calls { HOT } else { INK };
            page.put((widget, "sign"), whole(PAD, SIGN), symbol(seen.sign, 17.0, ink));
            if seen.aloud {
                let l = PAD + SIGN + 5.0;
                let words = if widget == Widget::Lyrics {
                    // One line is longer than the next: the bar must not breathe with the song.
                    LINE_WIDE
                } else {
                    // All figures count as the widest one, or the bar would twitch every
                    // second. The name of a window can be as long as it likes.
                    let widest = seen.says.replace(|c: char| c.is_ascii_digit(), "0");
                    (width(&widest, 13.0, 600).ceil() + 1.0).min(WORDS)
                };
                page.put((widget, "says"), whole(l, words), text(seen.says, 13.0, 600, ink, words, Align::Left));
                l + words
            } else {
                PAD + SIGN
            }
        }
    };
    Some((end + PAD, page.parts))
}

/// When the tokens of Claude come back, those of five hours and those of a week. `None` until
/// its files were read.
fn come_back(widgets: &Widgets, known: &Known) -> Option<[String; 2]> {
    let (used, now) = (known.claude.as_ref()?, known.now as i64);
    let first = match used.resets(now) {
        Some(reset) => {
            says!("5 giờ {}{}", "5 h {}{}", if reset.sure { "" } else { "~" }, hour_text(reset.at as f64, known.east))
        }
        None => say("5 giờ: còn đủ", "5 hours: full").into(),
    };
    let second = match used.week_resets(widgets.week, now) {
        Some(at) => says!("Tuần {}", "Week {}", week_hour(at, known.east)),
        None => say("Tuần: bấm để đặt", "Week: click to set").into(),
    };
    Some([first, second])
}

/// Such as "T3 19:00".
fn week_hour(at: i64, east: i64) -> String {
    let (year, month, day) = date_of(day_at(at as f64, east));
    let day = weekday_short(weekday(year, month, day));
    format!("{day} {}", hour_text(at as f64, east))
}

/// Whether this place of a music widget `wide` plays and pauses.
pub fn is_play(wide: f32, x: f32) -> bool {
    x > wide - PLAY - 10.0
}

/// What stands over a widget while the pointer rests on it.
pub fn hint(widget: Widget, widgets: &Widgets, known: &Known) -> String {
    let both = |name: &str, says: &str| format!("{name}   {says}");
    let hint = match widget {
        Widget::System => {
            let says = |(detail, full): (Detail, f32)| format!("{} {}", detail.name(), percent(full));
            Some(tubes(widgets, known).into_iter().map(says).collect::<Vec<_>>().join("   "))
        }
        Widget::Quick => {
            let volume = |(v, muted)| {
                if muted {
                    say("Tắt tiếng", "Muted").into()
                } else {
                    says!("Âm lượng {}", "Volume {}", percent(v))
                }
            };
            let battery = known.battery.map(|battery| says!("Pin {}%", "Battery {}%", battery.percent));
            let says = [Some(net_name(&known.links.net).into()), known.volume.map(volume), battery];
            Some(says.into_iter().flatten().collect::<Vec<_>>().join("   "))
        }
        Widget::Weather => widgets.city.as_ref().map(|city| city.name.clone()),
        Widget::Music => known.track.as_ref().map(|track| track.title.clone()),
        Widget::Title if !known.title.is_empty() => Some(known.title.clone()),
        Widget::Days => known.things.next_day(known.today()).map(|(name, days)| both(name, &days_text(days))),
        Widget::Reminders => {
            let next = known.things.to_do().next();
            next.map(|next| both(&when_text(next.at, known.now, known.east), &next.text))
        }
        Widget::Claude => {
            come_back(widgets, known).map(|both| says!("Token hồi lại   {}", "Tokens reset   {}", both.join("   ")))
        }
        _ => glance(widget, known).filter(|seen| !seen.aloud).map(|seen| both(widget.name(), &seen.says)),
    };
    hint.unwrap_or_else(|| widget.name().into())
}

/// The page of a widget. `None` if there is nothing to show.
pub fn page_of(widget: Widget, content: &Content, width: Width, over: ItemKey) -> Option<Page> {
    use Widget::*;
    let mut sheet = sheet::Sheet::new(content, width, 14.0);
    match widget {
        Music => sheet.music(sheet.known.track.as_ref()?),
        System => sheet.system(),
        Quick => match content.shelf.room {
            Room::All => sheet.quick(),
            Room::Wifi => sheet.networks(),
            Room::Bluetooth => sheet.friends(),
            Room::Sound => sheet.sound_room(),
        },
        Weather if content.shelf.finds => sheet.find(),
        Weather => sheet.weather(),
        Net => sheet.net(),
        Disks => sheet.disks(),
        Sound => sheet.sound(),
        Language => sheet.languages(),
        Bin => sheet.bin(),
        Timer => sheet.timer(),
        Pomodoro => sheet.pomodoro(),
        Tasks => sheet.tasks(),
        Notes => sheet.notes(),
        Files => sheet.files(),
        Power => sheet.power(),
        Title => sheet.windows(),
        Stopwatch => sheet.stopwatch(),
        Calc => sheet.calc(),
        Days => sheet.day_count(),
        Reminders => sheet.reminders(),
        Busy => sheet.busy(),
        Heat => sheet.heat(),
        Clips => sheet.clips(),
        Recent => sheet.recent(),
        Usage => sheet.usage(),
        InUse => sheet.in_use(),
        Devices => sheet.devices(),
        Cities => sheet.cities(),
        Lyrics => sheet.lyrics(),
        Waves => sheet.waves(),
        Rates => sheet.rates(),
        Coins => sheet.coins(),
        Claude => sheet.claude(),
        Colour => sheet.colours(),
        Mic | Theme | Desktop | Awake | Shot => return None,
    }
    let room = if widget == Quick { content.shelf.room } else { Room::All };
    Some(sheet.done(over, id(("page", widget, room))))
}
