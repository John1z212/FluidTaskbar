//! What opens from the clock: the notifications and below them the month, and beside them all
//! there is to do. Lengths are in units
//! of 1/96 inch.

use std::{collections::HashMap, io, time::SystemTime};

use dock_core::{
    apps::AppKey,
    clock::{Now, day_at, day_text, hour_text, month_name, time_text, weekday_name, weekday_short},
    dates::{Lunar, Month, WEEKS, date_of, day_number, lunar, weekday, year_name},
    desk::Reminder,
    kept::Kept,
    notes::{Note, Notes, when},
    options::Toggle,
    row::ItemKey,
    says,
    speech::{english, say},
    widgets::Detail,
};
use dock_render::{Align, Sprites};
use dock_system::{
    actions::{let_others_front, open},
    activate::{act, can},
    com::aside,
    notifications::Notifications,
    quiet::{is_quiet, set_quiet},
    state::{local, now},
};

use crate::{
    content::Content,
    news::{News, tell},
    page::{BRASS, DARK, FILL, Face, INK, LINE, Page, SOFT, Then, Width, block, id, symbol, text},
    panels::Panel,
    sources::later,
    widgets::HOT,
};

pub const WIDE: f32 = 350.0;
pub const L: f32 = 14.0;
pub const R: f32 = WIDE - L;
/// The time and the date stand above all.
const HEAD: f32 = 62.0;
/// Where the list begins, and how tall it may get before it scrolls.
const TOP: f32 = HEAD + 50.0;
const TALLEST: f32 = 200.0;
/// So much of it always shows.
const LEAST: f32 = 90.0;
const CARD_GAP: f32 = 6.0;
const CARD: [f32; 4] = [1.0, 1.0, 1.0, 0.07];
/// Where the text of a card begins, and how wide it may be.
const TEXT: f32 = L + 48.0;
const TEXT_WIDE: f32 = R - 12.0 - TEXT;
const TEXT_SIZE: f32 = 12.5;
const LINE_TALL: f32 = 17.0;
/// So wide is what there is to do, left of all else.
const BESIDE: f32 = 290.0;
const ROW: f32 = 30.0;
const DAY_TALL: f32 = 30.0;
/// With the day of the moon below.
const BOTH_TALL: f32 = 38.0;
const MOST_LETTERS: usize = 400;

pub struct Inbox {
    pub notes: Notes,
    /// Whether Windows lets the dock read them. `None` until it has said so.
    allowed: Option<bool>,
    /// Whether notifications stay silent. `None` as long as Windows does not say it.
    pub quiet: Option<bool>,
    /// The month in the panel.
    shown: Month,
    /// The day in it that was chosen, in days since 1970.
    pub day: i64,
    /// `None` in tests: those of the user are nobody's business there.
    reader: Option<Notifications>,
}

/// Something an app says.
pub struct Card<'a> {
    /// Tells its parts from those of others.
    pub key: (&'static str, u64),
    pub app: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub when: String,
    pub icon: Option<AppKey>,
    pub ground: Face,
}

fn month_of(now: &Now) -> Month {
    Month { year: now.year, month: now.month }
}

impl Inbox {
    pub fn new() -> io::Result<Self> {
        let hear = |list, fresh| tell(News::Notes(list, fresh));
        let reader = (!cfg!(test)).then(|| Notifications::new(hear)).transpose()?;
        Ok(Self {
            notes: Notes::new(SystemTime::now()),
            allowed: None,
            quiet: None,
            shown: month_of(&now()),
            day: 0,
            reader,
        })
    }
}

/// Asks Windows whether notifications stay silent, on a thread with COM.
pub fn read_quiet() {
    let quiet = is_quiet();
    later(move |content| {
        // The page is made anew.
        content.panels.typed |= std::mem::replace(&mut content.inbox.quiet, quiet) != quiet
            && (content.is_board_open() || content.shows_widgets());
    });
}

