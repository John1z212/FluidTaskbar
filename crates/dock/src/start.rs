//! Start: what it knows, what is typed and chosen there, and the pictures it needs.

use std::{
    collections::HashMap,
    iter::once,
    mem::{replace, take},
    path::{Path, PathBuf},
    rc::Rc,
    time::Duration,
};

use dock_core::{
    apps::{App, AppKey, Pin},
    find::plain,
    options::Toggle,
    row::ItemKey,
    speech::say,
    start::{Spot, StartApp, StartLayout},
};
use dock_render::{SpriteKey, Sprites};
use dock_system::{
    actions::{let_others_front, open_as_admin, run, show_in_folder},
    com::aside,
    everything::{self, Alone, Got, Hit},
    file_search::{Answer, FileSearch, Look},
    files::{recycle, rename},
    icons::{Icon, Order},
    log,
    power::{Power, can_rest, power, user_name},
    recent::{RecentFile, recent_items},
    start_apps::{new_apps, start_apps, windows_start_layout},
};
use windows::core::Result;

use crate::{
    bubble::Key,
    content::{Content, open_or_tell},
    menus::open_file,
    news::{News, tell},
    page::{Does, Then},
    panels::Panel,
    sources::later,
    start_page::{BOTTOM, COLUMNS, GROUP, ICON, L, STEP, TILE, TOP},
    text_field::TextField,
};

const RECENT: usize = 8;
/// An app counts as new for a week. At most so many are listed.
const NEW: Duration = Duration::from_secs(7 * 24 * 3600);
const NEWEST: usize = 4;
const FILES: usize = 12;
/// Icons on their way at the same time. The next ones are chosen by what is in sight then.
const ASKED: usize = 4;

#[derive(Clone, Debug, Default, PartialEq)]
pub enum View {
    #[default]
    Pinned,
    Group(usize),
    /// A group whose name is being changed.
    Rename(usize),
    All,
    Recent,
    Account,
    /// What can be done with an app.
    App(AppKey),
    /// What can be done with a file that was found, and its new name.
    File(Hit),
    NameFile(Hit),
}

/// What lies over the page. Nothing else acts meanwhile.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Over {
    #[default]
    Nothing,
    /// The menu of the power button.
    Powers,
    /// What Everything is good for.
    Everything,
}

/// How Enter opens what is chosen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum How {
    #[default]
    Plain,
    /// With Ctrl: shows where it is.
    Folder,
    /// With Ctrl and shift.
    Admin,
}

/// What the threads behind Start have read.
pub enum StartNews {
    Apps(Vec<StartApp>),
    /// What is pinned in the Start of Windows.
    Pinned(String),
    /// Who uses the computer, and whether it can sleep and hibernate.
    User(String, (bool, bool)),
    Recent(Vec<RecentFile>, Vec<String>),
    Files(Answer),
    /// Whether Everything is not on this computer.
    Lacks(bool),
    Got(Got),
}

#[derive(Default)]
pub struct Start {
    /// By name.
    pub apps: Vec<StartApp>,
    pub view: View,
    /// What is looked for, and the new name of a group.
    pub field: TextField,
    pub name: TextField,
    /// What Windows found for the text with the number `serial`.
    pub files: Vec<Hit>,
    /// Everything did not answer.
    pub alone: Option<Alone>,
    /// It is not on this computer.
    pub lacks: bool,
    /// It is being installed or started, or that did not work.
    pub getting: bool,
    pub failed: bool,
    /// What was looked for before a file was chosen, and what became of the file.
    asked_for: TextField,
    pub said: Option<&'static str>,
    pub run: bool,
    serial: u32,
    pub recent: Vec<RecentFile>,
    pub fresh: Vec<AppKey>,
    pub user: String,
    pub can_rest: (bool, bool),
    pub over: Over,
    /// In how many minutes the computer is to be turned off, as typed into that menu.
    pub minutes: TextField,
    /// Whether letters choose in the menu of the power button: it came from the one of Windows and X.
    pub letters: bool,
    pub icons: HashMap<AppKey, SpriteKey>,
    asked: HashMap<SpriteKey, AppKey>,
    /// The size all icons were last got ready for.
    ready: Option<u32>,
    search: Option<FileSearch>,
    /// The apps are being read.
    reading: bool,
    how: How,
}

