//! The settings: six pages of one large sheet of glass. Every change shows on the dock at once.
//! Lengths are in units of 1/96 inch.

use std::{hash::Hash, mem::replace, rc::Rc};

use dock_core::{
    config::{AltTab, Config, Hover, Maximized, WinKeyFor, WinTab},
    find::{plain, rank},
    flight::Style,
    mix::{Colour, FULL, Mix},
    options::{Accent, Behind, Font, Marks, Options, Paint, Preset, Skin, Slider, Tint, Toggle, Usual},
    says,
    scenery::Show,
    speech::{Speech, say, speak, told},
    stain::stain,
    widgets::{Detail, Place, Widget},
    zones::{Block, Way},
};
use dock_render::{Align, Family, families};
use dock_system::{
    actions::open, autostart::Autostart, com::aside, files::pick_folder, home::data_dir, log, swipe::has_touchpad,
};

use crate::{
    content::Content,
    page::{DEEP, Does, Face, GROOVE, Grip, INK, Page, SOFT, Slide, Then, Width, block, symbol, text},
    panels::Panel,
    sources::later,
    text_field::TextField,
};

const WIDE: f32 = 704.0;
/// On a low screen it is less tall and scrolls.
const TALL: f32 = 486.0;
/// The list of pages on the left.
const SIDE: f32 = 172.0;
const PAD: f32 = 8.0;
/// Where the settings begin and end.
const L: f32 = SIDE + 22.0;
const R: f32 = WIDE - 26.0;
/// Where the names end and what can be set begins.
const M: f32 = L + 132.0;
const HEAD: f32 = 58.0;
const ROW: f32 = 38.0;
const PILL: f32 = 30.0;
/// Between two groups of settings.
const REST: f32 = 12.0;
/// A row of the order, and where the first one begins.
const BLOCK: f32 = 30.0;
const BLOCKS: f32 = HEAD + 34.0 + REST + 29.0;
const SHADE: [f32; 4] = [0.0, 0.0, 0.0, 0.16];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tab {
    #[default]
    Look,
    Dock,
    Icons,
    Widgets,
    Switch,
    Motion,
    System,
}

const TABS: [(Tab, (&str, &str), char); 7] = [
    (Tab::Look, ("Giao diện", "Look"), '\u{E790}'),
    (Tab::Dock, ("Dock", "Dock"), '\u{E90E}'),
    (Tab::Icons, ("Icon và chữ", "Icons & text"), '\u{E8A9}'),
    (Tab::Widgets, ("Tiện ích", "Widgets"), '\u{ECAA}'),
    (Tab::Switch, ("Alt+Tab, Win+Tab", "Alt+Tab, Win+Tab"), '\u{E7C4}'),
    (Tab::Motion, ("Chuyển động", "Motion"), '\u{E916}'),
    (Tab::System, ("Hệ thống", "System"), '\u{E770}'),
];

/// The widgets, in groups that fit on a page. The last is none: the order of those on the dock.
const GROUPS: [((&str, &str), &[Widget]); 7] = [
    (("Máy", "PC"), &[Widget::System, Widget::Net, Widget::Disks, Widget::Bin]),
    (("Điều khiển", "Controls"), &[Widget::Quick, Widget::Language, Widget::Desktop, Widget::Title]),
    (("Thời gian", "Time"), &[Widget::Timer, Widget::Pomodoro, Widget::Stopwatch, Widget::Days, Widget::Cities]),
    (
        ("Ghi nhanh", "Quick notes"),
        &[Widget::Tasks, Widget::Notes, Widget::Files, Widget::Calc, Widget::Clips, Widget::Recent],
    ),
    (("Theo dõi", "Tracking"), &[Widget::InUse, Widget::Devices, Widget::Claude]),
    (
        ("Tin và nhạc", "News & music"),
        &[Widget::Music, Widget::Lyrics, Widget::Waves, Widget::Weather, Widget::Rates, Widget::Coins],
    ),
    (("Thứ tự", "Order"), &[]),
];
/// Where these are in `GROUPS`: below them stands more than the widgets.
const MACHINE: usize = 0;
const TIME: usize = 2;
const NEWS: usize = 5;
pub const ORDER: usize = 6;

/// What the sheet remembers while it is open.
#[derive(Default)]
pub struct Settings {
    pub tab: Tab,
    /// The widgets that are shown.
    pub group: usize,
    /// The widget or the font that is looked for.
    pub field: TextField,
    /// Whether every font of this computer is listed.
    pub lists: bool,
    /// Those fonts, and what each does not have. `None` until they were read.
    fonts: Option<Vec<(Font, Lacks)>>,
    /// A slider that is held, and where it is if that counts only once it is let go of.
    held: Option<(Slider, Option<f32>)>,
    /// Whether it asks if everything is to be reset.
    pub asks: bool,
    /// Whether it shows what few people need.
    deep: bool,
    /// Whether it says which folders are hidden.
    tells: bool,
    /// Which colour is being mixed, and how: a grey keeps its hue that way.
    mixes: Option<(Part, Mix)>,
    /// Whether the dock starts with Windows. `None` if that cannot be told.
    pub starts: Option<bool>,
    /// What can be moved to another place on the dock.
    chosen: Option<Block>,
}

/// What a font does not have.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lacks {
    Nothing,
    /// Some letters of Vietnamese. Those come from another font.
    Accents,
    /// It was chosen, and is not on this computer now.
    Everything,
}

/// What of the dock has a colour that can be mixed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Part {
    Glass,
    Accent,
    Ink,
}

/// A few words, whether they are chosen, and what chooses them.
type Choice<'a> = (&'a str, bool, Does);

/// Changes something that is kept.
fn set(change: impl Fn(&mut Config) + 'static) -> Does {
    Rc::new(move |content| {
        change(&mut content.config);
        content.settings.asks = false;
        (content.wants.look, content.wants.save) = (true, true);
        Then::Stay
    })
}

fn one_of<T: Copy + PartialEq + 'static>(
    all: &[T],
    name: fn(T) -> &'static str,
    now: T,
    put: fn(&mut Config, T),
) -> Vec<Choice<'static>> {
    all.iter().map(|&one| (name(one), one == now, set(move |config| put(config, one)))).collect()
}

/// The colours that come with the dock.
fn known<T: Copy + PartialEq + 'static>(
    all: &[T],
    name: fn(T) -> &'static str,
    now: Paint<T>,
    put: fn(&mut Config, Paint<T>),
) -> Vec<Choice<'static>> {
    let one = |&one: &T| (name(one), now == Paint::Known(one), set(move |config| put(config, Paint::Known(one))));
    all.iter().map(one).collect()
}

/// Changes whether the dock starts with Windows, and has the settings show how it is then. Away from the
/// main loop, as Windows takes longer than a frame for it.
pub fn know_start(change: impl FnOnce(&Autostart) -> windows::core::Result<()> + Send + 'static) {
    aside("start with windows", move || {
        let Some(entry) = Autostart::new() else { return };
        if let Err(e) = change(&entry) {
            log!("dock: starting with Windows could not be changed: {e}");
        }
        let on = entry.is_on();
        later(move |content| {
            content.wants.page |= content.settings.starts.replace(on) != Some(on);
        });
    });
}