/// Breaks a text between words into at most `most` lines. The last one keeps all of the rest,
/// and is cut where it is drawn.
pub fn broken(text: &str, wide: f32, most: usize, mut width: impl FnMut(&str) -> f32) -> Vec<String> {
    // More than this never fits, and some apps send whole letters.
    let start: String = text.chars().take(MOST_LETTERS).collect();
    let words: Vec<&str> = start.split_whitespace().collect();
    let (mut lines, mut rest) = (Vec::new(), &words[..]);
    while !rest.is_empty() {
        let mut fits = |n: usize| width(&rest[..n].join(" ")) <= wide;
        let (mut fit, mut over) = (1, rest.len());
        if lines.len() + 1 == most || fits(over) {
            fit = over;
        }
        // Few questions, as each one has the text laid out.
        while over - fit > 1 {
            let half = (fit + over) / 2;
            if fits(half) { fit = half } else { over = half }
        }
        lines.push(rest[..fit].join(" "));
        rest = &rest[fit..];
    }
    lines
}

impl Content {
    /// The panel is about to show.
    pub fn begin_board(&mut self) {
        if !cfg!(test) {
            // The dock may have slept through midnight.
            self.touch();
        }
        (self.inbox.shown, self.inbox.day) = (month_of(&now()), self.shelf.known.today());
        self.type_anew();
        // The user may have allowed it only now.
        self.inbox.reader.iter().for_each(Notifications::look);
        self.look_at_notes();
        if !cfg!(test) {
            aside("quiet", read_quiet);
        }
    }

    /// Has notifications stay silent, or be heard again.
    pub fn hush(&mut self, quiet: bool) -> Then {
        self.inbox.quiet = Some(quiet);
        if !cfg!(test) {
            aside("quiet", move || {
                set_quiet(quiet);
                read_quiet();
            });
        }
        Then::Stay
    }

    pub fn is_board_open(&self) -> bool {
        self.panels.open == Some(Panel::Notes)
    }

    fn look_at_notes(&mut self) {
        self.inbox.notes.looked(SystemTime::now());
        self.badges.set(&HashMap::new(), |_| None);
    }

    /// Takes over the list of Windows.
    pub fn take_notes(&mut self, list: Option<Vec<Note>>) {
        self.inbox.allowed = Some(list.is_some());
        self.inbox.notes.set(list.unwrap_or_default());
        self.keep_noted();
        if self.is_board_open() {
            self.look_at_notes();
        }
        self.see_used_app();
    }

    /// What the app in front has to tell can be seen there. Returns whether that was news.
    pub fn see_used_app(&mut self) -> bool {
        let used = self.apps.list().iter().find(|app| app.windows.iter().any(|id| Some(*id) == self.front));
        let Some(used) = used.map(|app| app.key.clone()) else { return false };
        let mut ids: Vec<String> = self.new_notes().into_keys().collect();
        ids.retain(|id| self.app_of(id).as_ref() == Some(&used));
        ids.iter().for_each(|id| self.inbox.notes.used(id, SystemTime::now()));
        !ids.is_empty()
    }

    /// The ids of the apps with something new, and how much of it.
    fn new_notes(&self) -> HashMap<String, usize> {
        let notes = &self.inbox.notes;
        let counts = notes.list().iter().map(|note| (note.app_id.clone(), notes.count(&note.app_id)));
        counts.filter(|(_, count)| *count > 0).collect()
    }

    /// The app on the dock with this id.
    fn app_of(&self, app_id: &str) -> Option<AppKey> {
        let key = AppKey::new(Some(app_id), "");
        let same = |id: &String| id.eq_ignore_ascii_case(app_id);
        let on = self.apps.list().iter().find(|app| app.key == key || app.app_id.as_ref().is_some_and(same));
        on.or_else(|| self.on_dock(self.start.app(&key)?)).map(|app| app.key.clone())
    }

