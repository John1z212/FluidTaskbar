//! The widgets at work: their faces on the bar, and what is done and typed in their panels.

use std::{
    collections::HashMap,
    hash::Hash,
    mem::take,
    path::PathBuf,
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    calc::{calc, number_text},
    cities::find,
    clock::{Clocks, Countdown},
    colour::hex_text,
    desk::Desk,
    file,
    kept::Kept,
    options::Toggle,
    row::ItemKey,
    spring::Spring,
    tray::Key,
    typing::Typing,
    usage::Usage,
    weather::Match,
    when::{named_day, reminder, reminder_on},
    widgets::{Place, Widget},
};
use dock_render::{Quad, SpriteKey, Sprites, TextLine};
use dock_system::{
    actions::press_windows,
    clipboard::set_clipboard_text,
    com::aside,
    home::{data_dir, keep_spare},
    language::Language,
    log,
    music::{Cover, Wish},
    power::{Power, power},
    sound::ring,
    state::{east, unix_now},
    window_list::title,
};
use windows::Win32::UI::Input::KeyboardAndMouse::VK_D;

use crate::{
    bubble::Picture,
    content::Content,
    page::{Face, INK, Page, Part, PartId, Then, Width, id},
    panels::{Panel, look},
    scene::Placed,
    sources::{Readers, Seen},
    text_field::TextField,
    widgets::{Known, NOTCH, Room, cover_key, face, is_play, is_typed, page_of},
};

/// One face goes over into the next.
const MIX: (f32, f32) = (170.0, 26.0);
/// A shorter name fits too many places.
const SHORTEST: usize = 2;
/// So many sums are remembered.
const SUMS: usize = 30;
/// The use of the apps is added up this often, in seconds, and written down this often.
const ADDS: f64 = 55.0;
const WRITES: Duration = Duration::from_secs(300);

type Drawn = Vec<(Part, Option<Picture>)>;

/// A widget as it stands on the bar.
struct Shown {
    wide: f32,
    parts: Drawn,
    /// What it showed before, and how far it has gone over from that.
    was: Drawn,
    mix: Spring,
}

impl Shown {
    fn shows(&self, parts: &[Part]) -> bool {
        self.parts.iter().map(|(part, _)| part).eq(parts)
    }
}

pub struct Shelf {
    pub known: Known,
    pub readers: Readers,
    /// Widgets there is no room for on the bar.
    pub dropped: Vec<Widget>,
    /// The slider that is dragged, and how far along it is, from 0 to 1.
    pub held: Option<(PartId, f32)>,
    /// What the user types in the panel of a widget, and whether it could not be read.
    pub field: TextField,
    pub wrong: bool,
    /// The user looks for the city whose weather is to be shown.
    pub finds: bool,
    /// What of the quick settings is open, the network there that shows more, and the device
    /// that is being connected or let go.
    pub room: Room,
    pub picked: Option<Vec<u8>>,
    /// Whether Windows is to join by itself the network whose password is typed.
    pub auto: bool,
    pub calls: Option<(u128, bool)>,
    /// The user says when the tokens of Claude for a week come back.
    pub sets_week: bool,
    /// The Wi-Fi and the Bluetooth that the airplane mode has turned off.
    pub grounded: [bool; 2],
    /// Whether this name has been looked for, and what was found last. `None` inside if the
    /// net does not answer.
    pub asked: bool,
    pub cities: Option<(String, Option<Vec<Match>>)>,
    /// The user chooses which small icons the tray hides.
    pub sorts: bool,
    /// The names of the windows are to be read again.
    pub titles: bool,
    /// Where the things on the desk are kept. `None` for tests.
    pub folder: Option<PathBuf>,
    /// The clocks as they were written down.
    clocks: Clocks,
    faces: HashMap<Widget, Shown>,
    /// Those that had something to show the last time.
    row: Vec<Widget>,
    /// The covers, the latest at the end, and the small icons.
    covers: Vec<SpriteKey>,
    tray: Vec<SpriteKey>,
    /// The small icons on the bar.
    pub small: Vec<(Key, SpriteKey, f32)>,
    /// 1 at 96 dpi.
    pub scale: f32,
    /// The app in use and since when, and since when there is something to write down.
    follows: Option<(String, f64)>,
    unwritten: Option<Instant>,
}