/// Everything as it was at first, but what is pinned, where one lives and the kept look.
fn reset(config: &mut Config) {
    let fresh = Config::fresh(config.speech);
    let was = replace(config, fresh);
    (config.pins, config.start, config.skipped) = (was.pins, was.start, was.skipped);
    (config.widgets.city, config.options.mine) = (was.widgets.city, was.options.mine);
}

impl Content {
    pub fn open_settings(&mut self) -> Then {
        let starts = self.settings.starts;
        know_start(|_| Ok(()));
        (self.settings, self.panels.open) = (Settings { starts, ..Settings::default() }, Some(Panel::Settings));
        self.panels.stop_waiting();
        Then::Stay
    }

    /// Whether the user can look for a widget or a font there.
    pub fn finds_in_settings(&self) -> bool {
        self.panels.open == Some(Panel::Settings) && (self.settings.tab == Tab::Widgets || self.settings.lists)
    }

    /// Opens the settings where this widget is.
    pub fn open_settings_of(&mut self, widget: Widget) -> Then {
        self.open_settings();
        self.go_to(Tab::Widgets, GROUPS.iter().position(|(_, all)| all.contains(&widget)).unwrap_or_default())
    }

    /// Lists every font, or goes back to where that was asked for.
    pub fn list_fonts(&mut self, on: bool) -> Then {
        self.go_to(Tab::Icons, self.settings.group);
        self.settings.lists = on;
        if on {
            self.panels.wake_caret();
            self.read_fonts();
        }
        Then::Stay
    }

    fn read_fonts(&self) {
        if !cfg!(test) {
            aside("fonts", || {
                let all = families().inspect_err(|e| log!("dock: the fonts cannot be read: {e}")).unwrap_or_default();
                later(move |content| content.take_fonts(all));
            });
        }
    }

    /// Fonts were installed or removed.
    pub fn fonts_changed(&self) {
        if self.settings.lists {
            self.read_fonts();
        }
    }

    /// Takes over the fonts of this computer. The one in use stands there even if it is gone.
    pub fn take_fonts(&mut self, all: Vec<Family>) {
        let lacks = |viet| if viet { Lacks::Nothing } else { Lacks::Accents };
        let mut list: Vec<_> = all.into_iter().map(|family| (family.font, lacks(family.viet))).collect();
        let now = &self.config.options.font;
        if !list.is_empty() && !list.iter().any(|(font, _)| font.is(now)) {
            list.insert(0, (now.clone(), Lacks::Everything));
        }
        self.settings.fonts = Some(list);
        self.panels.typed |= self.settings.lists;
    }

    /// Goes to another page. That of the widgets stays at the same group.
    pub fn go_to(&mut self, tab: Tab, group: usize) -> Then {
        let starts = self.settings.starts;
        self.settings = Settings { tab, group, starts, ..Settings::default() };
        if self.finds_in_settings() {
            self.panels.wake_caret()
        } else {
            self.panels.stop_waiting()
        }
        Then::Stay
    }

    /// Asks for a folder nothing is to be found in, and comes back here with it.
    fn hide_folder(&mut self) -> Then {
        self.settings.asks = false;
        pick_folder(say("Chọn folder không cho tìm thấy", "Choose a folder to keep out of search"), |folder| {
            later(move |content| {
                if folder.is_some_and(|folder| content.config.hidden.add(&folder.to_string_lossy())) {
                    content.wants.save = true;
                }
                content.wants.settings = Some(Tab::System);
            });
        });
        Then::Close
    }

    fn start_with_windows(&mut self, on: bool) {
        self.settings.asks = false;
        self.settings.starts = Some(on);
        know_start(move |entry| entry.set(on));
    }

    /// Goes on with mixing a colour.
    fn mix(&mut self, part: Part, change: impl FnOnce(&mut Mix), done: bool) {
        let Some((_, mix)) = self.settings.mixes.as_mut().filter(|(which, _)| *which == part) else { return };
        change(mix);
        let (colour, skin) = (Colour::near(mix.parts()), &mut self.config.options.skin);
        match part {
            Part::Glass => skin.paint(Paint::Own(colour)),
            Part::Accent => skin.accent = Paint::Own(colour),
            Part::Ink => skin.ink = Paint::Own(colour),
        }
        self.settings.asks = false;
        // To write every letter anew for each colour on the way is too much for the graphics card.
        self.wants.look |= done || part != Part::Ink;
        self.wants.save |= done;
    }

    /// Something that stands on the dock is held over this place of the page.
    pub fn drag_in_order(&mut self, block: Block, (x, y): (f32, f32)) {
        let (zones, widgets) = (&mut self.config.zones, &self.config.widgets);
        let zone = ((x - L + 6.0) / ((R - L + 12.0) / 3.0)).clamp(0.0, 2.0) as usize;
        let others = zones.all(widgets)[zone].iter().filter(|other| **other != block).count();
        let place = (zone, (((y - BLOCKS) / BLOCK).max(0.0) as usize).min(others));
        if zones.find(widgets, block) != Some(place) {
            zones.put(widgets, block, place.0, place.1);
            (self.wants.look, self.wants.save, self.panels.typed) = (true, true, true);
        }
    }

    /// Its size changes the sheet under the pointer, so that counts only once it is let go of.
    fn slide(&mut self, slider: Slider, along: f32, done: bool) {
        let (value, waits, state) = (slider.at(along), slider == Slider::Size, &mut self.settings);
        (state.asks, state.held) = (false, (!done).then_some((slider, waits.then_some(value))));
        self.wants.look |= (done || !waits) && self.config.options.set(slider, value);
        self.wants.save |= done;
    }

    pub fn settings_page(&self, width: Width) -> Page {
        let tall = TALL.min(self.panels.tall);
        let page = Page { size: (WIDE, tall), ..Page::default() };
        let mut sheet = Sheet { content: self, page, y: HEAD, width };
        sheet.frame(tall);
        let fixed = sheet.page.parts.len();
        match self.settings.tab {
            Tab::Look => sheet.look(),
            Tab::Dock => sheet.dock(),
            Tab::Icons if self.settings.lists => sheet.fonts(),
            Tab::Icons => sheet.icons(),
            Tab::Widgets => sheet.widgets(),
            Tab::Switch => sheet.switching(),
            Tab::Motion => sheet.motion(),
            Tab::System => sheet.system(),
        }
        // The ring around the first look reaches a little above it.
        let top = HEAD - 6.0;
        let (seen, whole, mut page) = (tall - PAD - top, sheet.y - top, sheet.page);
        if whole > seen {
            page.scroll(0, fixed, [L - 12.0, top, WIDE - PAD, tall - PAD], whole);
        }
        page
    }
}

struct Sheet<'a, 'w> {
    content: &'a Content,
    page: Page,
    /// Where the next row goes.
    y: f32,
    width: Width<'w>,
}

fn around((x, y): (f32, f32), side: f32) -> [f32; 4] {
    [x - side / 2.0, y - side / 2.0, x + side / 2.0, y + side / 2.0]
}