    /// Puts the right numbers on the icons.
    pub fn count_notes(&mut self, sprites: &mut Sprites) {
        let mut counts = HashMap::new();
        for (id, count) in self.new_notes().into_iter().filter(|_| self.config.options[Toggle::Badges]) {
            if let Some(app) = self.app_of(&id) {
                *counts.entry(ItemKey::App(app)).or_default() += count;
            }
            // In Start it may go by another name.
            counts.entry(ItemKey::App(AppKey::new(Some(&id), ""))).or_insert(count);
        }
        if self.inbox.notes.any_new() {
            counts.insert(ItemKey::Clock, 1);
        }
        let scale = self.scale;
        self.badges.set(&counts, |text| sprites.text(text, scale).ok());
    }

    pub fn drop_note(&mut self, id: u32) {
        if self.inbox.notes.remove(id) {
            self.inbox.reader.iter().for_each(|reader| reader.remove(id));
        }
    }

    /// Opens what a notification is about.
    pub fn open_note(&mut self, id: u32) -> Then {
        self.act_on_note(id, None, None)
    }

    /// Does what a click on a notification is for, or on this one of its buttons.
    pub fn act_on_note(&mut self, id: u32, button: Option<usize>, typed: Option<String>) -> Then {
        let Some(note) = self.inbox.notes.get(id) else { return Then::Leave };
        let (app_id, ways) = (note.app_id.clone(), note.ways.clone());
        let what = match button {
            Some(n) => ways.buttons.get(n).map(|button| button.act.clone()).unwrap_or_default(),
            None => ways.whole.clone(),
        };
        if can(&what, &ways) && !cfg!(test) {
            let_others_front();
            let name = app_id.clone();
            act(&app_id, &what, &ways, typed, move || later(move |content| content.open_app_of(&name)));
        } else if button.is_none() {
            self.open_app_of(&app_id);
        }
        self.drop_note(id);
        Then::Leave
    }

    /// Brings the app with this id forward, or opens it.
    fn open_app_of(&mut self, app_id: &str) {
        let on_dock = self.app_of(app_id).and_then(|key| self.apps.get(&key));
        let key = AppKey::new(Some(app_id), "");
        if let Some(window) = on_dock.and_then(|app| app.windows.last().copied()) {
            self.bring(window);
        } else if self.start.app(&key).is_some() {
            self.open_from_start(&key);
        } else if !app_id.is_empty() {
            open(&format!("shell:AppsFolder\\{app_id}"), |_| {});
        }
    }

