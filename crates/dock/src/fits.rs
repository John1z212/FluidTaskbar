//! Tries every page of the dock in both languages: each text has to fit its place, and nothing
//! may stay in the other language.

use std::{path::PathBuf, process::Command, time::Instant};

use dock_core::{
    dates::day_number,
    desk::Reminder,
    options::{Font, Toggle},
    rates::Price,
    speech::{Speech, speak},
    start::{StartApp, StartLayout},
    weather::{Day, Hour, Sky, Weather},
    widgets::{City, Detail, Place, Widget},
    wifi::{Lock, Network},
};
use dock_render::{Family, Sprites, TextLine, families};
use dock_system::{
    bluetooth::{Friend, Kind},
    busy::Load,
    everything::{Alone, Hit},
    gpu::Device,
    in_use::InUse,
    links::Net,
    meters::{Battery, Heat, Machine, Reading},
    music::{Player, Track},
    plugged::Plugged,
    power::{Mode, Power},
    recent::JumpList,
    sound::{Device as End, Voice},
    stock::Disk,
};
use windows::Win32::UI::WindowsAndMessaging::{SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE};

use crate::{
    content::Content,
    menus,
    page::{Face, Page},
    panels::{
        Panel,
        tests::{content, write},
    },
    settings::Tab,
    start::{Over, View},
    widgets::{Known, Room, glance, hint},
};

const HOUR: f64 = 3600.0;

/// A song that two programs play.
pub fn track() -> Track {
    let player = |name: &str| Player { app: name.into(), name: name.into(), playing: true };
    Track {
        title: "Song".into(),
        artist: "Artist".into(),
        app: "Spotify".into(),
        playing: true,
        previous: true,
        next: true,
        seeks: true,
        album: String::new(),
        cover: None,
        length: 200.0,
        position: (100.0, Instant::now()),
        rate: 1.0,
        web: false,
        clip: false,
        sources: ["Spotify", "Google Chrome"].map(player).to_vec(),
    }
}