/// The tint as it looks on something: by itself it is almost black.
fn seen(tint: Paint<Tint>) -> [f32; 4] {
    let [r, g, b] = tint.glass().map(|v| (v * 3.4).min(1.0));
    [r, g, b, 1.0]
}

impl Sheet<'_, '_> {
    fn accent(&self, alpha: f32) -> [f32; 4] {
        let [r, g, b, _] = self.content.config.options.skin.accent.rgba();
        [r, g, b, alpha]
    }

    fn put(&mut self, name: impl Hash, rect: [f32; 4], face: Face) {
        self.page.put(name, rect, face);
    }

    /// Something that takes clicks, over or under what is seen of it.
    fn area(&mut self, name: impl Hash, rect: [f32; 4], does: Does) {
        self.page.put(name, rect, Face::Area).click = Some(does);
    }

    /// The list of pages, the title and the way out.
    fn frame(&mut self, tall: f32) {
        self.put("side", [PAD, PAD, SIDE, tall - PAD], block(14.0, SHADE));
        for (n, (tab, name, sign)) in TABS.into_iter().enumerate() {
            let name = told(name);
            let (l, t, r) = (PAD + 6.0, PAD + 8.0 + n as f32 * 40.0, SIDE - 6.0);
            let (b, here) = (t + 36.0, tab == self.content.settings.tab);
            if here {
                self.put("tab here", [l, t, r, b], block(9.0, self.accent(0.24)));
            }
            if here && !self.content.settings.lists {
                let title = text(name, 19.0, 600, INK, 206.0, Align::Left);
                self.put(("title", tab), [L, PAD, L + 206.0, HEAD - 6.0], title);
            }
            self.area(("tab", tab), [l, t, r, b], Rc::new(move |content| content.go_to(tab, content.settings.group)));
            self.put(("tab sign", tab), [l + 10.0, t, l + 28.0, b], symbol(sign, 14.0, INK));
            let name = text(name, 13.0, if here { 600 } else { 400 }, INK, r - l - 42.0, Align::Left);
            self.put(("tab name", tab), [l + 38.0, t, r - 4.0, b], name);
        }
        let lists = self.content.settings.lists;
        if lists {
            self.area("back", [L - 8.0, PAD + 5.0, L + 24.0, PAD + 37.0], Rc::new(|content| content.list_fonts(false)));
            self.put("back sign", [L - 8.0, PAD, L + 24.0, HEAD - 6.0], symbol('\u{E72B}', 13.0, INK));
            let title = text(say("Phông chữ", "Font"), 19.0, 600, INK, 150.0, Align::Left);
            self.put("fonts", [L + 32.0, PAD, L + 182.0, HEAD - 6.0], title);
        }
        if lists || self.content.settings.tab == Tab::Widgets {
            let at = [R - 270.0, PAD + 5.0, WIDE - PAD - 48.0, PAD + 39.0];
            let caret = self.content.caret();
            self.content.settings.field.put(
                &mut self.page,
                at,
                '\u{E721}',
                if lists { say("Tìm font", "Find a font") } else { say("Tìm tiện ích", "Find a widget") },
                caret,
                self.width,
            );
        }
        let out = [WIDE - PAD - 36.0, PAD + 4.0, WIDE - PAD - 4.0, PAD + 36.0];
        self.page.put("out", out, symbol('\u{E711}', 11.0, SOFT)).does(|_| Then::Close);
    }

    fn look(&mut self) {
        self.looks();
        self.y += REST;
        let Skin { tint, accent, ink, .. } = self.content.config.options.skin;
        let all = known(Tint::ALL, Tint::name, tint, |config, tint| config.options.skin.paint(tint));
        let all = Tint::ALL.iter().map(|tint| seen(Paint::Known(*tint))).zip(all);
        self.colours(
            say("Màu kính", "Glass color"),
            all,
            (Part::Glass, seen(tint), tint.mixed(), matches!(tint, Paint::Own(_))),
        );
        let all = known(Accent::ALL, Accent::name, accent, |config, accent| config.options.skin.accent = accent);
        let all = Accent::ALL.iter().map(|accent| *accent.data()).zip(all);
        let own = matches!(accent, Paint::Own(_));
        self.colours(say("Màu nhấn", "Accent color"), all, (Part::Accent, accent.rgba(), accent.mixed(), own));
        let all = known(Accent::ALL, Accent::name, ink, |config, ink| config.options.skin.ink = ink);
        let all = Accent::ALL.iter().map(|ink| *ink.data()).zip(all);
        let ([r, g, b], own) = (ink.ink(), matches!(ink, Paint::Own(_)));
        self.colours(say("Màu chữ", "Text color"), all, (Part::Ink, [r, g, b, 1.0], ink.mixed(), own));
        self.y += REST;
        self.slider(Slider::Stain);
        self.toggle(Toggle::Cover);
        self.y += REST;
        for slider in [Slider::Frost, Slider::Depth, Slider::Bend, Slider::Rim, Slider::Shadow, Slider::Radius] {
            self.slider(slider);
        }
    }

    fn dock(&mut self) {
        self.slider(Slider::Size);
        self.slider(Slider::Edge);
        let options = &self.content.config.options;
        let now = (options[Toggle::Wide], options[Toggle::Wide] && options[Toggle::Split]);
        let shape = |name, wide, split| {
            let change = move |c: &mut Config| (c.options[Toggle::Wide], c.options[Toggle::Split]) = (wide, split);
            (name, now == (wide, split), set(change))
        };
        let shapes = [
            (say("Một khối", "One piece"), false, false),
            (Toggle::Split.name(), true, true),
            (Toggle::Wide.name(), true, false),
        ];
        self.pick(say("Hình dock", "Dock shape"), shapes.map(|(name, wide, split)| shape(name, wide, split)).into());
        self.y += REST;
        let on = self.content.config.maximized;
        self.pick(
            say("Cửa sổ chạm dock", "When covered"),
            one_of(Maximized::ALL, Maximized::name, on, |c, way| c.maximized = way),
        );
        // A dock that hides from every window hides from these, too.
        if on != Maximized::Dodge {
            self.toggle(Toggle::HideFull);
        }
    }

    fn icons(&mut self) {
        let Options { marks, font, .. } = &self.content.config.options;
        self.slider(Slider::Icon);
        self.slider(Slider::Room);
        self.y += REST;
        self.pick(
            say("Dấu app đang mở", "Mark for open apps"),
            one_of(Marks::ALL, Marks::name, *marks, |c, marks| c.options.marks = marks),
        );
        self.y += REST;
        let usual = font.usual();
        let way = |&one: &Usual| (one.name(), usual == Some(one), set(move |c| c.options.font = one.into()));
        let mut fonts: Vec<Choice> = Usual::ALL.iter().map(way).collect();
        let all: Does = Rc::new(|content| content.list_fonts(true));
        if usual.is_none() {
            fonts.push((font.family(), true, all.clone()));
        }
        fonts.push((say("Tất cả font", "All fonts"), false, all));
        self.pick(say("Phông chữ", "Font"), fonts);
        self.y += REST;
        self.toggle(Toggle::Names);
        self.toggle(Toggle::Titles);
        self.toggle(Toggle::Desktops);
        self.toggle(Toggle::Badges);
        self.toggle(Toggle::Calls);
    }