    pub fn board(&self, width: Width) -> Page {
        let (t, b, notes) = (HEAD + 12.0, HEAD + 42.0, self.inbox.notes.list());
        let over = Some(ItemKey::Clock);
        let mut page = Page { over, keeps: Some(id("board")), ..Page::default() };
        let clock = &self.now;
        let time = time_text(clock, self.config.widgets.shows(Detail::TwelveHours), false);
        let (day, month) = (weekday_name(clock.weekday), month_name(clock.month));
        let date = if english() {
            format!("{day}, {month} {}, {}", clock.day, clock.year)
        } else {
            format!("{day}, {} {}, {}", clock.day, month.to_lowercase(), clock.year)
        };
        let wide = width(&time, 30.0, 600).ceil() + 4.0;
        page.put("time", [L + 4.0, 12.0, L + 4.0 + wide, 52.0], text(time, 30.0, 600, INK, wide, Align::Left));
        let l = L + 4.0 + wide + 10.0;
        page.put("date", [l, 21.0, R - 4.0, 47.0], text(date, 13.0, 400, SOFT, R - 4.0 - l, Align::Right));
        page.put("head line", [L, HEAD, R, HEAD + 1.0], block(0.0, LINE));
        page.put(
            "title",
            [L + 4.0, t, L + 160.0, b],
            text(say("Thông báo", "Notifications"), 15.0, 600, INK, 156.0, Align::Left),
        );
        let gear = [R - 30.0, t, R, b];
        page.put("set", gear, Face::Area).does(|_| {
            open("ms-settings:notifications", |_| {});
            Then::Leave
        });
        page.put("gear", gear, symbol('\u{E713}', 14.0, INK));
        let bare = notes.is_empty() || self.inbox.allowed == Some(false);
        if let Some(quiet) = self.inbox.quiet {
            let r = if bare { R - 32.0 } else { R - 100.0 };
            let moon = [r - 30.0, t, r, b];
            let face = if quiet { block(9.0, FILL) } else { Face::Area };
            page.put("quiet", moon, face).does(move |content| content.hush(!quiet));
            page.put("moon sign", moon, symbol('\u{E7ED}', 14.0, if quiet { BRASS } else { INK }));
        }
        let end = if bare {
            self.nothing(&mut page)
        } else {
            let clear = [R - 98.0, t, R - 34.0, b];
            page.put("clear", clear, Face::Area).does(|content| {
                content.inbox.notes.clear();
                content.inbox.reader.iter().for_each(Notifications::clear);
                Then::Stay
            });
            page.put("clear text", clear, text(say("Xóa hết", "Clear all"), 12.5, 400, INK, 64.0, Align::Middle));
            let (mut y, first) = (TOP, page.parts.len());
            for (n, note) in notes.iter().enumerate() {
                let new = page.parts.len();
                let id = note.id;
                let age = SystemTime::now().duration_since(note.at).unwrap_or_default();
                let card = Card {
                    key: ("card", id.into()),
                    app: if note.app.is_empty() { "Windows" } else { &note.app },
                    title: &note.title,
                    text: &note.text,
                    when: when(age, &local(note.at), &now()),
                    icon: self.icon_for(&note.app_id),
                    ground: block(12.0, CARD),
                };
                let drop = move |content: &mut Content| {
                    content.drop_note(id);
                    Then::Stay
                };
                y = self.card(card, y, &mut page, width, move |content| content.open_note(id), drop) + CARD_GAP;
                page.parts[new..].iter_mut().for_each(|part| part.slides = Some(n as u32));
            }
            let tall = y - CARD_GAP - TOP;
            // What is below may need the room.
            let end = TOP + tall.min(self.list_tall());
            page.scroll(0, first, [L, TOP, R, end], tall);
            end
        };
        let end = self.month(end + 10.0, &mut page) + 10.0;
        page.shift(0, BESIDE);
        page.views[0].iter_mut().for_each(|([l, _, r, _], _)| (*l, *r) = (*l + BESIDE, *r + BESIDE));
        page.size = (BESIDE + WIDE, end);
        self.to_do(&mut page, width);
        page
    }

    /// The app whose icon stands beside its notifications.
    pub fn icon_for(&self, app_id: &str) -> Option<AppKey> {
        let key = AppKey::new(Some(app_id), "");
        let on_dock = || self.app_of(app_id).filter(|app| self.icon_of(app).is_some());
        if self.start.app(&key).is_some() { Some(key) } else { on_dock() }
    }

    /// One notification from `top` down. Returns where it ends.
    pub fn card(
        &self,
        card: Card,
        top: f32,
        page: &mut Page,
        width: Width,
        open: impl Fn(&mut Content) -> Then + 'static,
        drop: impl Fn(&mut Content) -> Then + 'static,
    ) -> f32 {
        let named = |what| (card.key, what);
        let lines = broken(card.text, TEXT_WIDE, 2, |text| width(text, TEXT_SIZE, 400));
        let text_at = top + 26.0 + if card.title.is_empty() { 0.0 } else { 18.0 };
        let end = (text_at + lines.len() as f32 * LINE_TALL + 9.0).max(top + 48.0);
        page.put(named("whole"), [L, top, R, end], card.ground).does(open);
        let (y, b) = (top + 9.0, top + 25.0);
        let app = text(card.app, 12.0, 400, SOFT, R - 104.0 - TEXT, Align::Left);
        page.put(named("app"), [TEXT, y, R - 104.0, b], app);
        page.put(named("when"), [R - 100.0, y, R - 36.0, b], text(card.when, 12.0, 400, SOFT, 64.0, Align::Right));
        let mut line = |name: (&str, usize), t: f32, tall: f32, words: &str, size, weight, colour| {
            let words = text(words, size, weight, colour, TEXT_WIDE, Align::Left);
            page.put((card.key, name), [TEXT, t, TEXT + TEXT_WIDE, t + tall], words);
        };
        if !card.title.is_empty() {
            line(("title", 0), top + 26.0, 18.0, card.title, 13.0, 600, INK);
        }
        for (n, words) in lines.iter().enumerate() {
            line(("text", n), text_at + n as f32 * LINE_TALL, LINE_TALL, words, TEXT_SIZE, 400, SOFT);
        }
        let icon = card.icon.map_or_else(|| symbol('\u{EA8F}', 18.0, SOFT), Face::Icon);
        page.put(named("icon"), [L + 10.0, top + 10.0, L + 38.0, top + 38.0], icon);
        let cross = [R - 32.0, top + 5.0, R - 6.0, top + 31.0];
        page.put(named("drop"), cross, Face::Area).does(drop);
        page.put(named("cross"), cross, symbol('\u{E711}', 10.0, SOFT));
        end
    }