impl Shelf {
    pub fn new() -> Self {
        let folder = if cfg!(test) { None } else { data_dir().ok() };
        let mut known = Known { east: east(), now: unix_now(), ..Known::default() };
        if let Some(folder) = &folder {
            known.things = Desk::load(&folder.join("desk.json"));
            known.usage = Usage::load(&folder.join("usage.json"));
            let Clocks { timer, pomodoro, stopwatch, off } =
                Clocks::read(&file::read(&folder.join("clocks.json")).unwrap_or_default());
            (known.timer, known.pomodoro, known.stopwatch) = (timer, pomodoro, stopwatch);
            // Without a warning, so it never turns the computer off if the time has passed.
            known.off = off.map(|at| (at, false));
        }
        Self {
            known,
            readers: Readers::default(),
            dropped: Vec::new(),
            held: None,
            field: TextField::default(),
            wrong: false,
            finds: false,
            room: Room::All,
            picked: None,
            auto: true,
            calls: None,
            sets_week: false,
            grounded: [false; 2],
            asked: false,
            cities: None,
            sorts: false,
            titles: false,
            folder,
            clocks: Clocks::default(),
            faces: HashMap::new(),
            row: Vec::new(),
            covers: Vec::new(),
            tray: Vec::new(),
            small: Vec::new(),
            scale: 1.0,
            follows: None,
            unwritten: None,
        }
    }

    /// The graphics device is a new one.
    pub fn forget(&mut self) {
        self.faces.clear();
        self.row.clear();
        self.covers.clear();
        self.tray.clear();
        self.small.clear();
    }

    pub fn pictures(&self) -> impl Iterator<Item = &SpriteKey> {
        self.covers.iter().chain(&self.tray)
    }

    /// Moves everything on by `dt` seconds. Returns whether anything still moves.
    pub fn step(&mut self, dt: f32, calm: bool) -> bool {
        let mut moving = false;
        for shown in self.faces.values_mut() {
            if calm {
                shown.mix.snap(1.0);
            } else {
                moving |= shown.mix.step(dt);
            }
            if shown.mix.x >= 0.996 {
                shown.was.clear();
            }
        }
        moving
    }

    /// Writes the clocks down if somebody has changed one.
    fn save_clocks(&mut self) {
        let Known { timer, pomodoro, stopwatch, off, .. } = &self.known;
        let (old, off) = (&self.clocks, off.map(|(at, _)| at));
        if old.timer == *timer && old.pomodoro == *pomodoro && old.stopwatch == *stopwatch && old.off == off {
            return;
        }
        self.clocks = Clocks { timer: *timer, pomodoro: *pomodoro, stopwatch: stopwatch.clone(), off };
        let file = self.folder.as_ref().map(|folder| folder.join("clocks.json"));
        if let Some(Err(e)) = file.map(|file| file::replace(&file, &self.clocks.write())) {
            log!("dock: the clocks could not be saved: {e}");
        }
        keep_spare_too();
    }

    fn save_usage(&mut self) {
        let Some(folder) = self.folder.as_ref().filter(|_| self.unwritten.take().is_some()) else { return };
        if let Err(e) = self.known.usage.save(&folder.join("usage.json")) {
            log!("dock: the use of the apps could not be saved: {e}");
        }
    }
}

impl Drop for Shelf {
    fn drop(&mut self) {
        self.save_usage();
    }
}

/// What a click on a widget does that needs no panel.
pub fn at_once(widget: Widget) -> Option<Then> {
    (widget == Widget::Desktop).then(|| {
        press_windows(Some(VK_D));
        Then::Leave
    })
}