    /// Every font of this computer in two columns, each written in itself.
    fn fonts(&mut self) {
        const TALL: f32 = 32.0;
        const GAP: f32 = 8.0;
        let Settings { fonts, field, .. } = &self.content.settings;
        // They are there in a moment.
        let Some(fonts) = fonts else { return };
        let (query, now) = (plain(field.text()), &self.content.config.options.font);
        let query = query.trim();
        let fits = |(font, lacks): &(Font, Lacks)| {
            let rank = if query.is_empty() { Some(0) } else { rank(query, &plain(font.family())) };
            Some((rank?, font.clone(), *lacks))
        };
        let mut found: Vec<_> = fonts.iter().filter_map(fits).collect();
        found.sort_by_key(|(rank, ..)| *rank);
        if fonts.is_empty() {
            self.note(say("Windows không cho biết có font nào.", "Windows does not say which fonts there are."));
        } else if found.is_empty() {
            self.note(say("Không có font nào như vậy.", "No font with that name."));
        }
        let (wide, rows) = ((R - L + 20.0 - GAP) / 2.0, found.len().div_ceil(2));
        for (n, (_, font, lacks)) in found.into_iter().enumerate() {
            let (l, t) = (L - 10.0 + (n % 2) as f32 * (wide + GAP), self.y + (n / 2) as f32 * TALL);
            let (r, b, name) = (l + wide, t + TALL, font.family().to_string());
            let rect = [l, t + 1.0, r, b - 1.0];
            if font.is(now) {
                self.put("font here", rect, block(9.0, self.accent(0.30)));
            }
            let says = match lacks {
                Lacks::Nothing => "",
                Lacks::Accents => say("thiếu dấu", "no Vietnamese"),
                Lacks::Everything => say("chưa cài", "not installed"),
            };
            let room = if says.is_empty() { 0.0 } else { (self.width)(says, 11.5, 400).ceil() + 8.0 };
            // The ends of long names are what tells them apart.
            let own = wide - 20.0 - room;
            let size = (14.0 * own / (self.width)(&name, 14.0, 400).ceil()).clamp(10.0, 14.0);
            let mut face = text(&*name, size, 400, INK, own, Align::Left);
            if let Face::Text(block) = &mut face {
                block.font = Some(font.clone());
            }
            self.area(("font", &name), rect, set(move |config| config.options.font = font.clone()));
            self.put(("font name", &name), [l + 10.0, t, r - 10.0 - room, b], face);
            if !says.is_empty() {
                let face = text(says, 11.5, 400, SOFT, room, Align::Right);
                self.put(("font lacks", &name), [r - 10.0 - room, t, r - 10.0, b], face);
            }
        }
        self.y += rows as f32 * TALL;
    }

    fn widgets(&mut self) {
        let (widgets, Settings { group, field, .. }) = (&self.content.config.widgets, &self.content.settings);
        let (group, typed) = (*group, field.text().trim());
        self.groups(typed.is_empty().then_some(group));
        let wanted = |w: &Widget| if typed.is_empty() { GROUPS[group].1.contains(w) } else { w.fits(typed) };
        let there = Widget::ALL.iter().copied().filter(|widget| !widget.only_calls());
        let mut found: Vec<Widget> = there.filter(wanted).collect();
        // What is called so comes before what only has to do with it.
        let query = plain(typed);
        found.sort_by_key(|widget| rank(&query, &plain(widget.name())).unwrap_or(u32::MAX));
        for &widget in &found {
            let at = widgets.place(widget);
            let way = |&place: &Place| (place.name(), place == at, set(move |c| c.widgets.put(widget, place)));
            self.pick(widget.name(), Place::ALL.iter().map(way).collect());
        }
        if !typed.is_empty() {
            if found.is_empty() {
                self.note(say("Không có tiện ích nào như vậy.", "No widget with that name."));
            }
            return;
        }
        let chip = |detail: Detail, name| (name, widgets.shows(detail), set(move |c| c.widgets.flip(detail)));
        match group {
            MACHINE => {
                self.y += REST;
                let all = [Detail::Processor, Detail::Memory, Detail::Graphics];
                self.words(
                    say("Thông số máy", "System shows"),
                    all.map(|detail| chip(detail, detail.name())).into(),
                    false,
                );
            }
            TIME => {
                self.y += REST;
                let all = [
                    (Detail::TwelveHours, say("12 giờ", "12-hour")),
                    (Detail::Seconds, say("Giây", "Seconds")),
                    (Detail::Lunar, say("Ngày âm lịch", "Lunar date")),
                ];
                self.words(
                    say("Đồng hồ và lịch", "Clock & calendar"),
                    all.map(|(detail, name)| chip(detail, name)).into(),
                    false,
                );
            }
            NEWS => {
                self.y += REST;
                let warm = widgets.shows(Detail::Fahrenheit);
                let way = |name, on| {
                    let change = move |config: &mut Config| {
                        if config.widgets.shows(Detail::Fahrenheit) != on {
                            config.widgets.flip(Detail::Fahrenheit);
                        }
                    };
                    (name, warm == on, set(change))
                };
                self.pick(
                    say("Nhiệt độ", "Temperature"),
                    vec![way(say("Độ C", "°C"), false), way(say("Độ F", "°F"), true)],
                );
                self.y += REST;
                let words = widgets
                    .city
                    .as_ref()
                    .map_or(say("Chọn nơi xem thời tiết", "Choose weather location").into(), |city| {
                        says!("Đổi nơi xem thời tiết ({})", "Change weather location ({})", city.name)
                    });
                self.button('\u{E7B7}', &words, Rc::new(Content::find_city));
            }
            ORDER => self.order(),
            _ => {}
        }
    }

    /// The groups of widgets, across the whole page.
    fn groups(&mut self, here: Option<usize>) {
        const TALL: f32 = 34.0;
        let (l, r, t) = (L - 4.0, R + 8.0, self.y);
        self.put("groups", [l, t, r, t + TALL], block(10.0, SHADE));
        // Each as wide as its name needs, and what is left shared out.
        let needs: Vec<f32> = GROUPS.iter().map(|(name, _)| (self.width)(told(*name), 12.5, 600).ceil()).collect();
        let more = ((r - l - 6.0) - needs.iter().sum::<f32>()) / needs.len() as f32;
        let mut x = l + 3.0;
        for ((group, (name, _)), wide) in GROUPS.into_iter().enumerate().zip(needs) {
            let (rect, on) = ([x, t + 3.0, x + wide + more, t + TALL - 3.0], Some(group) == here);
            if on {
                self.put("group here", rect, block(8.0, self.accent(0.30)));
            }
            self.area(("group", group), rect, Rc::new(move |content| content.go_to(Tab::Widgets, group)));
            let words = text(told(name), 12.5, if on { 600 } else { 400 }, INK, wide + 4.0, Align::Middle);
            self.put(("group name", group), rect, words);
            x += wide + more;
        }
        self.y = t + TALL + REST;
    }