    /// What stands there in place of a list. Returns where it ends.
    fn nothing(&self, page: &mut Page) -> f32 {
        let words = match self.inbox.allowed {
            None => say("Đang đọc thông báo", "Reading notifications"),
            Some(true) => say("Không có thông báo mới", "No new notifications"),
            Some(false) => {
                say("Windows chưa cho dock đọc thông báo", "Windows does not let the dock read notifications yet")
            }
        };
        let face = text(words, 13.0, 400, SOFT, R - L, Align::Middle);
        page.put(("nothing", words), [L, TOP, R, TOP + 48.0], face);
        if self.inbox.allowed != Some(false) {
            return TOP + 48.0;
        }
        let button = [WIDE / 2.0 - 60.0, TOP + 46.0, WIDE / 2.0 + 60.0, TOP + 78.0];
        page.put("allow", button, block(9.0, CARD)).does(|_| {
            open("ms-settings:privacy-notifications", |_| {});
            Then::Leave
        });
        page.put("allow text", button, text(say("Mở cài đặt", "Open settings"), 13.0, 600, INK, 120.0, Align::Middle));
        TOP + 86.0
    }

    /// The month, from `top` down. Returns where it ends.
    fn month(&self, top: f32, page: &mut Page) -> f32 {
        let (now, shown, moons) = (now(), self.inbox.shown, self.config.widgets.shows(Detail::Lunar));
        let today = month_of(&now);
        let turns = |to: Month| {
            move |content: &mut Content| {
                content.inbox.shown = to;
                Then::Stay
            }
        };
        page.put("line", [L, top, R, top + 1.0], block(0.0, LINE));
        let (t, b) = (top + 8.0, top + 38.0);
        if shown != today {
            page.put("today", [L - 4.0, t, L + 150.0, b], Face::Area).does(turns(today));
        }
        let name = says!("{}, {}", "{} {}", month_name(shown.month), shown.year);
        page.put("month", [L + 4.0, t, L + 150.0, b], text(name, 13.0, 600, INK, 146.0, Align::Left));
        for (which, l, to) in [('\u{E76B}', R - 64.0, shown.before()), ('\u{E76C}', R - 32.0, shown.next())] {
            let rect = [l, t, l + 30.0, b];
            page.put(("turn", which), rect, Face::Area).does(turns(to));
            page.put(("arrow", which), rect, symbol(which, 11.0, INK));
        }
        let wide = (R - L) / 7.0;
        let cell = |n: usize, t: f32, tall: f32| {
            let l = L + (n % 7) as f32 * wide;
            [l, t, l + wide, t + tall]
        };
        for (n, name) in (1..8).map(weekday_short).enumerate() {
            page.put(("week", n), cell(n, b + 2.0, 20.0), text(name, 12.0, 400, SOFT, wide, Align::Middle));
        }
        if moons && shown == today {
            let Lunar { day, month, year, .. } = lunar(now.day, now.month, now.year);
            let words =
                if english() { format!("Lunar {day}/{month}") } else { format!("{day}/{month} {}", year_name(year)) };
            let (l, r) = (L + 150.0, R - 72.0);
            page.put("moon", [l, t, r, b], text(words, 12.0, 400, SOFT, r - l, Align::Right));
        }
        let (days, tall) = (b + 24.0, if moons { BOTH_TALL } else { DAY_TALL });
        for (n, day) in shown.days().into_iter().enumerate() {
            let Some(day) = day else { continue };
            let [l, t, r, b] = cell(n, days + (n / 7) as f32 * tall, tall);
            let here = shown == today && day == now.day;
            if here {
                let (x, y) = ((l + r) / 2.0, (t + b) / 2.0);
                let (half, radius) = if moons { (18.0, 11.0) } else { (13.0, 13.0) };
                page.put("round", [x - half, y - half, x + half, y + half], block(radius, BRASS));
            }
            let (weight, colour) = if here { (600, DARK) } else { (400, INK) };
            // Named with its month, so that one month fades into the next.
            let named = |what| (what, shown.year, shown.month, day);
            let number = day_number(shown.year, shown.month, day);
            let chosen = self.inbox.day == number;
            let whole = [l + 2.0, t + 1.0, r - 2.0, b - 1.0];
            if chosen && !here {
                page.put(named("chosen"), whole, block(10.0, FILL));
            }
            page.put(named("choose"), whole, Face::Area).does(move |content| {
                content.inbox.day = if chosen { content.shelf.known.today() } else { number };
                content.type_anew();
                Then::Stay
            });
            if self.reminders_of(number).next().is_some() {
                let (x, y) = ((l + r) / 2.0 + 12.0, t + if moons { 6.0 } else { 8.0 });
                let dot = block(2.5, if here { DARK } else { BRASS });
                page.put(named("dot"), [x - 2.5, y - 2.5, x + 2.5, y + 2.5], dot);
            }
            let words = text(day.to_string(), 13.0, weight, colour, wide, Align::Middle);
            page.put(named("day"), [l, t, r, if moons { t + 23.0 } else { b }], words);
            if moons {
                // A new month of the moon says which one it is.
                let words = match lunar(day, shown.month, shown.year) {
                    Lunar { day: 1, month, leap, .. } => format!("1/{month}{}", if leap { "n" } else { "" }),
                    Lunar { day, .. } => day.to_string(),
                };
                let words = text(words, 10.0, 400, if here { DARK } else { SOFT }, wide, Align::Middle);
                page.put(named("moon"), [l, t + 20.0, r, t + 34.0], words);
            }
        }
        days + WEEKS as f32 * tall
    }