impl Start {
    pub fn app(&self, key: &AppKey) -> Option<&StartApp> {
        self.apps.iter().find(|app| app.key == *key)
    }

    fn set_apps(&mut self, mut apps: Vec<StartApp>) {
        apps.sort_by_cached_key(|app| plain(&app.name));
        apps.dedup_by(|a, b| a.key == b.key);
        (self.apps, self.ready) = (apps, None);
    }

    pub fn is_renaming(&self) -> bool {
        matches!(self.view, View::Rename(_) | View::NameFile(_))
    }

    /// Whether what is typed is looked for, and not the name of a group.
    pub fn is_finding(&self) -> bool {
        !self.field.text().trim().is_empty() && !self.is_renaming()
    }

    /// The minutes that were typed, up to a day of them.
    pub fn minutes(&self) -> Option<u32> {
        self.minutes.text().parse().ok().filter(|minutes| (1..=24 * 60).contains(minutes))
    }

    pub fn typing(&mut self) -> &mut TextField {
        if self.is_renaming() { &mut self.name } else { &mut self.field }
    }
}

impl Start {
    /// The icon of an app, of a file that was found, or of a program that is nowhere else.
    pub fn order(&self, key: &AppKey, side: u32) -> Option<Order> {
        if let Some(app) = self.app(key) {
            return Some(order(app, side));
        }
        let shown = if let View::File(file) | View::NameFile(file) = &self.view { Some(file) } else { None };
        let file = self.files.iter().chain(shown).find(|file| key_of(file) == *key);
        let path = file.map(|file| file.path.to_string_lossy());
        let path = path.or_else(|| (is_file(key) && is_program(key.as_str())).then(|| key.as_str().into()))?;
        Some(order(&StartApp::of_file(&path), side))
    }
}

pub fn key_of(file: &Hit) -> AppKey {
    AppKey::new(None, &file.path.to_string_lossy())
}

fn tell_start(news: StartNews) {
    tell(News::Start(news));
}

fn picture_of(key: &AppKey, side: u32) -> SpriteKey {
    SpriteKey::of(&("start", key, side))
}

fn order(app: &StartApp, side: u32) -> Order {
    let open = once(app.open.clone()).chain(app.file.clone()).collect();
    Order { name: picture_of(&app.key, side).0, place: Some(app.place.clone()), open, exact: side, grows: false }
}

pub fn name_of(file: &Path) -> String {
    file.file_name().unwrap_or(file.as_os_str()).to_string_lossy().into_owned()
}

/// Whether something that is pinned in Start is a file, and not an app of Windows.
fn is_file(key: &AppKey) -> bool {
    key.as_str().get(1..3) == Some(":\\")
}