    /// What stands in the three zones of the dock. It is dragged from one place to another; what
    /// is clicked can also be moved by the buttons below.
    fn order(&mut self) {
        let config = &self.content.config;
        let (all, chosen) = (config.zones.all(&config.widgets), self.content.settings.chosen);
        let wide = (R - L + 12.0) / 3.0;
        let most = all.iter().map(Vec::len).max().unwrap_or(0).max(1) as f32;
        for (zone, name) in
            [say("Bên trái", "Left"), say("Ở giữa", "Middle"), say("Bên phải", "Right")].into_iter().enumerate()
        {
            let (l, r) = (L - 6.0 + zone as f32 * wide + 3.0, L - 6.0 + (zone + 1) as f32 * wide - 3.0);
            let title = text(name, 12.5, 600, SOFT, wide - 20.0, Align::Left);
            self.put(("zone", zone), [l + 8.0, self.y, r, self.y + 24.0], title);
            let bed = [l, self.y + 26.0, r, self.y + 32.0 + most * BLOCK];
            self.put(("zone bed", zone), bed, block(10.0, SHADE));
        }
        // After all beds: what is dragged goes over them.
        for (zone, blocks) in all.iter().enumerate() {
            for (n, &one) in blocks.iter().enumerate() {
                let (l, t) = (L - 6.0 + zone as f32 * wide + 6.0, BLOCKS + n as f32 * BLOCK);
                let (r, b, first) = (l + wide - 12.0, t + BLOCK, self.page.parts.len());
                let bed = if chosen == Some(one) { self.accent(0.30) } else { [1.0, 1.0, 1.0, 0.07] };
                self.put(("block bed", one), [l, t + 1.0, r, b - 1.0], block(8.0, bed));
                let choose = move |content: &mut Content| {
                    let chosen = &mut content.settings.chosen;
                    *chosen = (*chosen != Some(one)).then_some(one);
                    Then::Stay
                };
                self.area(("block", one), [l, t, r, b], Rc::new(choose));
                let words = text(one.name(), 12.5, 400, INK, wide - 46.0, Align::Left);
                self.put(("block name", one), [l + 9.0, t, r - 26.0, b], words);
                self.put(("block grip", one), [r - 24.0, t, r - 6.0, b], symbol('\u{E76F}', 11.0, SOFT));
                self.page.parts[first..].iter_mut().for_each(|part| part.drag = Some(Grip::Block(one)));
            }
        }
        self.y += 40.0 + most * BLOCK;
        self.note(say(
            "Giữ một mục rồi kéo tới chỗ mới. Kéo thẳng trên dock cũng được.",
            "Hold an item and drag it to a new place. You can also drag on the dock itself.",
        ));
        if chosen.is_none() {
            return;
        }
        self.y += 6.0;
        let ways = [
            (Way::Left, '\u{E72B}', say("Sang trái", "Move left")),
            (Way::Before, '\u{E74A}', say("Lên trước", "Move up")),
            (Way::After, '\u{E74B}', say("Ra sau", "Move down")),
            (Way::Right, '\u{E72A}', say("Sang phải", "Move right")),
        ];
        let step = (R - L + 12.0) / 4.0;
        for (n, (way, sign, name)) in ways.into_iter().enumerate() {
            let (l, t) = (L - 6.0 + n as f32 * step + 3.0, self.y);
            let rect = [l, t, l + step - 6.0, t + PILL + 2.0];
            let next = chosen.and_then(|one| Some((one, config.zones.next(&config.widgets, one, way)?)));
            let ink = if next.is_some() { INK } else { [1.0, 1.0, 1.0, 0.22] };
            self.put(("way", way), rect, block(9.0, [1.0, 1.0, 1.0, 0.06]));
            self.put(("way sign", way), [l + 8.0, t, l + 26.0, rect[3]], symbol(sign, 12.0, ink));
            self.put(("way name", way), [l + 30.0, t, rect[2], rect[3]], text(name, 12.5, 400, ink, 80.0, Align::Left));
            if let Some((one, (zone, at))) = next {
                self.area(("go", way), rect, set(move |config| config.zones.put(&config.widgets, one, zone, at)));
            }
        }
        self.y += PILL + 10.0;
    }

    /// How Alt+Tab and Win+Tab show the windows, each way as a small screen that plays it.
    fn switching(&mut self) {
        let (now, all) = (self.content.config.alt_tab, self.content.config.win_tab);
        self.slider(Slider::Switch);
        self.y += REST;
        self.head(say("Alt+Tab", "Alt+Tab"));
        let set_turns = |way| set(move |config| config.alt_tab = way);
        self.samples(AltTab::ALL, now, AltTab::name, Show::Turns, set_turns);
        if now == AltTab::Windows {
            self.note(say("Alt+Tab như Windows vẫn làm.", "Alt+Tab as Windows does it."));
        } else {
            self.note(say(
                "Giữ Alt, bấm Tab để đi tới, Shift+Tab để lùi. Thả Alt là mở, Esc là thôi.",
                "Hold Alt and press Tab to go on, Shift+Tab to go back. Let go to open, Esc to cancel.",
            ));
            self.note(say(
                "Trong game toàn màn hình, Alt+Tab vẫn là của Windows.",
                "In a full-screen game Alt+Tab stays with Windows.",
            ));
        }
        self.y += REST;
        self.head(say("Win+Tab", "Win+Tab"));
        let set_all = |way| set(move |config| config.win_tab = way);
        self.samples(WinTab::ALL, all, WinTab::name, Show::All, set_all);
        if all == WinTab::Windows {
            self.note(say("Win+Tab như Windows vẫn làm.", "Win+Tab as Windows does it."));
        } else {
            self.note(say(
                "Bấm vào cửa sổ để mở, bấm X để đóng, Esc là thôi.",
                "Click a window to open it, its X to close it, Esc to cancel.",
            ));
            if has_touchpad() {
                self.note(say(
                    "Vuốt lên trên touchpad cũng mở, với số ngón bạn đặt trong Windows.",
                    "Swiping up the touchpad opens it too, with as many fingers as Windows is set to.",
                ));
            }
        }
    }

    fn head(&mut self, words: &str) {
        self.put(("head", words), [L, self.y, R, self.y + 24.0], text(words, 13.0, 600, INK, R - L, Align::Left));
        self.y += 30.0;
    }

    fn samples<T: Copy + PartialEq>(
        &mut self,
        ways: &[T],
        now: T,
        name: fn(T) -> &'static str,
        show: fn(T) -> Show,
        set: impl Fn(T) -> Does,
    ) {
        const GAP: f32 = 12.0;
        const TILE: f32 = 104.0;
        let wide = (R - L - 2.0 * GAP) / 3.0;
        for (n, way) in ways.iter().copied().enumerate() {
            let (l, t) = (L + (n % 3) as f32 * (wide + GAP), self.y + (n / 3) as f32 * (TILE + 34.0));
            let (r, b, part, on) = (l + wide, t + TILE, |what| ("way", what, show(way)), way == now);
            if on {
                // It goes over from one to the next.
                let kind = matches!(show(way), Show::All(_));
                self.put(("way on", kind), [l - 2.5, t - 2.5, r + 2.5, b + 2.5], block(14.5, INK));
            }
            self.put(part("sky"), [l, t, r, b], block(12.0, [0.13, 0.25, 0.35, 1.0]));
            self.put(part("sample"), [l + 1.0, t + 1.0, r - 1.0, b - 1.0], Face::Sample(show(way)));
            let (weight, ink) = if on { (600, INK) } else { (400, SOFT) };
            let says = text(name(way), 12.5, weight, ink, wide, Align::Middle);
            self.put(part("name"), [l, b + 5.0, r, b + 25.0], says);
            self.area(part("area"), [l - 4.0, t - 4.0, r + 4.0, b + 26.0], set(way));
        }
        self.y += ways.len().div_ceil(3) as f32 * (TILE + 34.0) + 4.0;
    }