    fn reminders_of(&self, day: i64) -> impl Iterator<Item = &Kept<Reminder>> {
        let known = &self.shelf.known;
        known.things.reminders.iter().filter(move |reminder| day_at(reminder.at, known.east) == day)
    }

    fn month_tall(&self) -> f32 {
        62.0 + WEEKS as f32 * if self.config.widgets.shows(Detail::Lunar) { BOTH_TALL } else { DAY_TALL }
    }

    /// How tall the list of notifications may get: the month below needs its room.
    fn list_tall(&self) -> f32 {
        (self.panels.tall - TOP - 20.0 - self.month_tall()).clamp(LEAST, TALLEST)
    }

    /// All there is to do in one list, day by day, and below it a line to add something. What is
    /// typed there is for the chosen day.
    fn to_do(&self, page: &mut Page, width: Width) {
        let (r, b, known) = (BESIDE - L, page.size.1, &self.shelf.known);
        let (today, all) = (known.today(), &known.things.reminders);
        page.put(
            "to do title",
            [L + 4.0, 16.0, r, 46.0],
            text(say("Nhắc việc", "Reminders"), 15.0, 600, INK, 200.0, Align::Left),
        );
        page.put("beside", [BESIDE, L, BESIDE + 1.0, b - L], block(0.0, LINE));
        let (top, end) = (54.0, b - 84.0);
        let (mut y, first, mut last) = (top, page.parts.len(), None);
        for one in all {
            let day = day_at(one.at, known.east);
            if last.replace(day) != Some(day) {
                y += if y > top { 6.0 } else { 0.0 };
                let ink = if day == today { BRASS } else { SOFT };
                let name = text(self.name_of(day), 12.0, 600, ink, r - L - 4.0, Align::Left);
                page.put(("day name", day), [L + 4.0, y, r, y + 24.0], name);
                y += 24.0;
            }
            y = self.row(one, y, page, width);
        }
        if all.is_empty() {
            let words = text(say("Chưa có việc nào", "Nothing to do yet"), 13.0, 400, SOFT, r - L, Align::Middle);
            page.put("nothing to do", [L, top, r, end], words);
        } else {
            page.scroll(1, first, [L - 4.0, top, r + 4.0, end], y - top);
        }
        let hint = if self.inbox.day == today {
            say("Giờ và việc, rồi bấm Enter", "Time and what to do").into()
        } else {
            says!("Thêm cho {}", "Add for {}", self.name_of(self.inbox.day))
        };
        self.shelf.field.put(page, [L, b - 76.0, r, b - 38.0], '\u{E710}', &hint, self.caret(), width);
        let wrong = self.shelf.wrong;
        let words = if wrong {
            say("Giờ đã qua hoặc chưa có việc. Thử: 15:00 họp", "Past, or nothing to do. Try: 3pm meeting")
        } else {
            say("Ví dụ: 15:00 họp, mai 8h gọi mẹ", "Example: 3pm meeting, tomorrow 8am call mom")
        };
        let words = text(words, 12.0, 400, if wrong { HOT } else { SOFT }, r - L - 4.0, Align::Left);
        page.put(("example", wrong), [L + 4.0, b - 32.0, r, b - 14.0], words);
    }