/// A path the way it is written on the disk, if it is there.
fn real_name(file: &Path) -> Option<PathBuf> {
    let real = file.canonicalize().ok()?;
    Some(real.to_str()?.trim_start_matches(r"\\?\").into())
}

pub fn is_program(file: &str) -> bool {
    file.to_lowercase().ends_with(".exe")
}

impl Content {
    /// Reads which apps there are, and the first time what is pinned in Windows.
    pub fn read_start(&mut self) {
        if replace(&mut self.start.reading, true) {
            return;
        }
        if self.start.user.is_empty() {
            aside("user", || tell_start(StartNews::User(user_name(), can_rest())));
        }
        let first = self.config.start.is_none();
        let files: Vec<AppKey> =
            self.config.start.iter().flat_map(StartLayout::all).filter(|key| is_file(key)).cloned().collect();
        aside("start apps", move || {
            let files =
                files.iter().filter_map(|file| Some(StartApp::of_file(real_name(Path::new(file.as_str()))?.to_str()?)));
            tell_start(StartNews::Apps(start_apps().into_iter().chain(files).collect()));
            match first.then(windows_start_layout) {
                Some(Ok(json)) => tell_start(StartNews::Pinned(json)),
                Some(Err(e)) => log!("start: the pins of Windows could not be read: {e}"),
                None => {}
            }
        });
    }

    /// Start is about to show.
    pub fn begin_start(&mut self) {
        let start = &mut self.start;
        (start.view, start.field, start.files, start.run, start.over) = Default::default();
        // No answer to an earlier question is of use any more.
        start.serial = start.serial.wrapping_add(1);
        self.panels.wake_caret();
        if self.start.apps.is_empty() {
            // Opened right after the dock came: do not wait for a calmer moment.
            self.read_start();
        }
        aside("recent", || {
            // The user may have got it, or got rid of it, meanwhile.
            tell_start(StartNews::Lacks(everything::alone() == Alone::Missing));
            tell_start(StartNews::Recent(recent_items(RECENT), new_apps(NEW)));
        });
    }

    /// Takes over what was read. Returns whether that shows.
    pub fn take_start(&mut self, news: StartNews) -> bool {
        let start = &mut self.start;
        let shows = match news {
            StartNews::Apps(apps) => {
                start.reading = false;
                start.set_apps(apps);
                true
            }
            StartNews::Pinned(json) => {
                self.config.start = Some(StartLayout::from_windows(&json, &start.apps));
                self.wants.save = true;
                true
            }
            StartNews::User(name, rest) => {
                (start.user, start.can_rest) = (name, rest);
                true
            }
            StartNews::Recent(files, mut fresh) => {
                fresh.dedup();
                let named = |name: &String| start.apps.iter().find(|app| app.is_app && app.name == *name);
                start.fresh = fresh.iter().filter_map(named).map(|app| app.key.clone()).take(NEWEST).collect();
                start.recent = files;
                start.view == View::Recent
            }
            StartNews::Files(answer) => {
                let new = answer.serial == start.serial;
                if new {
                    (start.files, start.alone, start.run) = (answer.files, answer.alone, answer.run);
                }
                new
            }
            StartNews::Lacks(lacks) => replace(&mut start.lacks, lacks) != lacks,
            StartNews::Got(got) => {
                start.lacks &= got != Got::Works;
                (start.getting, start.failed) = (false, got == Got::Failed);
                if got == Got::Works {
                    self.start_changed();
                }
                true
            }
        };
        self.want_start_icons();
        shows && self.is_start_open()
    }

    /// What was typed is something else now: what was found for the old text goes, and a new
    /// question is asked.
    pub fn start_changed(&mut self) {
        (self.start.over, self.start.minutes) = Default::default();
        self.panels.wake_caret();
        let options = &self.config.options;
        let everything = options[Toggle::Everything].then_some(options[Toggle::Home]);
        let (start, hidden) = (&mut self.start, &self.config.hidden);
        (start.serial, start.run) = (start.serial.wrapping_add(1), false);
        if !start.is_finding() {
            // The way back leads there.
            if !matches!(start.view, View::File(_) | View::NameFile(_)) {
                start.files.clear();
            }
            return;
        }
        if start.search.is_none() {
            let search = FileSearch::new(FILES, |answer| tell_start(StartNews::Files(answer)));
            start.search = search.inspect_err(|e| log!("start: files cannot be looked for: {e}")).ok();
        }
        start.search.iter().for_each(|search| {
            search.ask(start.serial, start.field.text(), Look { everything, hidden: hidden.clone() });
        });
    }

    /// Installs Everything, or starts it if it is there.
    pub fn get_everything(&mut self) -> Then {
        if !replace(&mut self.start.getting, true) {
            self.start.failed = false;
            // For the question Windows asks.
            let_others_front();
            aside("everything", || tell_start(StartNews::Got(everything::get())));
        }
        Then::Stay
    }

    /// Shows another page of Start.
    pub fn go(&mut self, view: View) -> Then {
        if let View::Rename(n) = view {
            let name = self.config.start.as_ref().and_then(|l| l.groups.get(n)).map_or("", |g| &g.name);
            self.start.name = TextField::marked(name);
        }
        match &view {
            View::NameFile(file) => self.start.name = TextField::marked(&name_of(&file.path)),
            View::File(_) if self.start.is_finding() => self.start.asked_for = take(&mut self.start.field),
            _ => {}
        }
        self.start.said = None;
        (self.start.view, self.start.field) = (view, TextField::default());
        self.start_changed();
        Then::Stay
    }

    /// Lays this over the page, or takes it away if it is there already.
    pub fn lay_over(&mut self, over: Over) -> Then {
        let over = if self.start.over == over { Over::Nothing } else { over };
        (self.start.over, self.start.letters, self.panels.typed) = (over, false, true);
        self.start.minutes = TextField::default();
        Then::Stay
    }

    /// The menu of the power button, from somewhere else.
    pub fn open_powers(&mut self) -> Then {
        self.panels.open = Some(Panel::Start);
        self.begin_start();
        self.lay_over(Over::Powers)
    }

    /// One step back, or out of Start.
    pub fn go_back(&mut self) -> Then {
        if self.start.over != Over::Nothing {
            return self.lay_over(Over::Nothing);
        }
        let view = match self.start.view {
            _ if !self.start.field.text().is_empty() => self.start.view.clone(),
            View::Pinned => return Then::Close,
            View::Rename(n) => View::Group(n),
            View::NameFile(ref file) => View::File(file.clone()),
            View::File(_) => {
                (self.start.view, self.start.field) = (View::Pinned, take(&mut self.start.asked_for));
                self.start_changed();
                return Then::Stay;
            }
            _ => View::Pinned,
        };
        // What the key takes away is chosen no more.
        self.panels.typed = true;
        self.go(view)
    }

    /// What Enter does with these keys held.
    pub fn enter_in_start(&mut self, ctrl: bool, shift: bool) -> Option<Does> {
        if self.start.is_renaming() {
            return Some(Rc::new(Content::finish_name));
        }
        // Whatever is chosen in the menu, a wrong number must not restart the computer.
        if !self.start.minutes.text().is_empty() {
            return Some(Rc::new(Content::set_minutes));
        }
        let does = self.panels.bubble.key(Key::Enter)?;
        let how = match (ctrl, shift) {
            (false, _) => How::Plain,
            (true, false) => How::Folder,
            (true, true) => How::Admin,
        };
        Some(Rc::new(move |content| {
            content.start.how = how;
            let then = does(content);
            content.start.how = How::Plain;
            then
        }))
    }

    /// The computer is turned off in as many minutes as were typed, whatever was set before.
    pub fn set_minutes(&mut self) -> Then {
        if let Some(minutes) = self.start.minutes() {
            self.start.minutes = TextField::default();
            let known = self.touch();
            known.off = None;
            known.put_off(Some(minutes));
        }
        Then::Stay
    }

    /// The group has the name that was typed.
    pub fn finish_name(&mut self) -> Then {
        if let View::NameFile(file) = &self.start.view {
            let (file, name) = (file.clone(), self.start.name.text().trim().to_string());
            if !name.is_empty() && name != name_of(&file.path) {
                self.change_file(&file, move |path| {
                    rename(path, &name).ok().map(|()| Some(path.with_file_name(&name)))
                });
            }
            return self.go(View::File(file));
        }
        if let (View::Rename(n), Some(layout)) = (&self.start.view, &mut self.config.start) {
            layout.rename(*n, self.start.name.text());
            (self.start.view, self.wants.save) = (View::Group(*n), true);
        }
        Then::Stay
    }

    pub fn ungroup(&mut self, group: usize) -> Then {
        self.config.start.iter_mut().for_each(|layout| layout.ungroup(group));
        self.wants.save = true;
        self.go(View::Pinned)
    }

    /// Changes a file. `how` returns what it is called afterwards, if it is still there, or
    /// nothing if that did not work.
    fn change_file(&mut self, file: &Hit, how: impl FnOnce(&Path) -> Option<Option<PathBuf>> + Send + 'static) {
        let file = file.clone();
        aside("file", move || {
            let done = how(&file.path);
            later(move |content| content.file_changed(&file, done));
        });
    }

    fn file_changed(&mut self, file: &Hit, done: Option<Option<PathBuf>>) {
        let start = &mut self.start;
        let shows = start.view == View::File(file.clone());
        match done {
            Some(Some(path)) => {
                let new = Hit { path, ..file.clone() };
                start.files.iter_mut().filter(|known| *known == file).for_each(|known| *known = new.clone());
                if shows {
                    start.view = View::File(new);
                }
            }
            Some(None) => {
                start.files.retain(|known| known != file);
                if shows {
                    self.go_back();
                }
            }
            None if shows => {
                start.said = Some(say(
                    "Windows không làm được việc này với file đó. File vẫn còn nguyên.",
                    "Windows could not do that with this file. The file is unchanged.",
                ))
            }
            None => {}
        }
        self.panels.typed = true;
    }

    /// Puts a file into the recycle bin.
    pub fn recycle_file(&mut self, file: &Hit) -> Then {
        self.change_file(file, |path| recycle(path).ok().map(|()| None));
        Then::Stay
    }

    /// Something was done with the file whose page is open, and it says so.
    pub fn says(&mut self, what: &'static str) -> Then {
        self.start.said = Some(what);
        Then::Stay
    }

    /// Pins a file in Start.
    pub fn pin_file(&mut self, file: &Path) -> Then {
        let app = StartApp::of_file(&file.to_string_lossy());
        if let Some(layout) = &mut self.config.start {
            layout.pin(&app.key);
        }
        if self.start.app(&app.key).is_none() {
            self.start.apps.push(app);
        }
        self.wants.save = true;
        self.says(say("Đã ghim vào Start.", "Pinned to Start."))
    }

    /// Pins an app in Start, or no longer.
    pub fn pin_in_start(&mut self, key: &AppKey, on: bool) -> Then {
        if let Some(layout) = &mut self.config.start {
            if on { layout.pin(key) } else { layout.unpin(key) }
        }
        self.wants.save = true;
        self.go(View::Pinned)
    }

    /// Pins an app of Start to the dock.
    pub fn pin_from_start(&mut self, key: &AppKey) -> Then {
        if let Some(app) = self.start.app(key) {
            let id = app.open.trim_start_matches("shell:AppsFolder\\").to_string();
            let exe = app.file.clone().filter(|file| is_program(file));
            self.apps.pin_new(Pin {
                name: app.name.clone(),
                app_id: Some(id),
                exe,
                open: app.open.clone(),
                icon: None,
            });
            self.wants.save = true;
        }
        Then::Stay
    }

    /// The app on the dock that is the same as this one of Start.
    pub fn on_dock(&self, app: &StartApp) -> Option<&App> {
        let same = |exe: &String| app.file.as_ref().is_some_and(|file| file.to_lowercase() == exe.to_lowercase());
        self.apps.list().iter().find(|on| on.key == app.key || on.exe.as_ref().is_some_and(same))
    }

    pub fn open_from_start(&mut self, key: &AppKey) -> Then {
        let Some(app) = self.start.app(key).cloned() else { return Then::Leave };
        let program = app.file.as_deref().filter(|file| is_program(file));
        match (self.start.how, program, &app.file) {
            (How::Admin, Some(program), _) => open_as_admin(program),
            (How::Folder, _, Some(file)) => show_in_folder(file),
            (How::Folder, _, None) => return Then::Stay,
            _ => {
                if let Some(on) = self.on_dock(&app).map(|on| on.key.clone()) {
                    self.scene.bounce(&ItemKey::App(on.clone()));
                    self.is_starting(on);
                }
                open_or_tell(&app.open, key.clone());
            }
        }
        Then::Leave
    }

    pub fn open_as_admin_from_start(&mut self, key: &AppKey) -> Then {
        self.start.how = How::Admin;
        let then = self.open_from_start(key);
        self.start.how = How::Plain;
        then
    }

    /// Opens a file that was found.
    pub fn open_found(&mut self, file: &Path) -> Then {
        if self.start.how == How::Plain {
            open_file(file)
        } else {
            show_in_folder(&file.to_string_lossy())
        }
        Then::Leave
    }

    /// Does what was typed.
    pub fn run_typed(&mut self) -> Then {
        run(self.start.field.text());
        Then::Leave
    }

    /// An icon of Start was dropped at this place on the page, which was scrolled `up`.
    pub fn drop_in_start(&mut self, app: &AppKey, at: (f32, f32), up: f32) -> Then {
        let (Some(spot), Some(layout)) = (self.spot(app, at, up), &mut self.config.start) else { return Then::Stay };
        let before = layout.clone();
        layout.put(app, &spot);
        if *layout != before {
            self.wants.save = true;
            let name = |of: &StartLayout, n: usize| of.groups.get(n).map(|group| group.name.clone());
            // The group may be gone.
            if matches!(self.start.view, View::Group(n) if name(layout, n) != name(&before, n)) {
                self.start.view = View::Pinned;
            }
        }
        Then::Stay
    }

    fn spot(&self, app: &AppKey, (x, y): (f32, f32), up: f32) -> Option<Spot> {
        let layout = self.config.start.as_ref().filter(|_| !self.start.is_finding())?;
        let inner = y + up - TOP;
        // Over which tile the pointer is, how far across it, and the place between tiles.
        let place = |top: f32, apps: &[AppKey]| {
            let row = ((inner - top) / TILE.1).max(0.0) as usize;
            let column = ((x - L) / TILE.0).clamp(0.0, COLUMNS as f32 - 0.01);
            let (over, across) = (row * COLUMNS + column as usize, column.fract());
            let place = (over + usize::from(across > 0.5)).min(apps.len());
            // Counted without the app itself.
            let before = apps.iter().take(place).any(|other| other == app);
            (over, across, place - usize::from(before))
        };
        match self.start.view {
            // Out of the group.
            View::Group(_) if !(TOP - 20.0..BOTTOM + 20.0).contains(&y) => Some(Spot::Place(0)),
            View::Group(n) => Some(Spot::Within(n, place(0.0, &layout.groups.get(n)?.apps).2)),
            View::Pinned if (TOP..BOTTOM).contains(&y) => {
                let groups = layout.groups.len().div_ceil(4) as f32 * STEP;
                if inner < groups {
                    let over = (inner / STEP) as usize * 4 + ((x - L) / GROUP).clamp(0.0, 3.0) as usize;
                    return (over < layout.groups.len()).then_some(Spot::Within(over, usize::MAX));
                }
                let (over, across, place) = place(groups, &layout.apps);
                let onto = layout.apps.get(over).filter(|other| *other != app && (0.28..0.72).contains(&across));
                Some(onto.map_or(Spot::Place(place), |other| Spot::Onto(other.clone())))
            }
            _ => None,
        }
    }

    /// Asks for the icons that are on the page now or soon. The first page has its own ready
    /// before Start is opened.
    pub fn want_start_icons(&mut self) {
        let side = (ICON * self.scale).round() as u32;
        // Not known before the first time everything got its place.
        if self.side == 0 {
            return;
        }
        let Self { start, panels, config, loader, .. } = self;
        let layout = config.start.as_ref().filter(|_| !panels.bubble.is_open());
        let pinned = layout.into_iter().flat_map(|l| l.groups.iter().flat_map(|g| &g.apps).chain(&l.apps));
        for key in panels.bubble.icons().chain(pinned) {
            if start.asked.len() >= ASKED {
                break;
            }
            let picture = picture_of(key, side);
            if start.icons.get(key) != Some(&picture)
                && !start.asked.contains_key(&picture)
                && let Some(order) = start.order(key, side)
            {
                loader.want(order);
                start.asked.insert(picture, key.clone());
            }
        }
        if !start.apps.is_empty() && start.ready.replace(side) != Some(side) {
            loader.get_ready(start.apps.iter().map(|app| order(app, side)).collect());
        }
    }

    /// An icon was loaded. Returns whether it was one for Start.
    pub fn take_start_icon(&mut self, sprites: &mut Sprites, key: SpriteKey, icon: &Option<Icon>) -> Result<bool> {
        let Some(app) = self.start.asked.remove(&key) else { return Ok(false) };
        match icon {
            Some(icon) => sprites.set_icon(key, &icon.exact, icon.large.as_ref())?,
            None => {
                let name = self.start.app(&app).map_or("", |app| &app.name);
                sprites.set_letter(key, name, (ICON * self.scale).round() as u32)?;
            }
        }
        self.panels.bubble.appear(&app);
        self.start.icons.insert(app, key);
        Ok(true)
    }

    /// The graphics device is a new one.
    pub fn forget_start_icons(&mut self) {
        take(&mut self.start.icons);
        take(&mut self.start.asked);
    }

    /// Start has gone: only the icons of its first page stay.
    pub fn rest_start(&mut self, sprites: &mut Sprites) {
        let layout = &self.config.start;
        self.start.icons.retain(|key, _| layout.as_ref().is_some_and(|layout| layout.has(key)));
        self.keep_icons(sprites);
    }
}

/// On a thread of its own: to sleep returns only once the computer is awake again.
pub fn turn_off(what: Power) -> Then {
    aside("power", move || {
        if let Err(e) = power(what) {
            log!("power: {what:?} did not work: {e}");
        }
    });
    Then::Close
}
