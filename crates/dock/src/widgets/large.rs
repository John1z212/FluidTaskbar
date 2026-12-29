//! The small icons, all widgets that are not on the bar, and what the large ones open. Lengths are in units of 1/96 inch.

use dock_core::{
    clock::{passed_text, weekday_name},
    row::ItemKey,
    says,
    speech::{english, figures, say},
    weather::{Match, Weather, degrees},
    widgets::{Detail, Place, Widget},
};
use dock_render::Align;
use dock_system::{
    actions::{open, press_windows},
    busy::Load,
    links::{Link, Net},
    meters::{Battery, Heat, Reading},
    music::{Track, Wish},
    power::{Mode, Power},
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_A;

use super::{
    EMPTY, Glance, HOT, Known, TOO_WARM, battery_sign, cover_key, emoji, face, glance, is_play,
    links::{Door, Room, friends_say, wifi_says},
    net_name, net_signs, percent,
    sheet::{Knob, L, R, Sheet, WIDE},
    volume_signs,
    watch::{LOAD, pick_colour},
};
use crate::{
    content::Content,
    page::{DEEP, FILL, Face, GROOVE, INK, LINE, Page, Part, SOFT, Then, Width, block, drawn, id, symbol, text},
    settings::Tab,
    shelf::at_once,
    start::turn_off,
};

/// How tall the large and the small tiles are, how wide the small ones, and how far all of them
/// are apart.
const LARGE: f32 = 60.0;
const LITTLE: (f32, f32) = (93.0, 78.0);
const GAP: f32 = 8.0;
/// The free space around them.
const AROUND: f32 = 12.0;
/// More rows than this are not stacked before the panel gets twice as wide.
const STACKED: usize = 3;
/// What a key changes.
pub const NOTCH: f32 = 0.02;

/// So many programs that play something stand below a song.
const MOST_PLAYERS: usize = 4;
/// The panel of the widgets is no taller than this.
const TALLEST: f32 = 520.0;

impl Content {
    /// The small icons that are not on the bar.
    pub fn tray_page(&self, width: Width) -> Page {
        let mut sheet = Sheet::new(self, width, 14.0);
        sheet.tray();
        sheet.done(ItemKey::Drawer, id("tray"))
    }

    /// The widgets that are not on the bar: the large ones, and below them the small ones. In a
    /// row stand one large or three small ones, or twice as many if that would be too tall.
    pub fn store_page(&self, width: Width) -> Page {
        let mut sheet = Sheet::new(self, width, 14.0);
        let inside = self.config.widgets.at(Place::Drawer).chain(self.shelf.dropped.iter().copied());
        let (small, large): (Vec<Widget>, Vec<Widget>) = inside.partition(|widget| widget.is_small());
        let small = small.into_iter().filter_map(|widget| Some((widget, glance(widget, sheet.known)?)));
        let small: Vec<_> = small.collect();
        let twice = if large.len() + small.len().div_ceil(3) > STACKED { 2 } else { 1 };
        let at = |n: usize, size: f32| n as f32 * (size + GAP);
        let half = at(3, LITTLE.0) - GAP;
        let wide = 2.0 * AROUND + at(twice, half) - GAP;

        sheet.title(say("Kho tiện ích", "Widgets"), "");
        let (t, b, name) = (12.0, 40.0, say("Chọn tiện ích", "Choose widgets"));
        let l = wide - L - 26.0 - (sheet.width)(name, 13.0, 400).ceil();
        sheet.put("choose", [l - 8.0, t, wide - 8.0, b], Face::Area).does(|content| {
            content.open_settings();
            content.settings.tab = Tab::Widgets;
            content.panels.wake_caret();
            Then::Stay
        });
        sheet.put("choose sign", [l, t, l + 18.0, b], symbol('\u{E70F}', 13.0, INK));
        sheet.left("choose name", [l + 24.0, t, wide - 8.0, b], name, (13.0, 400, INK));
        sheet.y += 4.0;
        if small.is_empty() && large.is_empty() {
            sheet.nothing(&[say("Mọi tiện ích đang ở trên dock.", "All widgets are on the dock.")]);
        }
        let (fixed, top) = (sheet.page.parts.len(), sheet.y);
        for (n, widget) in large.iter().enumerate() {
            let l = AROUND + at(n % twice, half);
            // The last one takes what is free beside it.
            let r = if n + 1 == large.len() { wide - AROUND } else { l + half };
            sheet.tile((l, r, top + at(n / twice, LARGE)), *widget);
        }
        let first = top + at(large.len().div_ceil(twice), LARGE);
        for (n, (widget, seen)) in small.iter().enumerate() {
            let across = 3 * twice;
            sheet.little((AROUND + at(n % across, LITTLE.0), first + at(n / across, LITTLE.1)), *widget, seen);
        }
        let tall = first - top + at(small.len().div_ceil(3 * twice), LITTLE.1);
        let most = (self.panels.tall.min(TALLEST) - top - AROUND).max(LARGE);
        sheet.y = top + tall.min(most);
        if tall > most {
            sheet.page.scroll(0, fixed, [8.0, top, wide - 8.0, sheet.y], tall);
        }
        let page = sheet.done(ItemKey::Store, id("store"));
        Page { size: (wide, page.size.1 + 4.0 - GAP / 2.0), ..page }
    }
}

fn battery_text(battery: Battery) -> String {
    match battery {
        Battery { plugged: true, percent: 100, .. } => say("Đã sạc đầy", "Fully charged").into(),
        Battery { plugged: true, .. } => say("Đang cắm sạc", "Charging").into(),
        Battery { lasts: Some(minutes), .. } if minutes >= 60 => {
            let (hours, minutes) = (minutes / 60, minutes % 60);
            if hours < 10 {
                says!("Còn {hours} giờ {minutes} phút", "{hours} h {minutes} min left")
            } else {
                says!("Còn {hours} giờ", "{hours} h left")
            }
        }
        Battery { lasts: Some(minutes), .. } => says!("Còn {minutes} phút", "{minutes} min left"),
        Battery { lasts: None, .. } => say("Đang dùng pin", "On battery").into(),
    }
}

impl Sheet<'_> {
    /// A large one between `l` and `r`: what it shows on the bar, and what that is.
    fn tile(&mut self, (l, r, t): (f32, f32, f32), widget: Widget) {
        let more = [r - 36.0, t, r - 10.0, t + LARGE];
        let song = widget == Widget::Music;
        let silent = song && self.known.track.is_none();
        let tile = self.put((widget, "tile"), [l, t, r, t + LARGE], block(14.0, FILL));
        if !silent {
            tile.does(move |content| content.open_widget(widget));
        }
        let mut end = l + 14.0;
        let accent = self.accent(1.0);
        if let Some((wide, parts)) = face(widget, &self.content.config.widgets, self.known, accent, self.width) {
            end = l + wide;
            for inner in parts {
                let [a, b, c, d] = inner.rect;
                // The button that plays goes to the end, where the others have their arrow.
                let plays = song && is_play(wide, a + 1.0);
                let rect = if plays { [more[0], b + t, more[2], d + t] } else { [a + l, b + t, c + l, d + t] };
                self.page.parts.push(Part { id: id(("tile", inner.id)), rect, ..inner });
            }
        }
        let says = match widget {
            Widget::Music if silent => say("Không có nhạc đang phát", "No music is playing"),
            Widget::Music => "",
            Widget::Weather => self.content.config.widgets.city.as_ref().map_or("", |city| &city.name),
            Widget::Quick => net_name(&self.known.links.net),
            _ => widget.name(),
        };
        if song && !silent {
            self.put((widget, "play"), more, Face::Area).does(|content| {
                content.shelf.ask_music(Wish::PlayPause);
                Then::Stay
            });
        } else {
            let align = if silent { Align::Left } else { Align::Right };
            let rect = [end + 8.0, t, more[0] - 2.0, t + LARGE];
            self.put((widget, "says"), rect, text(says, 13.0, 400, SOFT, rect[2] - rect[0], align));
        }
        if !song {
            self.put((widget, "more"), more, symbol('\u{E76C}', 11.0, SOFT));
        }
    }

    /// A small one: its sign, the one thing worth knowing, and its name.
    fn little(&mut self, (l, t): (f32, f32), widget: Widget, seen: &Glance) {
        let (wide, tall) = LITTLE;
        let (ink, soft) = if seen.on { (DEEP, DEEP) } else { (INK, SOFT) };
        let bed = block(14.0, if seen.on { self.accent(0.92) } else { FILL });
        self.put((widget, "tile"), [l, t, l + wide, t + tall], bed)
            .does(move |content| at_once(widget).unwrap_or_else(|| content.open_widget(widget)));
        let sign = symbol(seen.sign, 18.0, if seen.calls { HOT } else { ink });
        self.put((widget, "sign"), [l + 8.0, t + 7.0, l + 32.0, t + 33.0], sign);
        let (from, to) = (l + 10.0, l + wide - 4.0);
        self.left((widget, "says"), [from, t + 35.0, to, t + 53.0], &*seen.says, (13.0, 600, ink));
        self.left((widget, "name"), [from, t + 53.0, to, t + 70.0], widget.name(), (11.5, 400, soft));
    }

    pub fn quick(&mut self) {
        let known = self.known;
        let Known { links, volume, brightness, mix, .. } = known;
        // The door to the networks says which one it is.
        if !matches!(links.net, Net::Wifi(..)) || links.wifi.is_none() {
            let (t, b) = (self.y, self.y + 26.0);
            self.put("net sign", [L, t, L + 20.0, b], symbol(net_signs(&links.net).0, 15.0, INK));
            self.left("net", [L + 30.0, t, R, b], net_name(&links.net), (14.0, 600, INK));
            self.y = b + 10.0;
        }
        let friends = friends_say(known.friends.as_deref(), links.bluetooth == Some(true));
        let loud = volume.is_some_and(|(_, muted)| !muted);
        let output = mix.outputs.iter().find(|output| output.on).map_or("", |output| &output.name);
        let flies = known.flies();
        let mut doors = Vec::new();
        if let Some(on) = links.wifi {
            let (says, turns) =
                (wifi_says(&links.net, on), |content: &mut Content, on| content.shelf.turn(Link::Wifi, on));
            doors.push(Door { sign: '\u{E701}', name: "Wi-Fi", says, on, turns, room: Some(Room::Wifi) });
        }
        if let Some(on) = links.bluetooth {
            let turns = |content: &mut Content, on| content.shelf.turn(Link::Bluetooth, on);
            let (sign, name) = ('\u{E702}', "Bluetooth");
            doors.push(Door { sign, name, says: &friends, on, turns, room: Some(Room::Bluetooth) });
        }
        doors.push(Door {
            sign: if loud { '\u{E767}' } else { '\u{E74F}' },
            name: say("Âm thanh", "Sound"),
            says: if volume.is_some() && !loud { say("Đã tắt tiếng", "Muted") } else { output },
            on: loud,
            turns: |content, on| content.shelf.mute(!on),
            room: Some(Room::Sound),
        });
        if let Some(on) = flies {
            doors.push(Door {
                sign: '\u{E709}',
                name: say("Máy bay", "Airplane"),
                says: if on { say("Đang bật", "On") } else { say("Đang tắt", "Off") },
                on,
                turns: |content, on| content.shelf.fly(on),
                room: None,
            });
        }
        for pair in doors.chunks(2) {
            let wide = (R - L + GAP) / pair.len() as f32 - GAP;
            for (n, door) in pair.iter().enumerate() {
                let l = L + n as f32 * (wide + GAP);
                self.door((l, l + wide), door);
            }
            self.y += 60.0;
        }
        if let Some(percent) = brightness {
            let at = f32::from(*percent) / 100.0;
            let sets = |content: &mut Content, along: f32, _| {
                content.shelf.set_brightness((along * 100.0).round() as u8);
            };
            self.level(Knob { key: id("brightness"), at, step: 0.05, sets }, '\u{E706}', at);
        }
        if let Some((at, _)) = *volume {
            let sets = |content: &mut Content, along, _| content.shelf.set_volume(along);
            self.level(Knob { key: id("volume"), at, step: NOTCH, sets }, volume_signs(*volume).0, at);
        }
        self.y += 6.0;
        self.switches();
        self.line("end");
        self.foot();
    }

    /// The small tiles: what is switched or taken with one click.
    fn switches(&mut self) {
        const TALL: f32 = 56.0;
        const ACROSS: usize = 4;
        let (known, mix) = (self.known, &self.known.mix);
        // Until the programs that play and hear are known, nobody knows whether there is a microphone.
        let mic = mix.mic.or((mix.outputs.is_empty() && mix.inputs.is_empty()).then_some(false));
        let mode = match known.mode {
            Some(Mode::Saving) => say("Tiết kiệm", "Saver"),
            Some(Mode::Fast) => say("Hiệu suất", "Fast"),
            _ => say("Cân bằng", "Balanced"),
        };
        type Turns = fn(&mut Content, bool) -> Then;
        let all: [(char, &str, Option<bool>, Turns); 8] = [
            ('\u{EC4A}', mode, known.mode.map(|mode| mode != Mode::Balanced), |content, _| {
                let next = content.shelf.known.mode.map(Mode::next);
                next.into_iter().for_each(|next| content.shelf.set_mode(next));
                Then::Stay
            }),
            ('\u{E708}', say("Yên tĩnh", "Quiet"), self.content.inbox.quiet, Content::hush),
            ('\u{F08C}', say("Đèn đêm", "Night light"), known.warm, |content, on| {
                content.shelf.set_warm(on);
                Then::Stay
            }),
            ('\u{E793}', say("Tối", "Dark"), Some(known.dark), |content, on| {
                content.shelf.go_dark(on);
                Then::Stay
            }),
            ('\u{EC32}', say("Giữ thức", "Stay awake"), Some(known.awake), |content, on| {
                content.shelf.stay_awake(on);
                Then::Stay
            }),
            ('\u{EC54}', say("Tắt mic", "Mic off"), mic, |content, on| {
                content.shelf.mute_mic(on);
                Then::Stay
            }),
            ('\u{EF20}', say("Chụp ảnh", "Screenshot"), Some(false), |_, _| {
                open("ms-screenclip:", |_| {});
                Then::Leave
            }),
            ('\u{EF3C}', say("Lấy mã màu", "Pick color"), Some(false), |_, _| pick_colour()),
        ];
        let all: Vec<_> =
            all.into_iter().filter_map(|(sign, name, on, turns)| Some((sign, name, on?, turns))).collect();
        let wide = (R - L + GAP) / ACROSS as f32 - GAP;
        let top = self.y;
        for (n, (sign, name, on, turns)) in all.iter().copied().enumerate() {
            let l = L + (n % ACROSS) as f32 * (wide + GAP);
            let (t, r) = (top + (n / ACROSS) as f32 * (TALL + GAP), l + wide);
            let (ink, bed) = if on { (DEEP, self.accent(0.92)) } else { (INK, FILL) };
            let tile = self.put(("switch", sign), [l, t, r, t + TALL], block(13.0, bed));
            tile.does(move |content| turns(content, !on));
            if sign == '\u{EF3C}' {
                tile.more(|content| content.enter(Room::Colours));
            }
            self.put(("switch sign", sign), [l, t + 6.0, r, t + 32.0], symbol(sign, 17.0, ink));
            self.middle(("switch name", sign), [l + 1.0, t + 33.0, r - 1.0, t + 50.0], name, (11.0, 400, ink));
        }
        self.y = top + all.len().div_ceil(ACROSS) as f32 * (TALL + GAP) - GAP;
    }

    /// The charge, and the way to what is not here.
    fn foot(&mut self) {
        const STEP: f32 = 31.0;
        type Does = fn(&mut Content) -> Then;
        let all: [(char, Does); 4] = [
            ('\u{E7E8}', Content::open_powers),
            ('\u{E713}', |content| {
                content.open_settings();
                Then::Stay
            }),
            ('\u{E72E}', |_| turn_off(Power::Lock)),
            ('\u{E9E9}', |_| {
                press_windows(Some(VK_A));
                Then::Close
            }),
        ];
        let (t, b) = (self.y, self.y + 30.0);
        for (n, (sign, does)) in all.into_iter().enumerate() {
            let x = R - 9.0 - n as f32 * STEP;
            let rect = [x - STEP / 2.0, t, x + STEP / 2.0, b];
            self.put(("foot", sign), rect, Face::Area).does(does);
            self.put(("foot sign", sign), rect, symbol(sign, 16.0, INK));
        }
        self.charge(R - 9.0 - 3.5 * STEP - 4.0, (t, b));
        self.y = b;
    }

    /// The battery, how full it is, and how long it lasts, up to `r`.
    fn charge(&mut self, r: f32, (t, b): (f32, f32)) {
        let Some(battery) = self.known.battery else { return };
        self.put("battery sign", [L, t, L + 20.0, b], drawn(battery_sign(battery), INK));
        let percent = format!("{}%", battery.percent);
        let l = L + 28.0;
        let end = l + (self.width)(&percent, 13.0, 600).ceil() + 1.0;
        self.left("battery value", [l, t, end, b], percent, (13.0, 600, INK));
        self.left("battery", [end + 8.0, t, r, b], battery_text(battery), (12.0, 400, SOFT));
    }

    pub fn music(&mut self, track: &Track) {
        let tone = track.cover.as_ref().map_or(self.accent(1.0), |cover| {
            let [r, g, b] = cover.tone;
            [r, g, b, 1.0]
        });
        let (wide, t) = (R - L, L);
        if let Some(cover) = &track.cover {
            let face = Face::Cover { key: cover_key(cover), radius: 14.0 };
            self.put(("cover", cover.print), [L, t, R, t + wide], face);
            self.y = t + wide + 12.0;
        } else {
            self.put("no cover", [L, t, R, t + 120.0], block(14.0, EMPTY));
            self.put("note", [L, t, R, t + 120.0], symbol('\u{E8D6}', 38.0, SOFT));
            self.y = t + 132.0;
        }
        let y = self.y;
        self.left("title", [L, y, R, y + 22.0], &*track.title, (15.0, 600, INK));
        self.y += 22.0;
        if !track.artist.is_empty() {
            self.left("artist", [L, y + 22.0, R, y + 41.0], &*track.artist, (13.0, 400, SOFT));
            self.y += 19.0;
        }
        if track.length > 0.0 {
            let (key, at, y) = (id("song"), (track.now() / track.length) as f32, self.y + 14.0);
            let shown = self.held(key, at);
            // The song goes on where it is let go of.
            let sets = |content: &mut Content, along: f32, done| {
                if done {
                    content.shelf.go(along.into());
                }
            };
            let knob = Knob { key, at, step: (5.0 / track.length) as f32, sets };
            self.track(knob, shown, (L + 2.0, R - 2.0), y, tone, track.seeks);
            let at = passed_text(f64::from(shown) * track.length);
            self.left("at", [L, y + 9.0, L + 80.0, y + 25.0], at, (11.5, 400, SOFT));
            self.right("length", [R - 80.0, y + 9.0, R, y + 25.0], passed_text(track.length), (11.5, 400, SOFT));
            self.y = y + 23.0;
        }
        self.y += 6.0;
        let middle = self.y + 23.0;
        let all = [
            (-66.0, 40.0, '\u{F8AC}', 16.0, "previous", track.previous.then_some(Wish::Previous)),
            (0.0, 46.0, if track.playing { '\u{F8AE}' } else { '\u{F5B0}' }, 17.0, "play", Some(Wish::PlayPause)),
            (66.0, 40.0, '\u{F8AD}', 16.0, "next", track.next.then_some(Wish::Next)),
        ];
        for (x, side, sign, size, name, wish) in all {
            let (x, half, main) = (WIDE / 2.0 + x, side / 2.0, x == 0.0);
            let rect = [x - half, middle - half, x + half, middle + half];
            let ink = if main { DEEP } else { [INK[0], INK[1], INK[2], if wish.is_some() { 1.0 } else { 0.3 }] };
            let bed = self.put(("music", name), rect, if main { block(half, INK) } else { Face::Area });
            if let Some(wish) = wish {
                bed.does(move |content| {
                    content.shelf.ask_music(wish);
                    Then::Stay
                });
            }
            self.put(("music sign", name), rect, symbol(sign, size, ink));
        }
        self.y = middle + 28.0;
        // Several programs play: the dock follows the music, unless one is chosen here.
        if track.sources.len() > 1 {
            self.line("players");
            for player in track.sources.iter().take(MOST_PLAYERS) {
                let (app, on) = (player.app.clone(), player.app == track.app);
                let t = self.y;
                self.choice(("player", &*player.app), &player.name, on, move |content| {
                    content.shelf.listen_to(app.clone());
                    Then::Stay
                });
                if player.playing {
                    let sign = [R - 20.0, t, R, self.y];
                    self.put(("player plays", &*player.app), sign, symbol('\u{E767}', 13.0, SOFT));
                }
            }
        }
    }

    /// How long each app was used, and beside that how busy the computer is and who keeps it so.
    pub fn system(&mut self) {
        /// How wide and how tall a card is, and what lies at the foot of the page.
        const CARD: (f32, f32) = (196.0, 148.0);
        const FOOT: f32 = 43.0;
        let top = self.y;
        self.usage();
        if self.content.panels.room().0 < 3.0 * WIDE {
            return self.beside(top, Self::narrow_system);
        }
        let known = self.known;
        let past = &known.readings;
        let now = past.list.back().copied().unwrap_or_default();
        let gigabytes = |bytes: u64| bytes as f64 / (1u64 << 30) as f64;
        let cores = known.machine.cores;
        let cores = if cores == 0 { String::new() } else { says!("{cores} nhân", "{cores} cores") };
        let ram = figures(format!("{:.1} / {:.1} GB", gigabytes(now.ram_used), gigabytes(now.ram_all)));
        type Of = fn(&Reading) -> f32;
        let all: [(Detail, String, Of); 3] = [
            (Detail::Processor, cores, |r| r.cpu),
            (Detail::Memory, ram, |r| r.ram),
            (Detail::Graphics, known.machine.card.clone(), |r| r.gpu),
        ];
        for (n, (detail, more, of)) in all.into_iter().enumerate() {
            let l = WIDE + L + n as f32 * (CARD.0 + 10.0);
            self.card([l, top, l + CARD.0, top + CARD.1], detail, more, of);
        }
        let (busy, below, used) = (&known.busy, top + CARD.1 + 16.0, self.y);
        self.column(1, below, |sheet| sheet.loads(say("Ngốn CPU", "Using CPU"), &busy.cpu, |load| load.cpu));
        let all = now.ram_all.max(1) as f32;
        self.column(2, below, |sheet| {
            sheet.loads(say("Ngốn RAM", "Using RAM"), &busy.ram, |load| load.ram as f32 / all);
        });
        let line = (below + 32.0 + 4.0 * LOAD).max(used - FOOT) + 6.0;
        self.put(("line", "end"), [WIDE + L, line, 2.0 * WIDE + R, line + 1.0], block(0.0, LINE));
        self.column(1, line + 7.0, |sheet| {
            let (t, b) = (sheet.y, sheet.y + 30.0);
            sheet.charge(R, (t, b));
            sheet.y = b;
        });
        self.column(2, line + 7.0, |sheet| {
            let (t, b) = (sheet.y, sheet.y + 30.0);
            sheet.task_manager((t, b));
            sheet.y = b;
        });
        self.put("beside", [WIDE, top, WIDE + 1.0, self.y], block(0.0, LINE));
    }

    /// The way to the Task Manager, at the right. Returns where it begins.
    fn task_manager(&mut self, (t, b): (f32, f32)) -> f32 {
        let name = "Task Manager";
        let l = R - (self.width)(name, 13.0, 400).ceil() - 1.0;
        self.put("tasks", [l - 34.0, t, R + 8.0, b], Face::Area).does(|_| {
            open("taskmgr.exe", |_| {});
            Then::Close
        });
        self.put("tasks sign", [l - 26.0, t, l - 8.0, b], symbol('\u{E9D9}', 14.0, INK));
        self.left("tasks name", [l, t, R, b], name, (13.0, 400, INK));
        l - 34.0
    }

    /// The same in one column, for a screen that has no room for more.
    fn narrow_system(&mut self) {
        let (known, accent) = (self.known, self.accent(1.0));
        let now = known.readings.list.back().copied().unwrap_or_default();
        let gpu = match known.heat {
            Heat::Celsius(celsius) => format!("{} · {}", percent(now.gpu), self.degrees(celsius)),
            _ => percent(now.gpu),
        };
        let all = [
            (Detail::Processor, percent(now.cpu), now.cpu),
            (Detail::Memory, percent(now.ram), now.ram),
            (Detail::Graphics, gpu, now.gpu),
        ];
        for (detail, says, level) in all {
            self.gauge(detail, detail.name(), says, level, if level > 0.9 { HOT } else { accent });
        }
        self.y += 4.0;
        let few = |loads| <[Load]>::get(loads, ..3).unwrap_or(loads);
        self.loads(say("Ngốn CPU", "Using CPU"), few(&known.busy.cpu), |load| load.cpu);
        self.y -= LOAD;
        let all = now.ram_all.max(1) as f32;
        self.loads(say("Ngốn RAM", "Using RAM"), few(&known.busy.ram), |load| load.ram as f32 / all);
        self.y -= LOAD;
        let (t, b) = (self.y, self.y + 30.0);
        let l = self.task_manager((t, b));
        self.charge(l - 8.0, (t, b));
        self.y = b;
    }

    /// How much of one thing is in use: now as a ring, and over the last minute as columns.
    fn card(&mut self, [l, t, r, b]: [f32; 4], detail: Detail, more: String, of: fn(&Reading) -> f32) {
        const RING: f32 = 74.0;
        const IN: f32 = 13.0;
        const FULL: [f32; 4] = [0.984, 0.749, 0.141, 1.0];
        const OVER: [f32; 4] = [0.973, 0.443, 0.443, 1.0];
        let (known, past) = (self.known, &self.known.readings);
        // What looks the same is no new frame.
        let level = (past.list.back().map_or(0.0, of).clamp(0.0, 1.0) * 100.0).round() / 100.0;
        let colour = match level {
            0.9.. => OVER,
            0.7.. => FULL,
            _ => self.accent(1.0),
        };
        self.put((detail, "card"), [l, t, r, b], block(16.0, FILL));
        let ring = [l + IN, t + IN, l + IN + RING, t + IN + RING];
        self.put((detail, "ring"), ring, Face::Ring { level, colour, thick: 7.0 });
        self.middle((detail, "now"), ring, percent(level), (15.0, 600, INK));
        let heat = known.heat;
        let warmth = match heat {
            _ if detail != Detail::Graphics => None,
            Heat::Celsius(celsius) => Some(self.degrees(celsius)),
            Heat::Rests => Some(say("Đang nghỉ", "Asleep").into()),
            Heat::Unknown => None,
        };
        let (l_text, r_text) = (ring[2] + 11.0, r - 6.0);
        let mut y = (ring[1] + ring[3]) / 2.0 - if warmth.is_some() { 30.0 } else { 20.0 };
        self.left((detail, "name"), [l_text, y, r_text, y + 21.0], detail.name(), (15.0, 600, INK));
        y += 21.0;
        self.left((detail, "more"), [l_text, y, r_text, y + 19.0], more, (12.0, 400, SOFT));
        if let Some(warmth) = warmth {
            let ink = if matches!(heat, Heat::Celsius(celsius) if celsius >= TOO_WARM) { HOT } else { INK };
            self.put(
                (detail, "warm sign"),
                [l_text - 2.0, y + 20.0, l_text + 14.0, y + 40.0],
                symbol('\u{E9CA}', 13.0, ink),
            );
            self.left((detail, "warm"), [l_text + 18.0, y + 20.0, r_text, y + 40.0], warmth, (13.0, 600, ink));
        }
        let place = [l + IN, ring[3] + 12.0, r - IN, b - IN];
        self.bars(detail, place, past.list.iter().map(of), past.count, 0.9);
    }

    pub fn weather(&mut self) {
        let city = self.content.config.widgets.city.as_ref().map_or("", |city| &city.name);
        let (t, b) = (self.y - 2.0, self.y + 26.0);
        self.left("city", [L, t, R - 40.0, b], city, (15.0, 600, INK));
        let change = [R - 30.0, t, R + 2.0, b + 2.0];
        self.put("change", change, Face::Area).does(Content::find_city);
        self.put("change sign", change, symbol('\u{E70F}', 13.0, INK));
        self.y = b + 4.0;
        let Some(now) = &self.known.weather else {
            let lost = self.known.lost;
            let words = if lost {
                say("Không kết nối được, dock sẽ tự thử lại.", "Could not connect. The dock will try again by itself.")
            } else {
                say("Đang xem thời tiết", "Loading the weather")
            };
            self.left(("nothing", lost), [L, self.y, R, self.y + 56.0], words, (13.0, 400, SOFT));
            self.y += 60.0;
            return;
        };
        self.now(now);
        self.line("hours");
        self.hours(now);
        self.left(
            "source",
            [L, self.y, R, self.y + 18.0],
            say("Nguồn: Open-Meteo", "Source: Open-Meteo"),
            (11.0, 400, SOFT),
        );
        self.y += 18.0;
        self.beside(14.0, |sheet| sheet.days(now));
    }

    pub fn degrees(&self, celsius: f32) -> String {
        degrees(celsius, self.content.config.widgets.shows(Detail::Fahrenheit))
    }

    fn now(&mut self, now: &Weather) {
        let y = self.y;
        let sky = text(emoji(now.sky, now.night), 46.0, 400, INK, 90.0, Align::Middle);
        self.put("sky", [L - 6.0, y, L + 62.0, y + 66.0], sky);
        let warm = text(self.degrees(now.celsius), 42.0, 300, INK, 110.0, Align::Left);
        self.put("degrees", [L + 70.0, y, L + 160.0, y + 66.0], warm);
        let (damp, wind) = (now.damp, now.wind.round() as i32);
        let mut rows =
            vec![now.sky.name(now.night).to_string(), says!("Như {}", "Feels like {}", self.degrees(now.feels))];
        if english() {
            // Together they are too long.
            rows.extend([format!("Humidity {damp}%"), format!("Wind {wind} km/h")]);
        } else {
            rows.push(format!("Ẩm {damp}%, gió {wind} km/h"));
        }
        let (tall, all) = (if rows.len() > 3 { 16.0 } else { 18.0 }, rows.len() as f32);
        for (n, words) in rows.into_iter().enumerate() {
            let t = y + 33.0 + (n as f32 - all / 2.0) * tall;
            let pen = if n == 0 { (13.0, 600, INK) } else { (12.0, 400, SOFT) };
            self.left(("now", n), [L + 158.0, t, R, t + tall], words, pen);
        }
        self.y = y + 68.0;
    }

    fn hours(&mut self, now: &Weather) {
        let (wide, y, accent) = ((R - L) / 6.0, self.y, self.accent(1.0));
        // Every other one: there is no room for more to be read at a glance.
        for (n, hour) in now.hours.iter().step_by(2).take(6).enumerate() {
            let l = L + n as f32 * wide;
            let rain = hour.rain.filter(|rain| *rain >= 30).map(|rain| format!("{rain}%"));
            let rows = [
                ("at", 0.0, 18.0, Some(says!("{} giờ", "{}:00", hour.hour)), (11.5, 400, SOFT)),
                ("sky", 18.0, 30.0, Some(emoji(hour.sky, hour.night).into()), (20.0, 400, INK)),
                ("rain", 47.0, 14.0, rain, (11.0, 600, accent)),
                ("degrees", 61.0, 20.0, Some(self.degrees(hour.celsius)), (13.0, 600, INK)),
            ];
            for (what, t, tall, words, (size, weight, ink)) in rows {
                let face = words.map_or(Face::Area, |words| text(words, size, weight, ink, wide, Align::Middle));
                self.put(("hour", n, what), [l, y + t, l + wide, y + t + tall], face);
            }
        }
        self.y = y + 82.0;
    }

    fn days(&mut self, now: &Weather) {
        const TALL: f32 = 30.0;
        let coldest = now.days.iter().map(|day| day.low).fold(f32::MAX, f32::min);
        let warmest = now.days.iter().map(|day| day.high).fold(f32::MIN, f32::max);
        let (from, to, accent) = (L + 148.0, R - 42.0, self.accent(1.0));
        let x = |celsius: f32| from + (to - from) * (celsius - coldest) / (warmest - coldest).max(0.1);
        for (n, day) in now.days.iter().enumerate() {
            let (t, b) = (self.y, self.y + TALL);
            let middle = (t + b) / 2.0;
            let name = if n == 0 { say("Hôm nay", "Today") } else { weekday_name(day.weekday) };
            self.left(("day", n), [L, t, L + 74.0, b], name, (13.0, 400, INK));
            let sky = text(emoji(day.sky, false), 17.0, 400, INK, 40.0, Align::Middle);
            self.put(("day sky", n), [L + 74.0, t, L + 106.0, b], sky);
            let low = text(self.degrees(day.low), 13.0, 400, SOFT, 36.0, Align::Right);
            self.put(("low", n), [L + 104.0, t, L + 138.0, b], low);
            self.put(("range", n), [from, middle - 2.0, to, middle + 2.0], block(2.0, GROOVE));
            let (l, r) = (x(day.low), x(day.high).max(x(day.low) + 4.0));
            self.put(("span", n), [l, middle - 2.0, r.min(to), middle + 2.0], block(2.0, accent));
            self.right(("high", n), [R - 34.0, t, R, b], self.degrees(day.high), (13.0, 600, INK));
            self.y = b;
        }
        self.y += 4.0;
    }

    /// Looks for a place whose weather is to be shown.
    pub fn find(&mut self) {
        let shelf = &self.content.shelf;
        let (t, b) = (self.y - 2.0, self.y + 24.0);
        let back = self.content.config.widgets.city.is_some();
        if back {
            let rect = [L - 4.0, t, L + 24.0, b];
            self.put("back", rect, Face::Area).does(|content| {
                content.shelf.finds = false;
                Then::Stay
            });
            self.put("back sign", rect, symbol('\u{E72B}', 12.0, INK));
        }
        let l = if back { L + 32.0 } else { L };
        self.left("find", [l, t, R, b], say("Xem thời tiết ở đâu", "Weather for which place?"), (15.0, 600, INK));
        self.field('\u{E721}', say("Tên thành phố", "City name"), (b + 8.0, b + 46.0));
        self.y = b + 54.0;
        let typed = shelf.field.text().trim();
        let found = shelf.cities.as_ref().filter(|(name, _)| name.trim() == typed && !typed.is_empty());
        let says = match found {
            Some((_, Some(list))) if list.is_empty() => {
                Some(say("Không có nơi nào tên như vậy.", "No place with that name."))
            }
            Some((_, Some(list))) => {
                list.iter().enumerate().for_each(|(n, found)| self.found(n, found));
                None
            }
            Some((_, None)) => Some(say(
                "Không kết nối được. Kiểm tra mạng rồi thử lại.",
                "Could not connect. Check your network and try again.",
            )),
            None => shelf.asked.then_some(say("Đang tìm", "Searching")),
        };
        if let Some(words) = says {
            self.left(("says", words), [L + 6.0, self.y, R, self.y + 30.0], words, (13.0, 400, SOFT));
            self.y += 32.0;
        }
        let note =
            say("Tên bạn gõ được gửi tới Open-Meteo để tìm.", "The name you type is sent to Open-Meteo to search.");
        self.left("note", [L, self.y + 2.0, R, self.y + 20.0], note, (11.5, 400, SOFT));
        self.y += 22.0;
    }

    fn found(&mut self, n: usize, Match { city, region }: &Match) {
        let (t, b, chosen) = (self.y, self.y + 42.0, city.clone());
        let row = self.put(("match", n), [L - 6.0, t, R + 6.0, b], Face::Area).does(move |content| {
            (content.config.widgets.city, content.shelf.finds) = (Some(chosen.clone()), false);
            (content.wants.save, content.wants.look) = (true, true);
            Then::Stay
        });
        let row = row.id;
        self.page.first.get_or_insert(row);
        let (from, to) = if region.is_empty() { (12.0, 30.0) } else { (4.0, 21.0) };
        self.left(("match name", n), [L + 6.0, t + from, R - 6.0, t + to], &*city.name, (13.0, 600, INK));
        if !region.is_empty() {
            self.left(("match region", n), [L + 6.0, t + 21.0, R - 6.0, t + 38.0], &**region, (12.0, 400, SOFT));
        }
        self.y = b;
    }
}