    fn motion(&mut self) {
        let config = &self.content.config;
        self.pick(
            say("Khi rê chuột", "When pointing"),
            one_of(Hover::ALL, Hover::name, config.hover, |c, hover| c.hover = hover),
        );
        self.pick(
            say("Khi thu nhỏ", "When minimizing"),
            one_of(Style::ALL, Style::name, config.minimised, |c, way| c.minimised = way),
        );
        self.y += REST;
        self.slider(Slider::Speed);
        self.slider(Slider::Panels);
        self.slider(Slider::Bounce);
        self.y += REST;
        self.toggle(Toggle::Previews);
        self.toggle(Toggle::Peek);
        self.toggle(Toggle::Calm);
    }

    fn system(&mut self) {
        let (config, state) = (&self.content.config, &self.content.settings);
        if let Some(on) = state.starts {
            let does = move |content: &mut Content| {
                content.start_with_windows(!on);
                Then::Stay
            };
            self.switch(say("Chạy cùng Windows", "Start with Windows"), on, Rc::new(does));
        }
        let speech = |config: &mut Config, speech| {
            config.speech = speech;
            speak(speech);
        };
        // Whoever cannot read the one on the screen finds it by the other.
        self.pick(say("Ngôn ngữ", "Language"), one_of(Speech::ALL, Speech::name, config.speech, speech));
        self.pick(
            say("Phím Windows mở", "Windows key opens"),
            one_of(WinKeyFor::ALL, WinKeyFor::name, config.win_key, |c, w| c.win_key = w),
        );
        self.toggle(Toggle::Banners);
        self.toggle(Toggle::Everything);
        self.toggle(Toggle::Updates);
        self.y += REST;
        self.hidden();
        self.y += REST;
        if state.asks {
            self.button(
                '\u{E7BA}',
                say("Bấm lần nữa để đưa mọi cài đặt về mặc định", "Click again to reset all settings"),
                set(reset),
            );
        } else {
            let asks = |content: &mut Content| {
                content.settings.asks = true;
                Then::Stay
            };
            self.button('\u{E777}', say("Đưa về mặc định", "Reset all settings"), Rc::new(asks));
        }
        let deeper = |content: &mut Content| {
            content.settings.deep ^= true;
            Then::Stay
        };
        self.button(if state.deep { '\u{E70E}' } else { '\u{E70D}' }, say("Nâng cao", "Advanced"), Rc::new(deeper));
        if state.deep {
            self.deep();
        }
        self.y += REST / 2.0;
        self.note(say(
            "Icon đã ghim và Start được giữ nguyên khi đưa về mặc định.",
            "Your pinned icons and Start stay as they are after a reset.",
        ));
        self.note(say(
            "Ctrl+Alt+Shift+R trả lại taskbar gốc bất cứ lúc nào.",
            "Ctrl+Alt+Shift+R brings back the Windows taskbar at any time.",
        ));
    }

    /// The folders nothing is found in, and a button for one more. Only how many there are
    /// is seen until the user asks: what they are is nobody's business who looks at the screen.
    fn hidden(&mut self) {
        self.button(
            '\u{E8F4}',
            say("Thêm folder không cho tìm thấy", "Add a folder to keep out of search"),
            Rc::new(Content::hide_folder),
        );
        let (all, tells) = (self.content.config.hidden.list(), self.content.settings.tells);
        if all.is_empty() {
            return;
        }
        let says = match all.len() {
            1 => say("Đang ẩn 1 folder", "1 folder hidden").into(),
            many => says!("Đang ẩn {} folder", "{} folders hidden", many),
        };
        let shows = |content: &mut Content| {
            content.settings.asks = false;
            content.settings.tells ^= true;
            Then::Stay
        };
        self.button(if tells { '\u{E70E}' } else { '\u{E70D}' }, &says, Rc::new(shows));
        if !tells {
            return;
        }
        let parts = |folder: &str| {
            let mut parts = folder.rsplit('\\').map(String::from);
            (parts.next().unwrap_or_default(), parts.next().unwrap_or_default())
        };
        for folder in all {
            let (y, b, one) = (self.y, self.y + ROW, folder.clone());
            let (name, above) = parts(folder);
            // Two of the same name are told apart by what they are in.
            let twice = all.iter().filter(|other| parts(other).0.to_lowercase() == name.to_lowercase()).count() > 1;
            let name = if twice { format!("{name} ({above})") } else { name };
            let long = R - 34.0 - L - 56.0;
            self.put(("folder sign", folder), [L + 30.0, y, L + 48.0, b], symbol('\u{E8B7}', 14.0, SOFT));
            self.put(
                ("folder", folder),
                [L + 56.0, y, L + 56.0 + long, b],
                text(name, 13.0, 400, INK, long, Align::Left),
            );
            self.put(("folder cross", folder), [R - 24.0, y, R, b], symbol('\u{E711}', 10.0, SOFT));
            self.area(
                ("folder out", folder),
                [R - 30.0, y + 2.0, R + 6.0, b - 2.0],
                set(move |config| config.hidden.remove(&one)),
            );
            self.y = b;
        }
    }

    /// What few people ever need.
    fn deep(&mut self) {
        let config = &self.content.config;
        if config.options[Toggle::Everything] {
            self.toggle(Toggle::Home);
        }
        let name = |exe: &str| {
            let stem = if exe == "avpui.exe" { "kaspersky" } else { exe.trim_end_matches(".exe") };
            let mut letters = stem.chars();
            letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
        };
        let apps: Vec<(String, bool, Does)> = (config.frames.iter())
            .map(|(exe, &on)| (name(exe), on, exe.clone()))
            .map(|(name, on, exe)| (name, on, set(move |config| _ = config.frames.insert(exe.clone(), !on))))
            .collect();
        if config.options[Toggle::Banners] && !apps.is_empty() {
            let chips = apps.iter().map(|(name, on, does)| (&**name, *on, does.clone())).collect();
            self.words(say("App tự vẽ thông báo", "Show pop-ups of"), chips, false);
        }
        let behind = config.options.behind;
        self.pick(
            say("Kính nhìn xuyên", "Behind the glass"),
            one_of(Behind::ALL, Behind::name, behind, |c, b| c.options.behind = b),
        );
        let folder = |content: &mut Content| {
            content.settings.asks = false;
            data_dir().iter().for_each(|dir| open(&dir.to_string_lossy(), |_| {}));
            Then::Stay
        };
        self.button('\u{E838}', say("Mở thư mục cài đặt", "Open settings folder"), Rc::new(folder));
    }