fn keep_spare_too() {
    if !cfg!(test) {
        aside("spare", keep_spare);
    }
}

fn turn_off(what: Power) {
    log!("dock: the widget asks for {what:?}");
    if !cfg!(test)
        && let Err(e) = power(what)
    {
        log!("dock: Windows refuses that: {e}");
    }
}

impl Content {
    /// What of the widgets an open panel shows.
    fn seen(&self, away: bool) -> Seen {
        let widget = if let Some(Panel::Widget(widget)) = self.panels.open { Some(widget) } else { None };
        let open = |panel| self.panels.open == Some(panel);
        let room = if widget == Some(Widget::Quick) { self.shelf.room } else { Room::All };
        Seen { widget, room, tray: open(Panel::Drawer), store: open(Panel::Store), away }
    }

    /// Whether the open panel is another one than the readers know of.
    pub fn sees_others(&self, away: bool) -> bool {
        self.seen(away) != self.shelf.seen()
    }

    pub fn shows_widgets(&self) -> bool {
        matches!(self.panels.open, Some(Panel::Widget(_) | Panel::Drawer | Panel::Store))
    }

    /// Starts and ends the readers, and has the clocks ring. Returns whether one calls the
    /// user. `nobody`: the computer is on its own.
    pub fn mind_widgets(&mut self, away: bool, nobody: bool) -> bool {
        let seen = self.seen(away);
        self.shelf.known.now = unix_now();
        let rang = self.shelf.known.mind_clocks(seen.widget);
        if rang.reminds {
            self.save_desk();
        }
        if rang.off {
            turn_off(Power::ShutDown);
        }
        if rang.calls && !cfg!(test) {
            ring();
        }
        self.mind_usage(nobody);
        if seen.widget.is_none() {
            let shelf = &mut self.shelf;
            (shelf.held, shelf.known.copied, shelf.known.asks) = (None, None, None);
        }
        let front = self.front.filter(|id| *id != 0);
        self.shelf.follow_front(front);
        self.shelf.want(&self.config.widgets, seen, self.config.options[Toggle::Cover]);
        self.shelf.save_clocks();
        if take(&mut self.shelf.titles) || front != self.shelf.known.front {
            self.read_titles(front, seen.widget == Some(Widget::Title));
        }
        rang.calls
    }

    /// Reads the name of the window in use, and of `all` that are open.
    fn read_titles(&mut self, front: Option<WindowId>, all: bool) {
        let ids = self.apps.list().iter().flat_map(|app| &app.windows).filter(|_| all);
        let windows = ids.map(|id| (*id, title(*id))).collect();
        let known = &mut self.shelf.known;
        (known.title, known.windows, known.front) = (front.map(title).unwrap_or_default(), windows, front);
    }

    /// Adds up how long each app is in use, unless `nobody` is there.
    fn mind_usage(&mut self, nobody: bool) {
        let on = self.config.widgets.place(Widget::System) != Place::Off;
        let front = self.front.filter(|_| on && !nobody);
        let app = front.and_then(|front| self.apps.list().iter().find(|app| app.windows.contains(&front)));
        let Shelf { known, follows, unwritten, .. } = &mut self.shelf;
        let same = follows.as_ref().map(|(name, _)| &**name) == app.map(|app| &*app.name);
        if let Some((name, since)) = follows.take_if(|(_, since)| !same || known.now - *since >= ADDS) {
            known.usage.add(known.today(), &name, known.now - since);
            unwritten.get_or_insert_with(Instant::now);
        }
        if follows.is_none() {
            *follows = app.map(|app| (app.name.to_string(), known.now));
        }
        if unwritten.is_some_and(|since| since.elapsed() > WRITES || !on) {
            self.shelf.save_usage();
        }
    }