/// Something of everything there can be.
fn fill(content: &mut Content) {
    let known = &mut content.shelf.known;
    let now = (day_number(2026, 12, 23) * 86_400) as f64 + 13.5 * HOUR;
    (known.now, known.east) = (now, 7 * 3600);
    known.battery = Some(Battery { percent: 88, plugged: false, lasts: Some(5 * 3600 + 48 * 60) });
    (known.volume, known.brightness, known.links.net) = (Some((0.88, true)), Some(80), Net::None);
    (known.links.wifi, known.links.bluetooth) = (Some(true), Some(false));
    let half = Reading { cpu: 0.88, gpu: 0.88, ram: 0.88, ram_used: 28 << 30, ram_all: 32 << 30 };
    for _ in 0..3 {
        known.readings.add(half);
        known.flow.add((888e6, 888e6));
    }
    known.disks = vec![Disk { letter: 'C', name: "Windows".into(), free: 888 << 30, all: 999 << 30 }];
    (known.thrown, known.weight) = (888, Some(888 << 30));
    let voice = |name: &str| Voice { exe: "a.exe".into(), name: name.into(), volume: 0.5, muted: false };
    known.mix.voices = vec![voice("Chrome"), voice("Spotify")];
    known.mix.outputs = vec![End { id: "1".into(), name: "Speakers".into(), on: true }];
    known.mix.inputs = vec![End { id: "2".into(), name: "Microphone".into(), on: true }];
    known.mix.mic = Some(false);
    let network = |name: &str, on, lock| Network {
        name: name.into(),
        id: name.into(),
        bars: 3,
        lock,
        cipher: 4,
        on,
        known: on.then(|| name.into()),
        auto: true,
    };
    known.around.list = vec![network("A", true, Lock::Wpa2), network("B", false, Lock::Wpa3)];
    known.around.list.extend([network("C", false, Lock::None), network("D", false, Lock::Other)]);
    let friend = |id, on, sounds, kind| Friend { id, name: "Device".into(), kind, on, sounds, battery: None };
    known.friends = Some(vec![friend(1, true, true, Kind::Sound), friend(2, false, true, Kind::Other)]);
    known.track = Some(track());
    let hour = |n: u8| Hour { hour: 12 + n, celsius: -28.0, sky: Sky::Storm, night: false, rain: Some(100) };
    // Wednesday has the longest name of all days.
    let day = |n: u8| Day { weekday: (3 + n) % 7, sky: Sky::Storm, low: -28.0, high: 38.0 };
    known.weather = Some(Weather {
        celsius: -28.0,
        feels: -28.0,
        damp: 100,
        wind: 88.0,
        sky: Sky::Storm,
        night: false,
        hours: (0..12).map(hour).collect(),
        days: (0..7).map(day).collect(),
    });
    let load =
        |name: &str| Load { name: name.into(), exe: r"C:\a.exe".into(), app_id: None, cpu: 0.088, ram: 28 << 30 };
    known.busy.cpu = ["Chrome", "Zalo", "Spotify", "Discord"].map(load).into();
    known.machine = Machine { cores: 128, card: "UHD Graphics".into() };
    (known.mode, known.warm) = (Some(Mode::Saving), Some(true));
    known.busy.ram.clone_from(&known.busy.cpu);
    known.heat = Heat::Celsius(66.0);
    known.clips.add("Text", false);
    known.clips.add("More text", true);
    known.recent = vec![("a.docx".into(), PathBuf::from(r"C:\a.docx"))];
    let today = known.today();
    known.usage.add(today, "Chrome", 12.8 * HOUR);
    known.in_use = InUse { camera: vec!["Zoom".into()], mic: Vec::new() };
    known.plugged = vec![
        (Plugged { name: String::new(), came: true }, now - 9.0 * HOUR),
        (Plugged { name: "Mouse".into(), came: false }, now - 9.5 * HOUR),
    ];
    let price = |sign: &str, name| Price { sign: sign.into(), name, worth: 26_312.0, change: Some(-10.4) };
    known.coins.list = vec![price("BTC", ("Bitcoin", "Bitcoin"))];
    known.rates.list = dock_core::rates::MONEY.map(|(sign, name)| price(sign, name)).into();
    (known.coins.at, known.rates.at, known.rates.lost) = (now, now, true);
    known.sums.insert(0, ("1+2".to_string(), 1_234_567.89).into());
    known.zones = vec![("Hà Nội".into(), 7 * 3600), ("Los Angeles".into(), -8 * 3600), ("Auckland".into(), 13 * 3600)];
    known.windows = vec![(1, String::new())];
    for city in ["Hà Nội", "Los Angeles", "Auckland"] {
        known.things.add_city(city);
    }
    let things = &mut known.things;
    assert!(things.add_task("One") && things.add_task("Two") && things.add_note("Note"));
    things.add_colour([1, 2, 3]);
    things.add_day("A".into(), today + 888);
    things.add_day("B".into(), today - 888);
    things.add_reminder("Call".into(), now + 30.0 * HOUR);
    things.reminders.push(Reminder { text: "Meet".into(), at: now - 60.0, rang: true, done: false }.into());
    for _ in 0..3 {
        known.stopwatch.press(now - 88.0);
        known.stopwatch.lap(now);
    }
    let usage = r#""usage":{"output_tokens":888000,"input_tokens":888000,"cache_read_input_tokens":888000000}"#;
    let line = format!(
        r#"{{"type":"assistant","timestamp":"2026-12-23T05:47:00Z","message":{{"id":"a","model":"claude-opus-5-6",{usage}}}}}"#
    );
    known.claude.get_or_insert_default().take("f", [&*line].into_iter(), 1, 7 * 3600);
    content.config.widgets.week = Some(1_798_545_600);
}