    /// The looks that come with the dock, each as a small dock over two colours.
    fn looks(&mut self) {
        const GAP: f32 = 8.0;
        const TILE: f32 = 58.0;
        let options = &self.content.config.options;
        let (now, skin) = (options.preset(), options.skin);
        let look = |skin: Skin| set(move |config| config.options.skin = skin);
        let mut all: Vec<(Option<Skin>, Choice)> = Preset::ALL
            .iter()
            .map(|preset| (Some(*preset.data()), (preset.name(), now == Some(*preset), look(*preset.data()))))
            .collect();
        match options.mine {
            Some(mine) if now.is_some() || mine == skin => {
                all.push((Some(mine), (say("Của tôi", "Mine"), now.is_none(), look(mine))));
            }
            // Something new can be kept in the same place.
            _ if now.is_none() => {
                let keep = set(|config| config.options.mine = Some(config.options.skin));
                all.push((None, (say("Lưu kiểu này", "Save this look"), false, keep)));
            }
            _ => {}
        }
        let wide = (R - L - 5.0 * GAP) / 6.0;
        for (n, (skin, (name, on, does))) in all.into_iter().enumerate() {
            let (l, t) = (L + n as f32 * (wide + GAP), self.y);
            let (r, b, part) = (l + wide, t + TILE, |what| ("look", what, n));
            if on {
                self.put("look on", [l - 2.5, t - 2.5, r + 2.5, b + 2.5], block(12.5, INK));
            }
            if let Some(skin) = skin {
                let clear = 1.0 - skin[Slider::Frost] * 0.55;
                let warm = [0.93 * clear + 0.3 * (1.0 - clear), 0.60, 0.36, 1.0];
                let ([red, green, blue], radius) =
                    (skin.tint.glass().map(|v| v * 1.6), skin[Slider::Radius] / 30.0 * 8.0);
                let (l1, t1, r1, b1) = (l + 8.0, t + 31.0, r - 8.0, t + 47.0);
                self.put(part("sky"), [l, t, r, b], block(10.0, [0.23, 0.44, 0.57, 1.0]));
                self.put(part("sun"), around((l + wide * 0.62, t + 30.0), 32.0), block(16.0, warm));
                let rim = [1.0, 1.0, 1.0, (0.45 * skin[Slider::Rim]).min(1.0)];
                self.put(part("rim"), [l1, t1, r1, b1], block(radius, rim));
                let (dye, over) = (stain(skin.tint.dye(), skin[Slider::Stain]), |own, dye, a| own + (dye - own) * a);
                let [red, green, blue] =
                    [over(red, dye[0], dye[3]), over(green, dye[1], dye[3]), over(blue, dye[2], dye[3])];
                let glass = [red, green, blue, (skin[Slider::Depth] + 0.12).min(1.0)];
                self.put(part("bar"), [l1 + 0.7, t1 + 0.7, r1 - 0.7, b1 - 0.7], block(radius - 0.7, glass));
                let x = (l + r) / 2.0;
                self.put(part("mark"), [x - 6.0, t + 41.5, x + 6.0, t + 43.5], block(1.0, skin.accent.rgba()));
            } else {
                self.put(part("empty"), [l, t, r, b], block(10.0, GROOVE));
                self.put(part("plus"), [l, t, r, b], symbol('\u{E710}', 14.0, INK));
            }
            let says = text(name, 11.5, 400, if on { INK } else { SOFT }, wide + GAP - 2.0, Align::Middle);
            self.put(part("name"), [l - 3.0, b + 4.0, r + 3.0, b + 22.0], says);
            self.area(part("area"), [l - 4.0, t - 4.0, r + 4.0, b + 24.0], does);
        }
        self.y += TILE + 26.0;
    }

    fn name(&mut self, name: &str, right: f32) {
        let face = text(name, 13.0, 400, INK, right - L, Align::Left);
        self.put(("name", name), [L, self.y, right, self.y + ROW], face);
    }

    fn slider(&mut self, slider: Slider) {
        const KNOB: f32 = 16.0;
        let (from, to) = (M + KNOB / 2.0, R - 58.0 - KNOB / 2.0);
        let (y, middle) = (self.y, self.y + ROW / 2.0);
        let mut options = self.content.config.options.clone();
        let held = self.content.settings.held.filter(|(held, _)| *held == slider);
        if let Some((_, Some(value))) = held {
            options.set(slider, value);
        }
        let ([least, most, step, _], at) = (*slider.data(), options.along(slider));
        // Steps of one hundredth take too many keys.
        let step = if step < 0.02 { 5.0 * step } else { step } / (most - least);
        let x = from + (to - from) * at;
        let sets = move |content: &mut Content, [along, _]: [f32; 2], done| content.slide(slider, along, done);
        self.name(slider.name(), M - 8.0);
        let row = self.page.put((slider, "row"), [L - 10.0, y + 2.0, R + 10.0, y + ROW - 2.0], Face::Area);
        row.slide = Some(Slide { from, to, at, step, down: None, sets: Rc::new(sets) });
        self.put((slider, "groove"), [from - 2.0, middle - 2.0, to + 2.0, middle + 2.0], block(2.0, GROOVE));
        // Under the pointer these must not lag behind.
        let way = [from - 2.0, middle - 2.0, x, middle + 2.0];
        let colour = self.accent(1.0);
        self.page.put((slider, "way"), way, block(2.0, colour)).jumps = held.is_some();
        self.page.put((slider, "knob"), around((x, middle), KNOB), block(KNOB / 2.0, INK)).jumps = held.is_some();
        let value = text(options.says(slider), 13.0, 600, INK, 50.0, Align::Right);
        self.put((slider, "value"), [R - 50.0, y, R, y + ROW], value);
        self.y += ROW;
    }

    fn toggle(&mut self, toggle: Toggle) {
        let on = self.content.config.options[toggle];
        self.switch(toggle.name(), on, set(move |config| config.options[toggle] ^= true));
    }

    fn switch(&mut self, name: &str, on: bool, does: Does) {
        const SIZE: (f32, f32) = (38.0, 22.0);
        let (y, middle) = (self.y, self.y + ROW / 2.0);
        let (l, t) = (R - SIZE.0, middle - SIZE.1 / 2.0);
        self.name(name, l - 8.0);
        self.area(("switch", name), [L - 10.0, y + 2.0, R + 10.0, y + ROW - 2.0], does);
        let (bed, knob, x) = if on { (self.accent(1.0), DEEP, R - 11.0) } else { (GROOVE, INK, l + 11.0) };
        self.put(("bed", name), [l, t, R, t + SIZE.1], block(SIZE.1 / 2.0, bed));
        self.put(("knob", name), around((x, middle), 16.0), block(8.0, knob));
        self.y += ROW;
    }

    fn pick(&mut self, name: &str, choices: Vec<Choice>) {
        self.words(name, choices, true);
    }