    fn save_desk(&self) {
        let file = self.shelf.folder.as_ref().map(|folder| folder.join("desk.json"));
        if let Some(Err(e)) = file.map(|file| self.shelf.known.things.save(&file)) {
            log!("dock: the desk could not be saved: {e}");
        }
        keep_spare_too();
    }

    /// Something is done in a panel at this moment.
    pub fn touch(&mut self) -> &mut Known {
        let known = &mut self.shelf.known;
        (known.now, known.asks) = (unix_now(), None);
        known
    }

    /// Changes what lies on the desk, and remembers it.
    pub fn change<T>(&mut self, how: impl FnOnce(&mut Desk) -> T) -> T {
        let done = how(&mut self.touch().things);
        self.save_desk();
        done
    }

    /// Copies a text, and shows that in the row of this name.
    pub fn copy(&mut self, key: impl Hash, text: &str) {
        let copied = cfg!(test) || set_clipboard_text(0, text);
        self.touch().copied = copied.then(|| id(key));
    }

    pub fn count_down(&mut self, seconds: f64) {
        let known = self.touch();
        known.timer = Countdown::start(seconds, known.now);
    }

    /// Restarts and turns off only once the user has said so twice.
    pub fn power(&mut self, what: Power) -> Then {
        let sure = self.shelf.known.asks == Some(what) || !matches!(what, Power::Restart | Power::ShutDown);
        self.touch().asks = (!sure).then_some(what);
        if !sure {
            return Then::Stay;
        }
        turn_off(what);
        Then::Close
    }

    /// Has the window in use take another language.
    pub fn speak(&mut self, language: &Language) -> Then {
        self.touch().take_language(language);
        self.shelf.speak(self.front, language);
        Then::Close
    }

    /// Has the input method of the window in use write something else.
    pub fn write(&mut self, typing: Typing) {
        if let Some(tongue) = &mut self.touch().tongue {
            tongue.typing = Some(typing);
        }
        self.shelf.write(self.front, typing);
    }

    pub fn keep_colour(&mut self, colour: [u8; 3]) {
        if !cfg!(test) {
            set_clipboard_text(0, &hex_text(colour));
        }
        self.change(|desk| desk.add_colour(colour));
    }

    pub fn add_city(&mut self, name: &str) {
        self.change(|desk| desk.add_city(name));
        self.shelf.read_again(Widget::Cities);
        self.type_anew();
    }

    /// The files at hand that are still there. The last comes first: left on the dock again they
    /// stand as they did.
    pub fn files_at_hand(&self) -> Vec<PathBuf> {
        let known = &self.shelf.known;
        let files = known.things.files.iter().rev().map(|file| &file.it);
        files.filter(|file| !known.missing.contains(file)).cloned().collect()
    }

    pub fn add_files(&mut self, files: Vec<PathBuf>) {
        self.shelf.known.missing.retain(|gone| !files.contains(gone));
        self.change(|desk| desk.add_files(files));
    }

    pub fn press_calc(&mut self, key: char) -> Then {
        self.touch().copied = None;
        match key {
            '=' => return self.add_typed(),
            'C' => self.shelf.field = TextField::default(),
            _ => _ = self.shelf.field.insert(&key.to_string()),
        }
        self.panels.wake_caret();
        Then::Stay
    }