/// Every page there is, with a name.
fn pages(content: &mut Content, full: bool, wide: &mut dyn FnMut(&str, f32, u16) -> f32) -> Vec<(String, Page)> {
    let mut all = Vec::new();
    let what = if full { "full" } else { "empty" };
    for &widget in Widget::ALL {
        let name = |part: &str| format!("{part} {widget:?} {what}");
        content.panels.open = Some(Panel::Widget(widget));
        if let Some(page) = content.widget_page(widget, wide) {
            all.push((name("widget"), page));
        }
        let (known, widgets) = (&content.shelf.known, &content.config.widgets);
        all.push((name("menu"), menus::widget_menu(widget, known, widgets)));
        // What is said over the bar and in the panel of the widgets is as wide as it has to be.
        let words = [hint(widget, widgets, known), glance(widget, known).map_or_else(String::new, |seen| seen.says)];
        let mut page = Page::default();
        for (n, words) in words.into_iter().enumerate() {
            page.put(n, [0.0; 4], crate::page::text(words, 13.0, 400, [1.0; 4], 1e4, Default::default()));
        }
        all.push((name("glance"), page));
    }
    all.push((format!("tray {what}"), content.tray_page(wide)));
    content.shelf.sorts = true;
    all.push((format!("tray sorted {what}"), content.tray_page(wide)));
    content.shelf.sorts = false;
    let small = content.shelf.known.tray.first();
    all.extend(small.map(|small| (format!("small {what}"), menus::small_menu(small, true))));
    all.push((format!("store {what}"), content.store_page(wide)));
    // With every widget there is, with none, and with only small ones.
    let usual = content.config.widgets.clone();
    for (name, put) in [("all", [Place::Drawer; 2]), ("none", [Place::Off; 2]), ("small", [Place::Drawer, Place::Off])]
    {
        for &widget in Widget::ALL {
            content.config.widgets.put(widget, put[usize::from(!widget.is_small())]);
        }
        all.push((format!("store with {name} {what}"), content.store_page(wide)));
    }
    content.config.widgets = usual;
    // What a widget asks before it does something.
    (content.shelf.known.asks, content.shelf.known.off) =
        (Some(Power::Restart), Some((content.shelf.known.now + 60.0 * 90.0, false)));
    all.push((format!("power on its way {what}"), content.widget_page(Widget::Power, wide).unwrap()));
    content.shelf.known.asks = Some(Power::ShutDown);
    (content.shelf.known.off, content.shelf.sets_week, content.shelf.finds) = (None, true, true);
    for widget in [Widget::Power, Widget::Claude, Widget::Weather] {
        all.push((format!("{widget:?} once more {what}"), content.widget_page(widget, wide).unwrap()));
    }
    (content.shelf.known.asks, content.shelf.sets_week, content.shelf.finds) = (None, false, false);
    // The rooms of the quick settings, with all that a network can say.
    for (room, picked, ends) in [
        (Room::Wifi, Some("A"), None),
        (Room::Wifi, Some("B"), Some(true)),
        (Room::Wifi, None, Some(false)),
        (Room::Bluetooth, None, None),
        (Room::Sound, None, None),
        (Room::Colours, None, None),
    ] {
        let shelf = &mut content.shelf;
        (shelf.room, shelf.picked, shelf.wrong) = (room, picked.map(Into::into), ends.is_some());
        shelf.known.around.failed = ends.map(|key| ("B".into(), key));
        shelf.known.around.joining = Some("C".into());
        shelf.calls = Some((2, true));
        all.push((
            format!("quick {room:?} {picked:?} {ends:?} {what}"),
            content.widget_page(Widget::Quick, wide).unwrap(),
        ));
    }
    let (around, friends) = (std::mem::take(&mut content.shelf.known.around), content.shelf.known.friends.take());
    for (room, on, hidden, none) in [
        (Room::Wifi, true, false, false),
        (Room::Wifi, true, true, false),
        (Room::Wifi, false, false, false),
        (Room::Bluetooth, true, false, false),
        (Room::Bluetooth, true, false, true),
        (Room::Bluetooth, false, false, false),
    ] {
        let known = &mut content.shelf.known;
        (known.links.wifi, known.links.bluetooth, known.around.hidden) = (Some(on), Some(on), hidden);
        (known.friends, content.shelf.room) = (none.then(Vec::new), room);
        all.push((
            format!("quick {room:?} {on} {hidden} {none} {what}"),
            content.widget_page(Widget::Quick, wide).unwrap(),
        ));
    }
    (content.shelf.known.around, content.shelf.known.friends) = (around, friends);
    (content.shelf.room, content.shelf.picked, content.shelf.calls) = (Room::All, None, None);
    (content.shelf.known.links.wifi, content.shelf.known.links.bluetooth) = (Some(true), Some(false));
    content.shelf.wrong = false;
    // Every page of the settings, and with everything open that can be.
    for tab in [Tab::Look, Tab::Dock, Tab::Icons, Tab::Switch, Tab::Motion, Tab::System] {
        content.go_to(tab, 0);
        all.push((format!("settings {tab:?} {what}"), content.settings_page(wide)));
        for button in ["Đưa về mặc định", "Reset all settings", "Nâng cao", "Advanced"] {
            press(content, button, wide);
        }
        all.push((format!("settings {tab:?} open {what}"), content.settings_page(wide)));
    }
    let used = content.config.options.font.clone();
    let families = ["Segoe UI Variable Display", "JetBrainsMono Nerd Font Propo"];
    let family = |name| Family { font: Font::new(name).unwrap(), viet: false };
    content.config.options.font = Font::new("A Font That Is Gone").unwrap();
    content.go_to(Tab::Icons, 0);
    all.push((format!("settings, own font {what}"), content.settings_page(wide)));
    content.list_fonts(true);
    content.take_fonts(families.map(family).to_vec());
    for typed in ["", "zzzz"] {
        write(content, typed);
        all.push((format!("settings, fonts {typed} {what}"), content.settings_page(wide)));
    }
    content.config.options.font = used;
    for group in 0..7 {
        content.go_to(Tab::Widgets, group);
        all.push((format!("settings, widgets {group} {what}"), content.settings_page(wide)));
    }
    for (name, page) in
        [("tools", menus::tools_menu()), ("dock", menus::dock_menu()), ("own", menus::own_menu(&Known::default()))]
    {
        all.push((name.into(), page));
    }
    let app = content.apps.list()[0].clone();
    for asks in [false, true] {
        all.push((format!("app, asks {asks}"), menus::app_menu(&app, &JumpList::default(), asks)));
    }
    let offers = [SC_RESTORE, SC_MOVE, SC_SIZE, SC_MINIMIZE, SC_MAXIMIZE, SC_CLOSE];
    all.push(("window".into(), menus::window_menu(&app, 1, &offers)));
    all.push(("update".into(), menus::update_menu("10.10.10", true)));
    // Start, and what it says about a file.
    let hit = Hit { path: r"D:\Docs\a.exe".into(), is_folder: false, size: Some(1536) };
    let first = content.start.apps.first().map(|app| View::App(app.key.clone()));
    let views = [View::Pinned, View::All, View::Recent, View::Account, View::File(hit.clone())];
    content.panels.open = Some(Panel::Start);
    for view in views.into_iter().chain(first) {
        content.go(view.clone());
        all.push((format!("start {view:?} {what}"), content.start_page(wide)));
    }
    content.go(View::Pinned);
    content.start.can_rest = (true, true);
    content.lay_over(Over::Powers);
    all.push((format!("start, power {what}"), content.start_page(wide)));
    for off in [Some((1e9, false)), None] {
        write(content, "1440");
        content.shelf.known.off = off;
        all.push((format!("start, power and minutes {what}"), content.start_page(wide)));
    }
    // On a small screen there is one column less.
    content.panels.set_look((853.0, 700.0), 1.0, false, 1.0);
    all.extend(content.widget_page(Widget::System, wide).map(|page| (format!("small System {what}"), page)));
    content.panels.set_look((1920.0, 1040.0), 1.0, false, 1.0);
    content.start.lacks = true;
    for (getting, failed) in [(false, false), (true, false), (false, true)] {
        (content.start.getting, content.start.failed) = (getting, failed);
        for over in [Over::Everything, Over::Nothing] {
            content.start.over = over;
            all.push((format!("start, {over:?} {getting} {failed} {what}"), content.start_page(wide)));
        }
    }
    (content.start.lacks, content.start.failed) = (false, false);
    for typed in ["zzzz", "a", "blue"] {
        write(content, typed);
        content.start.files = if typed == "a" { vec![hit.clone()] } else { Vec::new() };
        for (alone, getting, failed) in [
            (None, false, false),
            (Some(Alone::Missing), false, false),
            (Some(Alone::Stopped), false, false),
            (Some(Alone::Missing), true, false),
            (Some(Alone::Missing), false, true),
        ] {
            (content.start.alone, content.start.getting, content.start.failed) = (alone, getting, failed);
            all.push((format!("start, {typed} typed, {alone:?} {getting} {failed}"), content.start_page(wide)));
        }
        content.start.field = Default::default();
    }
    content.panels.open = Some(Panel::Notes);
    content.begin_board();
    content.inbox.day = content.shelf.known.today();
    for ahead in 0..7 {
        // Every day of the week, and a wrong hour.
        (content.inbox.day, content.shelf.wrong) = (content.shelf.known.today() + ahead, ahead == 1);
        all.push((format!("board {ahead} {what}"), content.board(wide)));
    }
    content.shelf.wrong = false;
    all
}