    /// A few words to choose from, in as many rows as they need. `one`: no more than one of them
    /// is on.
    fn words(&mut self, name: &str, choices: Vec<Choice>, one: bool) {
        const GAP: f32 = 4.0;
        self.name(name, M - 8.0);
        let (mut l, mut t) = (M, self.y + (ROW - PILL) / 2.0);
        for (words, on, does) in choices {
            // The bolder of its two looks, so that nothing moves aside.
            let wide = ((self.width)(words, 12.5, 600).ceil() + 20.0).min(R + 8.0 - M);
            if l + wide > R + 8.0 && l > M {
                (l, t) = (M, t + PILL + GAP);
            }
            let rect = [l, t, l + wide, t + PILL];
            if on {
                // What is chosen goes over from one to the next.
                let bed = block(9.0, self.accent(0.30));
                self.put(("on", name, if one { "" } else { words }), rect, bed);
            } else {
                self.put(("off", name, words), rect, block(9.0, [1.0, 1.0, 1.0, 0.06]));
            }
            self.area(("pick", name, words), rect, does);
            let face = text(words, 12.5, if on { 600 } else { 400 }, INK, wide - 16.0, Align::Middle);
            self.put(("word", name, words), rect, face);
            l += wide + GAP;
        }
        self.y = t + PILL + (ROW - PILL) / 2.0;
    }

    /// The colours that come with the dock, and one the user mixes: which it is, how it looks
    /// now, as what it is mixed, and whether it is in use.
    fn colours<'a>(
        &mut self,
        name: &str,
        colours: impl Iterator<Item = ([f32; 4], Choice<'a>)>,
        (part, now, mixed, own): (Part, [f32; 4], [f32; 3], bool),
    ) {
        const STEP: f32 = 36.0;
        self.name(name, M - 8.0);
        let (t, b) = (self.y, self.y + ROW);
        let place = |n: usize| (M + 13.0 + n as f32 * STEP, (t + b) / 2.0);
        let ring = |sheet: &mut Self, at, called: &str| {
            sheet.put(("ring", name), around(at, 29.0), block(14.5, INK));
            sheet.put(("ring in", name), around(at, 25.0), block(12.5, DEEP));
            let says = text(called, 13.0, 600, INK, 90.0, Align::Right);
            sheet.put(("called", name), [R - 90.0, t, R, b], says);
        };
        let mut count = 0;
        for (n, (colour, (called, on, does))) in colours.enumerate() {
            let at = place(n);
            if on {
                ring(self, at, called);
            } else {
                // Dark ones would drown in the glass.
                self.put(("colour rim", name, n), around(at, 23.0), block(11.5, [1.0, 1.0, 1.0, 0.34]));
            }
            self.put(("colour", name, n), around(at, 21.0), block(10.5, colour));
            self.area(("colour area", name, n), around(at, 34.0), does);
            count = n + 1;
        }
        let (at, mixes) = (place(count), self.content.settings.mixes.filter(|(which, _)| *which == part));
        if own {
            ring(self, at, say("Tự pha", "Custom"));
        }
        let face = if own { block(10.5, now) } else { Face::Hues { radius: 10.5 } };
        self.put(("own colour", name), around(at, 21.0), face);
        let opens = move |content: &mut Content| {
            let state = &mut content.settings;
            let other = state.mixes.is_none_or(|(which, _)| which != part);
            state.mixes = other.then(|| (part, Mix::of(mixed, 0.6)));
            Then::Stay
        };
        self.area(("own colour area", name), around(at, 34.0), Rc::new(opens));
        self.y = b;
        if let Some((_, mix)) = mixes {
            self.mixer(part, mix, now);
        }
    }

    /// A field to drag through all colours of one hue, a strip with all hues, and the numbers.
    fn mixer(&mut self, part: Part, mix: Mix, now: [f32; 4]) {
        const KNOB: f32 = 18.0;
        let (l, r, t) = (M, R - 116.0, self.y + 6.0);
        let (b, strip) = (t + 124.0, t + 136.0);
        let hue = Mix { strong: 1.0, bright: 1.0, ..mix }.parts();
        let sets = move |content: &mut Content, [strong, down]: [f32; 2], done| {
            content.mix(part, |mix| (mix.strong, mix.bright) = (strong, 1.0 - down), done);
        };
        let down = Some((t, b, 1.0 - mix.bright));
        let slide = Slide { from: l, to: r, at: mix.strong, step: 0.05, down, sets: Rc::new(sets) };
        self.page.put("field of colours", [l, t, r, b], Face::Field { radius: 10.0, hue }).slide = Some(slide);
        let sets = move |content: &mut Content, [hue, _]: [f32; 2], done| content.mix(part, |mix| mix.hue = hue, done);
        let slide = Slide { from: l, to: r, at: mix.hue, step: 0.02, down: None, sets: Rc::new(sets) };
        self.page.put("hues", [l, strip, r, strip + 16.0], Face::Hues { radius: 8.0 }).slide = Some(slide);
        let whole = |[r, g, b]: [f32; 3]| [r, g, b, 1.0];
        let knobs = [
            ("field knob", (l + (r - l) * mix.strong, t + (b - t) * (1.0 - mix.bright)), mix.parts()),
            ("hue knob", (l + (r - l) * mix.hue, strip + 8.0), hue),
        ];
        for (name, at, colour) in knobs {
            // Under the pointer these must not lag behind.
            self.page.put((name, "rim"), around(at, KNOB), block(KNOB / 2.0, INK)).jumps = true;
            self.page.put(name, around(at, KNOB - 5.0), block(KNOB / 2.0 - 2.5, whole(colour))).jumps = true;
        }
        let x = R - 96.0;
        self.put("mixed", [x, t, R, t + 34.0], block(10.0, now));
        let Colour(parts) = Colour::near(mix.parts());
        for (n, (name, value)) in
            [say("Đỏ", "Red"), say("Lục", "Green"), say("Lam", "Blue")].into_iter().zip(parts).enumerate()
        {
            let (t, b) = (t + 42.0 + n as f32 * 24.0, t + 66.0 + n as f32 * 24.0);
            self.put(("part", n), [x, t, x + 40.0, b], text(name, 12.5, 400, SOFT, 40.0, Align::Left));
            let value = text(value.to_string(), 13.0, 600, INK, 56.0, Align::Right);
            self.put(("part value", n), [x + 40.0, t, R, b], value);
        }
        let most = text(says!("trên {FULL}", "of {FULL}"), 11.5, 400, SOFT, 96.0, Align::Right);
        self.put("most", [x, strip - 4.0, R, strip + 20.0], most);
        self.y = strip + 16.0 + REST;
    }

    fn button(&mut self, sign: char, name: &str, does: Does) {
        let (y, b) = (self.y, self.y + ROW);
        self.area(("button", name), [L - 10.0, y + 2.0, R + 10.0, b - 2.0], does);
        self.put(("button sign", name), [L, y, L + 18.0, b], symbol(sign, 14.0, INK));
        let words = text(name, 13.0, 400, INK, R - L - 30.0, Align::Left);
        self.put(("button name", name), [L + 30.0, y, R, b], words);
        self.y = b;
    }

    fn note(&mut self, words: &str) {
        let face = text(words, 12.0, 400, SOFT, R - L, Align::Left);
        self.put(("note", words), [L, self.y, R, self.y + 20.0], face);
        self.y += 20.0;
    }
}