    /// Keeps what was typed.
    pub fn add_typed(&mut self) -> Then {
        if self.panels.open == Some(Panel::Banner) {
            return self.answer();
        }
        let (text, open) = (self.shelf.field.text().to_string(), self.seen(false).widget);
        let known = self.touch();
        let (now, today, east) = (known.now, known.today(), known.east);
        if open == Some(Widget::Calc) {
            if let Ok(value) = calc(&text) {
                let shelf = &mut self.shelf;
                shelf.field = TextField::default();
                shelf.field.insert(&number_text(value));
                // Enter once more is no new sum.
                if shelf.field.text() != text.trim() {
                    let sum = text.trim().trim_end_matches('=').trim().to_string();
                    shelf.known.sums.insert(0, Kept::from((sum, value)));
                    shelf.known.sums.truncate(SUMS);
                }
                shelf.known.copied = None;
            }
            return Then::Stay;
        }
        if open == Some(Widget::Quick) {
            return self.join_typed();
        }
        let day = self.is_board_open().then_some(self.inbox.day);
        let took = self.change(|desk| match open {
            None if let Some(day) = day => {
                reminder_on(day, &text, now, east).map(|(what, at)| desk.add_reminder(what, at)).is_some()
            }
            Some(Widget::Notes) => desk.add_note(&text),
            Some(Widget::Days) => named_day(&text, today).map(|(name, day)| desk.add_day(name, day)).is_some(),
            Some(Widget::Reminders) => {
                reminder(&text, now, east).map(|(what, at)| desk.add_reminder(what, at)).is_some()
            }
            Some(Widget::Cities) => find(&text).any(|city| desk.add_city(city)),
            _ => desk.add_task(&text),
        });
        if took {
            self.shelf.known.copied = None;
            self.shelf.read_again(Widget::Cities);
            self.type_anew();
        } else {
            self.shelf.wrong = true;
        }
        Then::Stay
    }

    /// Says that it is done, or that it is not.
    pub fn finish_reminder(&mut self, which: u32) {
        self.change(|desk| desk.reminders.iter_mut().filter(|r| r.id == which).for_each(|r| r.done ^= true));
    }

    /// The line one types into is empty, with a caret that blinks.
    pub fn type_anew(&mut self) {
        let shelf = &mut self.shelf;
        (shelf.field, shelf.wrong, shelf.asked) = (TextField::default(), false, false);
        self.panels.wake_caret();
    }

    /// The panel of a widget is about to show.
    pub fn begin_widget(&mut self, widget: Widget) {
        self.shelf.look();
        self.touch().copied = None;
        self.shelf.sets_week = false;
        (self.shelf.room, self.shelf.picked, self.shelf.calls) = (Room::All, None, None);
        self.shelf.finds = widget == Widget::Weather && self.config.widgets.city.is_none();
        self.panels.stop_waiting();
        if self.types_in(widget) {
            self.type_anew();
        }
    }

    /// Whether what is typed goes to this widget, when its panel is open.
    pub fn types_in(&self, widget: Widget) -> bool {
        is_typed(widget)
            || widget == Widget::Weather && self.shelf.finds
            || widget == Widget::Quick && self.types_password()
    }

    /// Whether a network is open that has to be told its password.
    fn types_password(&self) -> bool {
        let shelf = &self.shelf;
        let picked = shelf.known.around.list.iter().find(|one| Some(&one.id) == shelf.picked.as_ref());
        shelf.room == Room::Wifi && picked.is_some_and(|one| !one.on)
    }

    /// Something was typed there. Returns whether that is the name of a place to look for.
    pub fn place_typed(&mut self) -> bool {
        (self.shelf.asked, self.shelf.wrong) = (false, false);
        self.shelf.finds && self.shelf.field.text().trim().chars().count() >= SHORTEST
    }

    /// Whether the places are listed whose name was typed.
    pub fn has_places(&self) -> bool {
        let typed = self.shelf.field.text().trim();
        matches!(&self.shelf.cities, Some((name, Some(list))) if name == typed && !list.is_empty())
    }

    pub fn open_widget(&mut self, widget: Widget) -> Then {
        self.panels.open = Some(Panel::Widget(widget));
        self.begin_widget(widget);
        Then::Stay
    }

    /// Looks for the city whose weather is to be shown.
    pub fn find_city(&mut self) -> Then {
        self.open_widget(Widget::Weather);
        self.shelf.finds = true;
        self.type_anew();
        Then::Stay
    }