    /// Such as "Hôm nay, 26/12" or "Thứ hai, 28/12".
    fn name_of(&self, day: i64) -> String {
        let (year, month, date) = date_of(day);
        let name = match day - self.shelf.known.today() {
            0 => say("Hôm nay", "Today"),
            1 => say("Ngày mai", "Tomorrow"),
            _ => weekday_name(weekday(year, month, date)),
        };
        format!("{name}, {}", day_text(month, date))
    }

    /// One thing to do, from `y` down. A click says that it is done. Returns where it ends.
    fn row(&self, one: &Kept<Reminder>, y: f32, page: &mut Page, width: Width) -> f32 {
        let (which, r, l) = (one.id, BESIDE - L, L + 48.0);
        let named = |what| ("to do", which, what);
        let wide = r - 30.0 - l;
        let lines = broken(&one.text, wide, 2, |text| width(text, 13.0, 400));
        let b = y + ROW + lines.len().saturating_sub(1) as f32 * LINE_TALL;
        page.put(named("whole"), [L - 2.0, y + 1.0, r - 30.0, b - 1.0], Face::Area).does(move |content| {
            content.finish_reminder(which);
            Then::Stay
        });
        let (late, faint) = (one.rang && !one.done, [SOFT[0], SOFT[1], SOFT[2], SOFT[3] * 0.6]);
        let ink = |usual| if one.done { faint } else { usual };
        let hour = if one.done {
            symbol('\u{E73E}', 11.0, faint)
        } else {
            let hour = hour_text(one.at, self.shelf.known.east);
            text(hour, 12.5, 600, if late { HOT } else { BRASS }, 40.0, Align::Left)
        };
        page.put((named("hour"), one.done), [L + 4.0, y, L + 44.0, y + ROW], hour);
        for (n, words) in lines.into_iter().enumerate() {
            let t = y + 6.0 + n as f32 * LINE_TALL;
            let words = text(words, 13.0, 400, ink(INK), wide, Align::Left);
            page.put((named("what"), n), [l, t, l + wide, t + 18.0], words);
        }
        let cross = [r - 28.0, y + 1.0, r, y + ROW - 1.0];
        page.put(named("drop"), cross, Face::Area).does(move |content| {
            content.change(|desk| desk.reminders.retain(|one| one.id != which));
            Then::Stay
        });
        page.put(named("cross"), cross, symbol('\u{E711}', 9.0, SOFT));
        b
    }
}