/// Clicks what this button does, if it is there.
fn press(content: &mut Content, words: &str, wide: &mut dyn FnMut(&str, f32, u16) -> f32) {
    let page = content.settings_page(wide);
    let does =
        page.parts.iter().find(|part| part.id == crate::page::id(("button", words))).and_then(|p| p.click.clone());
    does.into_iter().for_each(|does| _ = does(content));
}

/// Letters no English text has.
fn is_vietnamese(text: &str) -> bool {
    let known = ["Tiếng Việt"];
    !known.contains(&text) && text.chars().any(|c| "ăâđêôơư".contains(c) || ('\u{1ea0}'..='\u{1ef9}').contains(&c))
        || text.chars().any(|c| "ĂÂĐÊÔƠƯàáãèéìíòóõùúý".contains(c) && !known.contains(&text))
}

fn all_fits(speech: Speech) {
    let wrong = unfit(speech, Font::default());
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// What does not fit in this font.
fn unfit(speech: Speech, font: Font) -> Vec<String> {
    speak(speech);
    let smallest = if font == Font::default() { 1.0 } else { SMALLER };
    let mut wrong: Vec<String> = Vec::new();
    // This opens COM, which the texts need.
    let (mut content, _) = content();
    let mut sprites = Sprites::new(&Device::for_monitor(Default::default()).unwrap()).unwrap();
    sprites.set_font(&font);
    content.config.options.font = font;
    content.config.start = Some(StartLayout::default());
    content.config.speech = speech;
    let mut width = |text: &str, size: f32, weight: u16| {
        let line = TextLine { text: text.into(), size, weight, colour: [1.0; 4], symbol: false };
        sprites.width(&line, 1.0)
    };
    let mut all = pages(&mut content, false, &mut width);
    fill(&mut content);
    content.start.apps = vec![StartApp::new("App", "app", None), StartApp::new("Other", "other", None)];
    content.config.widgets.city = Some(City { name: "Paris".into(), latitude: 48.9, longitude: 2.3 });
    [Detail::Lunar].into_iter().for_each(|one| {
        if !content.config.widgets.shows(one) {
            content.config.widgets.flip(one)
        }
    });
    Widget::ALL.iter().for_each(|widget| content.config.widgets.put(*widget, Place::Drawer));
    content.config.options[Toggle::Banners] = true;
    all.extend(pages(&mut content, true, &mut width));
    assert!(all.len() > 200, "{}", all.len());
    // What has much to show uses the width of the screen. A long list may still scroll.
    for wide in [
        "tools",
        "widget Weather full",
        "widget Rates full",
        "widget System full",
        "widget Claude full",
        "board 0 full",
    ] {
        let (_, page) = all.iter().find(|(name, _)| name == wide).unwrap();
        assert!(page.size.0 > page.size.1, "{wide} {:?}", page.size);
    }
    for (name, page) in &all {
        let most = page.size.0 + 0.5;
        wrong.extend(page.parts.iter().filter(|part| part.rect[2] > most).map(|_| format!("{name}: over the edge")));
        for part in &page.parts {
            let Face::Text(block) = &part.face else { continue };
            for line in block.lines.iter().filter(|line| !line.symbol) {
                let (wide, words) = (width(&line.text, line.size, line.weight), &line.text);
                if speech == Speech::English && is_vietnamese(words) {
                    wrong.push(format!("{name}: \"{words}\" is not English"));
                }
                let room = block.widest.unwrap_or(f32::MAX);
                if wide > room / smallest + 0.5 {
                    wrong.push(format!("{name}: \"{words}\" is {wide:.0} wide and has {room:.0}"));
                }
            }
            if !name.contains("glance") && part.scrolls.is_none() && part.rect[3] > page.size.1 + 0.5 {
                wrong.push(format!("{name}: something ends at {:.0}, the page at {:.0}", part.rect[3], page.size.1));
            }
        }
    }
    wrong.sort();
    wrong.dedup();
    wrong
}

/// In a font that runs wider a line becomes a little smaller, but not below this.
const SMALLER: f32 = 0.7;

fn all_fits_in(fonts: impl Iterator<Item = Font>) {
    let mut wrong = Vec::new();
    for font in fonts {
        for speech in [Speech::Vietnamese, Speech::English] {
            wrong.extend(unfit(speech, font.clone()).into_iter().map(|one| format!("{}: {one}", font.family())));
        }
    }
    assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
}

/// The language is one for the whole program, and other tests run beside this one.
fn alone(test: &str) {
    let mut own = Command::new(std::env::current_exe().unwrap());
    let done = own.args(["--exact", test, "--ignored"]).output().unwrap();
    let said = String::from_utf8_lossy(&done.stdout);
    assert!(done.status.success() && said.contains("1 passed"), "{said}{}", String::from_utf8_lossy(&done.stderr));
}

/// Those that run widest, reach farthest aside or lack letters.
#[test]
fn everything_fits_in_other_fonts() {
    alone("fits::everything_fits_in_other_fonts_alone");
}

#[test]
#[ignore = "run by the one above, in a program of its own"]
fn everything_fits_in_other_fonts_alone() {
    let names = ["Sitka Text", "Cascadia Code", "Comic Sans MS", "Segoe Script", "Gabriola"];
    all_fits_in(names.into_iter().filter_map(Font::new));
}

#[test]
#[ignore = "takes a minute: every font of this computer"]
fn everything_fits_in_every_font() {
    all_fits_in(families().unwrap().into_iter().map(|family| family.font));
}

#[test]
fn everything_fits_in_vietnamese() {
    all_fits(Speech::Vietnamese);
}

#[test]
fn everything_fits_in_english() {
    alone("fits::everything_fits_in_english_alone");
}

#[test]
#[ignore = "run by the one above, in a program of its own"]
fn everything_fits_in_english_alone() {
    all_fits(Speech::English);
    // One thing is no "things".
    let (mut content, _) = content();
    let known = &mut content.shelf.known;
    let says = |known: &Known| glance(Widget::Bin, known).unwrap().says;
    known.thrown = 1;
    assert_eq!(says(known), "1 item");
    known.thrown = 2;
    assert_eq!(says(known), "2 items");
}