    /// The page of a widget, over the button of all of them if it is not on the bar. `None` if
    /// there is nothing to show.
    pub fn widget_page(&self, widget: Widget, width: Width) -> Option<Page> {
        let on_bar = Some(ItemKey::Widget(widget)).filter(|key| self.scene.middle_of(key).is_some());
        page_of(widget, self, width, on_bar.unwrap_or(ItemKey::Store))
    }

    fn faces(&self, sprites: &mut Sprites) -> Vec<(Widget, f32, Vec<Part>)> {
        let mut width = |text: &str, size, weight| {
            sprites.width(&TextLine { text: text.into(), size, weight, colour: INK, symbol: false }, self.scale)
        };
        let (widgets, known) = (&self.config.widgets, &self.shelf.known);
        let accent = self.config.options.skin.accent.rgba();
        // One whose time is up comes out of the drawer until the user has seen it.
        let calls = known.rings.iter().copied().filter(|widget| widgets.place(*widget) != Place::Dock);
        let news = widgets.at(Place::Drawer).filter(|widget| known.has_news(*widget) && !known.rings.contains(widget));
        let mut faces = Vec::new();
        for widget in calls.chain(news).chain(widgets.at(Place::Dock)) {
            if let Some((wide, parts)) = face(widget, widgets, known, accent, &mut width) {
                faces.push((widget, wide.ceil(), parts));
            }
        }
        faces
    }

    /// Whether the widgets on the bar are to look another way than they do.
    pub fn have_faces_changed(&self, sprites: &mut Sprites) -> bool {
        let faces = self.faces(sprites);
        let same = |(widget, wide, parts): &(Widget, f32, Vec<Part>)| {
            self.shelf.faces.get(widget).is_some_and(|shown| shown.wide == *wide && shown.shows(parts))
        };
        self.shelf.small != self.shelf.known.on_bar().collect::<Vec<_>>()
            || !faces.iter().map(|(widget, ..)| widget).eq(&self.shelf.row)
            || !faces.iter().all(same)
    }

    /// Draws the faces anew. Returns the widgets on the bar and how wide they are.
    pub fn dress_widgets(&mut self, sprites: &mut Sprites) -> Vec<(Widget, f32)> {
        self.ready_covers(sprites);
        self.shelf.small = self.shelf.known.on_bar().collect();
        let (scale, faces) = (self.scale, self.faces(sprites));
        self.shelf.row = faces.iter().map(|(widget, ..)| *widget).collect();
        let mut row = Vec::new();
        for (widget, wide, parts) in faces {
            row.push((widget, wide));
            let stands = self.scene.middle_of(&ItemKey::Widget(widget)).is_some();
            let old = self.shelf.faces.remove(&widget).filter(|_| stands);
            // The load and the volume change too often for more than a glance.
            let slow = matches!(widget, Widget::Music | Widget::Weather);
            let (was, mix) = match old {
                Some(old) if slow && !old.shows(&parts) => (old.parts, Spring { x: 0.0, ..old.mix }),
                Some(old) => (old.was, old.mix),
                None => (Vec::new(), Spring::new(1.0, MIX.0, MIX.1)),
            };
            let draw = |part: Part| {
                let picture = if let Face::Text(text) = &part.face { sprites.text(text, scale).ok() } else { None };
                (part, picture)
            };
            let parts = parts.into_iter().map(draw).collect();
            self.shelf.faces.insert(widget, Shown { wide, parts, was, mix });
        }
        row
    }

    /// Has the cover of the song and the small icons on the graphics card.
    pub fn ready_covers(&mut self, sprites: &mut Sprites) {
        let Shelf { known, covers, tray, .. } = &mut self.shelf;
        let mut put = |cover: &Cover| {
            let key = cover_key(cover);
            (sprites.has(key) || sprites.set_cover(key, &cover.pixels).is_ok()).then_some(key)
        };
        let small = known.tray.iter().filter_map(|small| small.picture.as_ref());
        let told = self
            .bands
            .values()
            .flat_map(|band| band.mark.iter().chain(band.buttons.iter().filter_map(|button| button.picture.as_ref())));
        let all: Vec<SpriteKey> = small.chain(told).filter_map(&mut put).collect();
        let now = known.track.as_ref().and_then(|track| put(track.cover.as_ref()?));
        let mut gone = all != *tray;
        *tray = all;
        if let Some(now) = now.filter(|now| covers.last() != Some(now)) {
            covers.retain(|known| *known != now);
            covers.push(now);
            // The one before it still fades away.
            if covers.len() > 2 {
                covers.remove(0);
                gone = true;
            }
        }
        if gone {
            self.keep_icons(sprites);
        }
    }

    /// Has the small icon of a program always stand on the bar, or no longer.
    pub fn keep_small(&mut self, key: Key, on: bool) -> Then {
        let program = self.shelf.known.small(key).map(|small| small.program.clone()).filter(|name| !name.is_empty());
        if let Some(program) = program {
            let kept = &mut self.config.widgets.tray;
            kept.retain(|known| *known != program);
            if on {
                kept.push(program);
            }
            self.wants.save = true;
        }
        Then::Stay
    }

    /// Has the tray show the small icon of a program, or no longer.
    pub fn hide_small(&mut self, key: Key, on: bool) {
        let program = self.shelf.known.small(key).map(|small| small.program.clone()).filter(|name| !name.is_empty());
        if let Some(program) = program {
            let hidden = &mut self.config.widgets.hidden;
            hidden.retain(|known| *known != program);
            if on {
                hidden.push(program);
            }
            self.wants.save = true;
        }
    }

    pub fn put_widget(&self, quads: &mut Vec<Quad>, widget: Widget, item: &Placed, x: f32, top: f32) {
        let Some(shown) = self.shelf.faces.get(&widget) else { return };
        let scale = self.scale;
        let left = (x - shown.wide / 2.0 * scale).round();
        // While the bar makes room for it, or a song with a longer name comes.
        let clip = Some([x - item.room / 2.0, top - 40.0 * scale, x + item.room / 2.0, top + 100.0 * scale]);
        let mix = shown.mix.x.clamp(0.0, 1.0);
        let same = |part: &Part, all: &Drawn| all.iter().any(|(other, _)| other == part);
        let old = shown.was.iter().filter(|(part, _)| !same(part, &shown.parts)).map(|part| (part, 1.0 - mix));
        let new = shown.parts.iter().map(|part| {
            let stays = shown.was.is_empty() || same(&part.0, &shown.was);
            (part, if stays { 1.0 } else { mix })
        });
        for ((part, picture), alpha) in old.chain(new) {
            let [l, t, r, b] = part.rect.map(|v| v * scale);
            let place = [left + l, top + t, left + r, top + b];
            if let Some((look, rect)) = look(&part.face, *picture, place, scale, true) {
                quads.push(Quad { rect, clip, alpha: alpha * item.alpha, look });
            }
        }
    }

    /// A click `x` from the middle of a widget, at 96 dpi. Returns whether it means its panel.
    pub fn click_widget(&mut self, widget: Widget, x: f32) -> bool {
        let wide = self.shelf.faces.get(&widget).map_or(0.0, |shown| shown.wide);
        if widget == Widget::Music && is_play(wide, x + wide / 2.0) {
            self.shelf.ask_music(Wish::PlayPause);
            return false;
        }
        at_once(widget).is_none()
    }

    /// The wheel turned over the bar.
    pub fn wheel(&mut self, notches: f32) {
        let over = matches!(self.scene.over(), Some(ItemKey::Widget(Widget::Quick | Widget::Music)));
        if let Some((volume, _)) = self.shelf.known.volume.filter(|_| over) {
            self.shelf.set_volume(volume + notches * NOTCH);
        }
    }
}

/// What it does is no part of how something looks.
impl PartialEq for Part {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id && self.rect == other.rect && self.face == other.face
    }
}
