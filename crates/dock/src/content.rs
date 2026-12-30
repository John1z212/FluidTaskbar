//! What stands on the bar: which apps, their icons, the clock. Survives the windows and the
//! graphics device, which may be lost at any time.

use std::{
    collections::{HashMap, HashSet},
    io,
    path::PathBuf,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use dock_core::{
    WindowId,
    apps::{Action, App, AppKey, Apps, Ask, Pin, click},
    clock::{Now, date_text, time_text, until_next_minute},
    config::Config,
    geometry::{HEIGHT, Rect},
    options::{Slider, Toggle},
    row::{Fit, ItemKey, Part, row},
    signs::Sign,
    switch::Used,
    taskband::{Band, State},
    tray::{Click, Key},
    widgets::{Detail, Place, Widget},
    zones::{Block, Zones},
};
use dock_render::{Align, Look, Quad, SpriteKey, Sprites, TextBlock, TextLine};
use dock_system::{
    actions::{is_minimised, open, open_as_admin, open_with, switch_to},
    com::aside,
    home::data_dir,
    icons::{Icon, IconLoader, Order},
    music::Cover,
    pins::{can_pin, pin_dropped},
    state,
    tray::Said,
    window_list::{WindowReader, exists, front, process_of, seen_at, title, topmost},
};
use windows::{
    Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_END, VK_HOME, VK_LEFT},
    core::Result,
};

use crate::{
    badges::Badges,
    banners::Banners,
    board::Inbox,
    dye::Dye,
    grip::LetGo,
    news::{News, tell},
    page::{BRASS, DEEP, INK, LINE, SOFT},
    panels::{Panel, Panels},
    scene::{Placed, Scene, Tone},
    settings::{Settings, Tab},
    shelf::Shelf,
    sources::OWN,
    sources::later,
    start::Start,
    update::Update,
    widgets::cover_key,
};

const START_INK: [f32; 4] = [0.561, 0.878, 1.0, 1.0];
/// How far below the top of the bar the middle of the marks is.
const MARK_AT: f32 = 50.5;
/// How wide those of the windows behind are at most.
const OPEN_WIDE: f32 = 6.0;
/// How thick the bar is that shows how far an app is with something, and what it lies on.
const PROGRESS: f32 = 4.0;
const GROUND: [f32; 4] = [0.02, 0.05, 0.05, 0.72];
const FAILED: [f32; 4] = [0.95, 0.42, 0.38, 1.0];
/// The side of the mark that an app lays over its icon.
const MARK: f32 = 15.0;
/// How much room the title of a window has at most beside its icon, and how much of it stays free.
const TITLE: f32 = 112.0;
const TITLE_SPACE: f32 = 6.0;
/// How far the sheet of glass under an app with several windows reaches beyond its icon, how far
/// each of those behind it looks out, how much stays clear between them, and how round they are.
const PLATE: f32 = 4.0;
const STEP: f32 = 4.0;
const GAP: f32 = 1.2;
const RADIUS: f32 = 9.0;
/// Free space beside the clock, on both sides together.
const CLOCK_SPACE: f32 = 22.0;
/// What stands on that pill, its size each, and how wide the whole is.
type Pill = ([(SpriteKey, (f32, f32)); 2], f32);
/// How tall the pill of a newer version is, where its words begin, and what stays free beside it.
const PILL: f32 = 28.0;
const PILL_WORDS: f32 = 30.0;
const PILL_SPACE: f32 = 12.0;
/// An app that shows no window for this long after a click counts as not started.
pub const START_TIME: Duration = Duration::from_secs(10);

/// What becomes of files that are dropped on the dock.
#[derive(Clone, Debug, PartialEq)]
pub enum Leave {
    /// They are pinned from this place on.
    Pin(usize),
    /// This app opens them.
    With(AppKey),
    /// They are among the files at hand.
    Keep,
}

/// What the main loop has to do for what was chosen.
#[derive(Default)]
pub struct Wants {
    /// Draw the open panel anew.
    pub page: bool,
    /// Remember the settings and what is pinned.
    pub save: bool,
    /// Show the dock the way the settings say.
    pub look: bool,
    /// Show the taskbar of Windows for a while.
    pub peek: bool,
    pub quit: bool,
    /// Go to this window, which was clicked on the tray.
    pub window: Option<WindowId>,
    /// Draw a frame.
    pub frame: bool,
    /// Something else stands on the bar now.
    pub arrange: bool,
    /// Open the settings here, although nothing on the dock was clicked.
    pub settings: Option<Tab>,
}

pub struct Content {
    pub scene: Scene,
    pub config: Config,
    pub apps: Apps,
    reader: WindowReader,
    /// The window of another program that is in use; 0 for none.
    pub front: Option<WindowId>,
    pub used: Used,
    attention: Vec<WindowId>,
    /// What the programs told about their windows.
    pub bands: HashMap<WindowId, Band<Cover>>,
    /// Apps that were clicked and have no window yet.
    starting: HashMap<AppKey, Instant>,
    pub scale: f32,
    pub now: Now,
    clock: Option<(SpriteKey, (f32, f32))>,
    /// The sign and the words of the pill that tells of a newer version, and how wide it is.
    pill: Option<Pill>,
    /// The signs of the drawer, of the widgets and of the settings.
    buttons: Option<[(SpriteKey, (f32, f32)); 3]>,
    pub loader: IconLoader,
    /// Pictures that are on their way, and those there are none of.
    asked: HashSet<SpriteKey>,
    /// How large they are to be.
    pub side: u32,
    /// The picture each app shows.
    icons: HashMap<AppKey, SpriteKey>,
    /// Where the pointer holds what is dragged.
    dragged: Option<f32>,
    /// The titles of the windows that stand beside their icons, and how much room one has.
    titles: HashMap<WindowId, (SpriteKey, (f32, f32))>,
    title: f32,
    /// Where everything stood before something else was dragged.
    before: Option<Zones>,
    quads: Vec<Quad>,
    pub panels: Panels,
    pub start: Start,
    pub inbox: Inbox,
    pub banners: Banners,
    pub badges: Badges,
    pub update: Update,
    pub settings: Settings,
    pub shelf: Shelf,
    pub dye: Dye,
    /// Windows that are to be back, or minimised (`false`).
    pub wishes: Vec<(WindowId, bool)>,
    /// The window that comes or goes if the button that is held now makes a click.
    pub held: Option<WindowId>,
    /// What would become of the files that are over the bar.
    pub leaves: Option<Leave>,
    pub wants: Wants,
}

impl Content {
    pub fn new(config: Config, apps: Apps) -> io::Result<Self> {
        let mut content = Self {
            scene: Scene::new(1.0, config.hover, config.options[Toggle::Calm] || state::calm()),
            config,
            apps,
            reader: WindowReader::default(),
            front: None,
            used: Used::default(),
            attention: Vec::new(),
            bands: HashMap::new(),
            starting: HashMap::new(),
            scale: 1.0,
            now: state::now(),
            clock: None,
            pill: None,
            buttons: None,
            loader: IconLoader::new(|name, icon| tell(News::Icon(name, icon)))?,
            asked: HashSet::new(),
            side: 0,
            icons: HashMap::new(),
            dragged: None,
            titles: HashMap::new(),
            title: 0.0,
            before: None,
            quads: Vec::new(),
            panels: Panels::default(),
            start: Start::default(),
            inbox: Inbox::new()?,
            banners: Banners::default(),
            badges: Badges::default(),
            update: Update::default(),
            settings: Settings::default(),
            shelf: Shelf::new(),
            dye: Dye::default(),
            wishes: Vec::new(),
            held: None,
            leaves: None,
            wants: Wants::default(),
        };
        content.read_windows();
        Ok(content)
    }

    /// Reads which windows there are. Returns whether the bar holds something else now.
    pub fn read_windows(&mut self) -> bool {
        let mut windows = self.reader.list(self.config.options[Toggle::Desktops]);
        self.bands.retain(|id, _| exists(*id));
        windows.retain(|window| self.bands.get(&window.id).is_none_or(|band| band.listed));
        self.attention.retain(|id| windows.iter().any(|w| w.id == *id));
        self.front = front().or(self.front);
        self.apps.update(&windows)
    }

    /// A program told something about one of its windows. Returns whether the bar and the
    /// pictures of the windows are to be made anew.
    pub fn take_said(&mut self, id: WindowId, said: Said) -> bool {
        let app = self.item_of(id);
        let steps = |content: &Self| {
            let (along, state) = content.progress_of(app.as_ref()?)?;
            Some(((along * content.side as f32).round() as u32, state))
        };
        let was = steps(self);
        let moves = matches!(said, Said::Along(_) | Said::State(_));
        self.bands.entry(id).or_default().hear(said);
        // Many tell it a hundred times a second; it shows when it gets a pixel further.
        self.wants.frame |= was != steps(self);
        !moves
    }

    /// How far the app is with something.
    fn progress_of(&self, key: &ItemKey) -> Option<(f32, State)> {
        windows_of(&self.apps, key).iter().find_map(|id| self.bands.get(id)?.progress())
    }

    /// Another window is in use; 0 for none. Returns whether it is a new one.
    pub fn came_to_front(&mut self, id: WindowId) -> bool {
        // Windows says "none" as well while the keyboard belongs to the dock itself.
        if id != 0 || front().is_some() {
            self.front = Some(id);
            self.used.came_to_front(id);
        }
        self.attention.retain(|id| Some(*id) != self.front);
        self.is_new(id)
    }

    /// A window wants to be looked at. Returns whether it is a new one.
    pub fn wants_attention(&mut self, id: WindowId) -> bool {
        if self.config.options[Toggle::Calls] && self.front != Some(id) && !self.attention.contains(&id) {
            self.attention.push(id);
        }
        self.is_new(id)
    }

    fn is_new(&self, id: WindowId) -> bool {
        id != 0 && !self.apps.list().iter().any(|app| app.windows.contains(&id))
    }

    /// Puts the right mark under every app, or every window that stands for itself.
    pub fn set_marks(&mut self) {
        let Self { apps, starting, attention, front, scene, .. } = self;
        starting.retain(|key, at| at.elapsed() < START_TIME && apps.get(key).is_some_and(|app| app.windows.is_empty()));
        let there = |key: &&ItemKey| key.app().is_some_and(|app| apps.get(app).is_some());
        let keys: Vec<ItemKey> = scene.items().map(|item| item.key).filter(there).cloned().collect();
        for key in keys {
            let windows = windows_of(apps, &key);
            let tone = if windows.iter().any(|w| attention.contains(w)) {
                Some(Tone::Attention)
            } else if windows.iter().any(|w| Some(*w) == *front) {
                Some(Tone::Front)
            } else {
                (!windows.is_empty() || key.app().is_some_and(|app| starting.contains_key(app))).then_some(Tone::Open)
            };
            scene.set_mark(&key, tone);
            scene.set_stack(&key, windows.len());
        }
    }

    /// Does what a click on `key` stands for, `x` from its middle at 96 dpi. Returns the panel
    /// that belongs to it.
    pub fn click(&mut self, key: &ItemKey, ask: Ask, x: f32) -> Option<Panel> {
        let app = match key {
            ItemKey::Start => return Some(Panel::Start),
            ItemKey::Clock => return Some(Panel::Notes),
            ItemKey::Widget(widget) => return self.click_widget(*widget, x).then_some(Panel::Widget(*widget)),
            ItemKey::Drawer => {
                self.shelf.sorts = false;
                return Some(Panel::Drawer);
            }
            ItemKey::Store => return Some(Panel::Store),
            ItemKey::Update => return Some(Panel::Update),
            ItemKey::Settings => return Some(Panel::Settings),
            ItemKey::Tray(OWN) => return Some(Panel::Settings),
            ItemKey::Tray(small) => {
                self.shelf.click_tray(*small, if ask == Ask::New { Click::Middle } else { Click::Left });
                return None;
            }
            _ => self.clicked(key)?,
        };
        // The news about it may still be on its way.
        self.front = front().or(self.front);
        let action = click(&app, self.front, ask);
        match action {
            Action::Open => self.open_app(&app.key),
            Action::Switch(id) => {
                self.scene.bounce(key);
                self.bring(id);
            }
            Action::Latest => {
                self.scene.bounce(key);
                topmost(&app.windows).into_iter().for_each(|id| self.bring(id));
            }
            Action::OpenAsAdmin => match app.program() {
                Some(exe) => {
                    self.scene.bounce(key);
                    open_as_admin(exe);
                }
                None => self.open_app(&app.key),
            },
            Action::Minimize(id) => self.wishes.push((id, false)),
        }
        None
    }

    /// The app that `key` stands for, with only those windows it stands for.
    fn clicked(&self, key: &ItemKey) -> Option<App> {
        Some(App { windows: windows_of(&self.apps, key).to_vec(), ..self.apps.get(key.app()?)?.clone() })
    }

    /// Opens an app, or one more window of it.
    pub fn open_app(&mut self, key: &AppKey) {
        let Some(app) = self.apps.get(key) else { return };
        self.scene.bounce(&ItemKey::App(key.clone()));
        let (key, starts) = (key.clone(), app.windows.is_empty());
        open_or_tell(&app.open, key.clone());
        if starts {
            self.is_starting(key);
        }
    }

    /// An app was opened. Its mark shows until its window does.
    pub fn is_starting(&mut self, key: AppKey) {
        self.starting.insert(key, Instant::now());
        self.set_marks();
    }

    /// Shows the last window of the app on which files rest, so that they can be left there.
    pub fn show_app(&mut self, key: &ItemKey) {
        let windows = windows_of(&self.apps, key);
        if front().or(self.front).is_none_or(|front| !windows.contains(&front))
            && let Some(id) = topmost(windows)
        {
            self.bring(id);
        }
    }

    /// Brings a window to the front, out of its icon if it is minimised.
    pub fn bring(&mut self, id: WindowId) {
        if is_minimised(id) { self.wishes.push((id, true)) } else { switch_to(id) }
    }

    /// All windows on the dock.
    pub fn windows(&self) -> Vec<WindowId> {
        self.apps.list().iter().flat_map(|app| &app.windows).copied().collect()
    }

    /// The window that a click on `key` would minimise or bring back.
    pub fn would_move(&self, key: &ItemKey) -> Option<WindowId> {
        let app = self.clicked(key)?;
        match click(&app, front().or(self.front), Ask::Plain) {
            Action::Minimize(id) => Some(id),
            Action::Switch(id) => is_minimised(id).then_some(id),
            Action::Latest => topmost(&app.windows).filter(|id| is_minimised(*id)),
            _ => None,
        }
    }

    pub fn item_of(&self, window: WindowId) -> Option<ItemKey> {
        let app = self.apps.list().iter().find(|app| app.windows.contains(&window))?;
        let alone = ItemKey::Window(app.key.clone(), window);
        let stands = self.scene.items().any(|item| *item.key == alone);
        Some(if stands { alone } else { ItemKey::App(app.key.clone()) })
    }

    /// Where one gets from `from` along the dock with this key.
    pub fn next_item(&self, from: Option<&ItemKey>, key: VIRTUAL_KEY, only_apps: bool) -> Option<ItemKey> {
        let there = |key: &&ItemKey| match key {
            ItemKey::App(_) | ItemKey::Window(..) => true,
            ItemKey::Line(_) | ItemKey::Gap(_) => false,
            _ => !only_apps,
        };
        let all: Vec<_> = self.scene.items().map(|item| item.key).filter(there).collect();
        let (count, at) = (all.len(), all.iter().position(|key| Some(*key) == from));
        let next = match (key, at) {
            (VK_END, _) | (VK_LEFT, None) => count.checked_sub(1)?,
            (VK_HOME, _) | (_, None) => 0,
            (VK_LEFT, Some(at)) => (at + count - 1) % count,
            (_, Some(at)) => (at + 1) % count,
        };
        all.get(next).map(|key| (*key).clone())
    }

    /// Keeps an app on the dock, or no longer.
    pub fn pin(&mut self, key: &AppKey, on: bool) {
        if on {
            self.apps.pin(key)
        } else {
            self.apps.unpin(key)
        }
        self.wants.save = true;
    }

    /// What happens to files that are let go of over the bar at `x`. `pins`: they can all be
    /// pinned.
    pub fn leaves(&self, pins: bool, x: Option<f32>) -> Option<Leave> {
        let over = x.and_then(|x| self.scene.under(x));
        if let Some(app) = over.filter(|_| !pins).and_then(ItemKey::app)
            // Neither a folder nor a page of the net opens files.
            && self.apps.get(app).is_some_and(|app| app.app_id.is_some() || app.exe.is_some())
        {
            return Some(Leave::With(app.clone()));
        }
        if let Some(x) = x.filter(|_| pins && over.is_some_and(|key| *key == ItemKey::Start || key.app().is_some())) {
            let middle = |app: &App| self.scene.middle_of(&ItemKey::App(app.key.clone()));
            let left = |app: &&App| middle(app).is_some_and(|middle| middle * self.scale < x);
            return Some(Leave::Pin(self.apps.list().iter().filter(left).count()));
        }
        (self.config.widgets.place(Widget::Files) != Place::Off).then_some(Leave::Keep)
    }

    /// Files were let go of. Returns whether they are kept, for that to be shown.
    pub fn leave_files(&mut self, files: Vec<PathBuf>, x: Option<f32>) -> bool {
        match self.leaves(files.iter().all(|file| can_pin(file)), x) {
            Some(Leave::Keep) => {
                self.add_files(files);
                return true;
            }
            Some(Leave::With(key)) => {
                if let Some(app) = self.apps.get(&key) {
                    open_with(&app.open, app.app_id.as_deref(), files, or_tell(key));
                }
            }
            Some(Leave::Pin(place)) => self.pin_files(files, place),
            None => {}
        }
        false
    }

    /// Pins files from this place on. It takes a while to read a shortcut.
    pub fn pin_files(&mut self, files: Vec<PathBuf>, place: usize) {
        aside("pin", move || {
            let Ok(folder) = data_dir().map(|dir| dir.join("pins")) else { return };
            let pins: Vec<Pin> = files.iter().filter_map(|file| pin_dropped(file, &folder)).collect();
            later(move |content| content.pin_at(pins, place));
        });
    }

    fn pin_at(&mut self, pins: Vec<Pin>, mut place: usize) {
        for pin in pins {
            let key = self.apps.pin_new(pin);
            self.apps.move_to(&key, place);
            place = self.apps.list().iter().position(|app| app.key == key).map_or(place, |at| at + 1);
        }
        self.wants.save = true;
    }

    pub fn failed(&mut self, app: &AppKey) {
        self.starting.remove(app);
        self.set_marks();
    }

    /// The icon of an app follows the pointer. Returns whether that shows.
    pub fn drag_app(&mut self, key: &ItemKey, x: f32) -> bool {
        let new = self.dragged.replace(x) != Some(x);
        if new {
            self.scene.drag(key, x);
        }
        new
    }

    /// The small icon of a program was let go at `x`, among the others.
    fn move_small(&mut self, key: Key, x: f32) {
        let others = self.shelf.small.iter().filter(|(other, ..)| *other != key);
        let left = others.filter(|(other, ..)| {
            self.scene.middle_of(&ItemKey::Tray(*other)).is_some_and(|middle| middle * self.scale < x)
        });
        let known = &self.shelf.known;
        let left: Vec<&String> = left.filter_map(|(other, ..)| Some(&known.small(*other)?.program)).collect();
        let Some(small) = known.small(key) else { return };
        let mut kept: Vec<String> = known.kept.iter().filter(|name| **name != small.program).cloned().collect();
        let at = kept.iter().rposition(|name| left.contains(&name)).map_or(0, |last| last + 1);
        kept.insert(at, small.program.clone());
        self.wants.save |= kept != self.config.widgets.tray;
        self.config.widgets.tray = kept;
    }

    /// Anything but a single icon follows the pointer. Returns whether that shows, and whether
    /// something stands in another place now.
    pub fn drag_block(&mut self, key: &ItemKey, x: f32) -> (bool, bool) {
        if self.dragged.replace(x) == Some(x) {
            return (false, false);
        }
        self.scene.hold(key, x);
        let Some(block) = block_of(key) else { return (true, false) };
        let (zone, widgets) = (self.scene.zone_at(x), &self.config.widgets);
        let zones = self.config.zones.all(widgets);
        let others: Vec<Block> = zones[zone].iter().copied().filter(|other| *other != block).collect();
        // One that does not show has no place of its own.
        let before = |other: &Block| self.middle(*other).is_some_and(|middle| middle * self.scale < x);
        let place = (zone, others.iter().rposition(before).map_or(0, |last| last + 1));
        let moved = self.config.zones.find(widgets, block) != Some(place);
        if moved {
            self.before.get_or_insert(self.config.zones.clone());
            self.config.zones.put(widgets, block, place.0, place.1);
        }
        (true, moved)
    }

    /// Where a block stands at rest, from the middle of the bar at 96 dpi.
    fn middle(&self, block: Block) -> Option<f32> {
        let apps = || self.scene.items().map(|item| item.key).filter(|key| key.app().is_some());
        match block {
            Block::Start => self.scene.middle_of(&ItemKey::Start),
            Block::Apps => Some((self.scene.middle_of(apps().next()?)? + self.scene.middle_of(apps().last()?)?) / 2.0),
            Block::Widget(widget) => self.scene.middle_of(&ItemKey::Widget(widget)),
            Block::Drawer => self.scene.middle_of(&ItemKey::Drawer),
            Block::Store => self.scene.middle_of(&ItemKey::Store),
            Block::Settings => self.scene.middle_of(&ItemKey::Settings),
            Block::Clock => self.scene.middle_of(&ItemKey::Clock),
        }
    }

    /// Lets go of what is dragged. Returns whether something stands in another place now.
    pub fn drop_app(&mut self, key: &ItemKey, how: LetGo) -> bool {
        self.scene.release();
        if let Some(before) = self.before.take() {
            self.dragged = None;
            let stays = how == LetGo::Drop && before != self.config.zones;
            if !stays {
                self.config.zones = before;
            }
            return stays;
        }
        if let ItemKey::Tray(small) = key {
            let x = self.dragged.take().unwrap_or(0.0);
            match how {
                LetGo::Off => _ = self.keep_small(*small, false),
                LetGo::Drop => self.move_small(*small, x),
                _ => {}
            }
            return false;
        }
        let (Some(_), Some(app), LetGo::Drop) = (self.dragged.take(), key.app(), how) else { return false };
        // An app may have several windows there.
        let before = self.scene.items().map(|item| item.key).take_while(|before| *before != key);
        let before = before.filter_map(ItemKey::app).filter(|other| *other != app && self.apps.get(other).is_some());
        let place = before.collect::<HashSet<_>>().len();
        let was = self.apps.list().iter().position(|known| known.key == *app);
        self.apps.move_to(app, place);
        was != Some(place)
    }

    /// Where the windows are seen now, or `only` those of one process, `but` for one.
    pub fn windows_seen(&self, only: Option<u32>, but: Option<WindowId>) -> Vec<Rect> {
        let all = self.apps.list().iter().flat_map(|app| &app.windows).filter(|id| Some(**id) != but);
        all.filter(|id| only.is_none_or(|pid| process_of(**id) == pid)).filter_map(|id| seen_at(*id)).collect()
    }

    /// The picture of an app, on the dock or in Start.
    pub fn icon_of(&self, app: &AppKey) -> Option<SpriteKey> {
        self.start.icons.get(app).or(self.icons.get(app)).copied()
    }

    /// The colour of a caret, and whether it shows.
    pub fn caret(&self) -> ([f32; 4], bool) {
        (self.config.options.skin.accent.rgba(), self.panels.caret)
    }

    /// The graphics device is a new one: every picture has to be made again.
    pub fn forget_pictures(&mut self) {
        self.asked.clear();
        self.icons.clear();
        self.forget_start_icons();
        self.shelf.forget();
        self.badges = Badges::default();
        self.panels.forget();
    }

    /// Reads the clock. Returns whether it says something else.
    pub fn tick(&mut self) -> bool {
        let was = self.clock_text();
        self.now = state::now();
        was != self.clock_text()
    }

    /// How long the clock stays right. Nobody sees the seconds while `away`.
    pub fn next_tick(&self, away: bool) -> Duration {
        // A little late rather than a little early, or it would have to wait twice.
        if self.config.widgets.shows(Detail::Seconds) && !away {
            let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
            return Duration::from_millis(1015 - u64::from(since.subsec_millis()));
        }
        until_next_minute(&self.now) + Duration::from_millis(50)
    }

    fn clock_text(&self) -> TextBlock {
        let widgets = &self.config.widgets;
        let time = time_text(&self.now, widgets.shows(Detail::TwelveHours), widgets.shows(Detail::Seconds));
        let line = |text, size, weight, colour| TextLine { text, size, weight, colour, symbol: false };
        let lines = vec![line(time, 13.0, 600, INK), line(date_text(&self.now), 12.0, 400, SOFT)];
        TextBlock { lines, align: Align::Right, ..Default::default() }
    }

    /// Gives everything its place on a monitor of this size in pixels. Returns the width of
    /// the bar at 96 dpi.
    pub fn arrange(&mut self, sprites: &mut Sprites, monitor: (u32, u32), scale: f32) -> Result<f32> {
        let options = &self.config.options;
        if scale != self.scale {
            (self.scale, self.scene.scale, self.badges) = (scale, scale, Badges::default());
            self.shelf.scale = scale;
            self.shelf.read_tray();
        }
        self.scene.calm = options[Toggle::Calm] || state::calm();
        self.scene.set_options(options);
        let (wide, tall) = (monitor.0 as f32 / scale, monitor.1 as f32 / scale);
        let room = (wide, tall - options[Slider::Edge]);
        self.panels.set_look(room, scale, self.scene.calm, options.damping());
        let clock = sprites.text(&self.clock_text(), scale)?;
        self.clock = Some(clock);
        let sign = |sign: char, size| {
            let line = TextLine { text: sign.into(), size, weight: 400, colour: INK, symbol: true };
            TextBlock { lines: vec![line], align: Align::Middle, ..Default::default() }
        };
        let tiles = TextBlock { sign: Some((Sign::Tiles, INK)), ..Default::default() };
        let [arrow, tiles, gear] = [sign('\u{E70E}', 13.0), tiles, sign('\u{E713}', 16.0)];
        self.buttons = Some([sprites.text(&arrow, scale)?, sprites.text(&tiles, scale)?, sprites.text(&gear, scale)?]);
        // While it fades away it still says what it said.
        let new = self.update_words();
        if let Some(words) = &new {
            let ink = |text: String, size, weight, symbol| TextBlock {
                lines: vec![TextLine { text, size, weight, colour: DEEP, symbol }],
                ..Default::default()
            };
            let sign = sprites.text(&ink('\u{E896}'.into(), 13.0, 400, true), scale)?;
            let words = sprites.text(&ink(words.clone(), 13.0, 600, false), scale)?;
            self.pill = Some(([sign, words], PILL_WORDS + (words.1.0 / scale).ceil() + 13.0));
        }
        let pill = new.and(self.pill).map(|(_, wide)| Part::Update(wide + PILL_SPACE));
        let widgets = self.dress_widgets(sprites);
        let options = &self.config.options;
        let apps: Vec<AppKey> = self.apps.list().iter().map(|app| app.key.clone()).collect();
        let most = wide - 2.0 * options.stand().1;
        let fit = Fit {
            icon: options[Slider::Icon],
            room: options[Slider::Room],
            most,
            wide: options[Toggle::Wide],
            split: options[Toggle::Split],
        };
        let time = Part::Clock((clock.1.0 / scale).ceil() + CLOCK_SPACE);
        let zones = self.config.zones.all(&self.config.widgets).map(|zone| {
            let part = |block| {
                Some(match block {
                    Block::Start => Part::Start,
                    Block::Apps => Part::Apps,
                    Block::Drawer => Part::Drawer,
                    Block::Store => Part::Store,
                    Block::Settings => Part::Settings,
                    Block::Clock => time,
                    Block::Widget(own) => {
                        let (_, wide) = widgets.iter().find(|(widget, _)| *widget == own)?;
                        Part::Widget(own, *wide)
                    }
                })
            };
            let mut parts: Vec<Part> = Vec::new();
            for block in zone {
                // Those that always show stand before the button for the others.
                if block == Block::Drawer {
                    parts.extend(self.shelf.small.iter().map(|(key, ..)| Part::Tray(*key)));
                }
                if block == Block::Clock {
                    parts.extend(pill);
                }
                if block != Block::Apps || !options[Toggle::Titles] {
                    parts.extend(part(block));
                    continue;
                }
                for (n, app) in self.apps.list().iter().enumerate() {
                    parts.extend(app.windows.is_empty().then_some(Part::App(n)));
                    parts.extend(app.windows.iter().map(|id| Part::Window(n, *id, TITLE)));
                }
            }
            parts
        });
        let row = row(zones.each_ref().map(|zone| &zone[..]), &apps, fit);
        self.scene.set_row(&row);
        self.title = row.title;
        self.titles.clear();
        for cell in row.cells.iter().filter(|_| row.title > 0.0) {
            if let ItemKey::Window(_, id) = cell.key {
                let line = TextLine { text: title(id), size: 12.0, weight: 400, colour: INK, symbol: false };
                let widest = Some(row.title - TITLE_SPACE);
                let block = TextBlock { lines: vec![line], align: Align::Left, widest, ..Default::default() };
                self.titles.insert(id, sprites.text(&block, scale)?);
            }
        }
        self.shelf.dropped = row.dropped;
        self.set_marks();
        self.side = (row.icon * scale).round() as u32;
        self.want_icons();
        self.count_notes(sprites);
        self.want_start_icons();
        Ok(row.width)
    }

    fn want_icons(&mut self) {
        let side = self.side;
        for app in self.apps.list() {
            let key = picture_of(app, side);
            if self.icons.get(&app.key) != Some(&key) && self.asked.insert(key) {
                let exe = app.exe.clone().filter(|exe| *exe != app.open);
                let open = app.icon.clone().into_iter().chain([app.open.clone()]).chain(exe).collect();
                self.loader.want(Order { name: key.0, place: None, open, exact: side, grows: true });
            }
        }
    }

    /// An icon was loaded. Returns whether it shows.
    pub fn take_icon(&mut self, sprites: &mut Sprites, name: u64, icon: Option<Icon>) -> Result<bool> {
        let (key, side) = (SpriteKey(name), self.side);
        if self.take_start_icon(sprites, key, &icon)? {
            self.want_start_icons();
            return Ok(true);
        }
        let known = self.asked.remove(&key);
        let app = self.apps.list().iter().find(|app| known && picture_of(app, side) == key);
        let Some(app) = app else { return Ok(false) };
        match icon {
            Some(icon) => sprites.set_icon(key, &icon.exact, icon.large.as_ref())?,
            None => sprites.set_letter(key, &app.name, side)?,
        }
        self.icons.insert(app.key.clone(), key);
        let (icons, apps) = (&mut self.icons, &self.apps);
        icons.retain(|app, _| apps.get(app).is_some());
        self.keep_icons(sprites);
        Ok(true)
    }

    /// Lets go of the pictures that belong to nothing any more.
    pub fn keep_icons(&self, sprites: &mut Sprites) {
        let all = || self.icons.values().chain(self.start.icons.values()).chain(self.shelf.pictures());
        sprites.keep_icons(|key| all().any(|known| *known == key));
    }

    /// Everything that stands on the glass. `middle` and `top` are the bar's place at rest, in
    /// pixels.
    pub fn quads(&mut self, middle: f32, top: f32) -> &[Quad] {
        let mut quads = std::mem::take(&mut self.quads);
        quads.clear();
        let top = top + self.scene.bar()[1];
        for item in self.scene.items() {
            self.put(&mut quads, &item, middle + item.x, top);
        }
        self.put_panels(&mut quads, middle, top - self.scene.bar()[1]);
        self.quads = quads;
        &self.quads
    }

    /// What `quads` returned the last time.
    pub fn shown(&self) -> &[Quad] {
        &self.quads
    }

    fn put(&self, quads: &mut Vec<Quad>, item: &Placed, x: f32, top: f32) {
        let (scale, height) = (self.scale, HEIGHT * self.scale);
        self.put_stack(quads, item, x, top);
        let mut put = |rect, alpha, look| quads.push(Quad { rect, clip: None, alpha, look });
        let centred = |side: f32| top + ((height - side) / 2.0).round();
        match item.key {
            ItemKey::Line(_) => {
                let (l, wide, tall) = ((x - scale / 2.0).round(), scale.round(), (28.0 * scale).round());
                let t = centred(tall);
                put([l, t, l + wide, t + tall], item.alpha, Look::Block { radius: 0.0, colour: LINE });
            }
            ItemKey::Clock => {
                if let Some((key, (w, h))) = self.clock {
                    let (l, t) = ((x - w / 2.0).round(), centred(h));
                    put([l, t, l + w, t + h], item.alpha, Look::Text(key));
                    // Beside the time, in the free space at the end of the bar.
                    let news = (x + w / 2.0 + 6.0 * scale, t + 9.0 * scale);
                    self.badges.put(quads, item.key, news, scale, item.alpha);
                }
            }
            ItemKey::Start => {
                // Four panes with a gap, all on whole pixels at rest.
                let (unit, icon) = (scale * item.size, self.scene.icon());
                let y = centred(icon) + icon / 2.0 + item.y;
                let look = Look::Block { radius: 1.2 * unit, colour: START_INK };
                for (dx, dy) in [(-11.0, -11.0), (1.0, -11.0), (-11.0, 1.0), (1.0, 1.0)] {
                    let (l, t) = (x + dx * unit, y + dy * unit);
                    put([l, t, l + 10.0 * unit, t + 10.0 * unit], item.alpha, look);
                }
            }
            ItemKey::App(app) | ItemKey::Window(app, _) => {
                let (mark, right) = (item.mark, x + item.room / 2.0);
                let alone = if let ItemKey::Window(_, id) = item.key { Some(id) } else { None };
                // The icon stands at the left of the title.
                let x = if alone.is_some() { x - self.title / 2.0 * scale * item.size } else { x };
                if mark.alpha > 0.0 {
                    let (half, y) = ((mark.width / 2.0, mark.tall / 2.0), top + MARK_AT * scale);
                    let look = Look::Block { radius: half.1, colour: mark.colour };
                    // One more for each window behind, all of them together in the middle.
                    let (gap, stack) = (2.5 * scale, item.stack.clamp(0.0, 2.0));
                    let more = mark.width.min(OPEN_WIDE * scale);
                    let l = x - half.0 - (more + gap) * stack / 2.0;
                    put([l, y - half.1, l + mark.width, y + half.1], mark.alpha * item.alpha, look);
                    for n in 0..stack.ceil() as u32 {
                        let l = l + mark.width + gap + n as f32 * (more + gap);
                        let alpha = (stack - n as f32).min(1.0) * mark.alpha * item.alpha;
                        put([l, y - half.1, l + more, y + half.1], alpha, look);
                    }
                }
                let icon = self.scene.icon();
                let (y, half) = (centred(icon) + icon / 2.0 + item.y, icon / 2.0 * item.size);
                if let Some(key) = self.icons.get(app) {
                    put([x - half, y - half, x + half, y + half], item.alpha, Look::Icon(*key));
                }
                if let Some((along, state)) = self.progress_of(item.key) {
                    let (tall, unit) = (PROGRESS * scale * item.size, scale * item.size);
                    let (l, r, b) = (x - half + unit, x + half - unit, y + half - unit);
                    let colour = match state {
                        State::Busy | State::Normal => self.config.options.skin.accent.rgba(),
                        State::Failed => FAILED,
                        State::Paused => BRASS,
                    };
                    let block = |colour| Look::Block { radius: tall / 2.0, colour };
                    put([l, b - tall, r, b], item.alpha, block(GROUND));
                    // Without an end it is only half as bright.
                    let bright = if state == State::Busy { 0.5 } else { 1.0 };
                    put([l, b - tall, l + ((r - l) * along).max(tall), b], item.alpha * bright, block(colour));
                }
                let mark = windows_of(&self.apps, item.key).iter().find_map(|id| self.bands.get(id)?.mark.as_ref());
                if let Some(mark) = mark {
                    let (x, y, half) = (x + half - 4.0 * scale, y + half - 4.0 * scale, MARK / 2.0 * scale * item.size);
                    put([x - half, y - half, x + half, y + half], item.alpha, Look::Icon(cover_key(mark)));
                }
                if let Some((key, (w, h))) = alone.and_then(|id| self.titles.get(id)) {
                    let (l, t) = ((x + icon / 2.0 * item.size + 7.0 * scale).round(), centred(*h));
                    let clip = Some([l, top, right.max(l), top + height]);
                    quads.push(Quad { rect: [l, t, l + w, t + h], clip, alpha: item.alpha, look: Look::Text(*key) });
                }
                let news = (x + half - 3.0 * scale, y - half + 3.0 * scale);
                self.badges.put(quads, item.key, news, scale, item.alpha);
            }
            ItemKey::Widget(widget) => self.put_widget(quads, *widget, item, x, top),
            ItemKey::Tray(small) => {
                if let Some((_, key, wide)) = self.shelf.small.iter().find(|(known, ..)| known == small) {
                    // As large as the picture is and on whole pixels at rest, or it would look soft.
                    let side = (wide * scale).round();
                    let (l, t) = ((x - side / 2.0).round(), centred(side) + item.y);
                    let more = side * (item.size - 1.0) / 2.0;
                    put([l - more, t - more, l + side + more, t + side + more], item.alpha, Look::Icon(*key));
                }
            }
            ItemKey::Drawer | ItemKey::Store | ItemKey::Settings => {
                let sign = self.buttons.map(|[arrow, tiles, gear]| match item.key {
                    ItemKey::Drawer => arrow,
                    ItemKey::Store => tiles,
                    _ => gear,
                });
                if let Some((key, (w, h))) = sign {
                    let (l, t) = ((x - w / 2.0).round(), centred(h));
                    put([l, t, l + w, t + h], item.alpha, Look::Text(key));
                }
            }
            ItemKey::Update => {
                let Some(([sign, words], wide)) = self.pill else { return };
                // The bar makes room for it, and it grows along.
                let half = (wide / 2.0 * scale).min(item.room / 2.0);
                let (l, t, tall) = ((x - half).round(), centred(PILL * scale), PILL * scale);
                let clip = Some([l, t, x + half, t + tall]);
                let colour = self.config.options.skin.accent.rgba();
                let ground = Look::Block { radius: tall / 2.0, colour };
                put([l, t, x + half, t + tall], item.alpha, ground);
                for ((key, (w, h)), at) in [(sign, 10.0), (words, PILL_WORDS)] {
                    let (l, t) = ((l + at * scale).round(), centred(h));
                    quads.push(Quad { rect: [l, t, l + w, t + h], clip, alpha: item.alpha, look: Look::Text(key) });
                }
            }
            ItemKey::Gap(_) => {}
        }
    }

    /// An app with several windows lies on a sheet of glass, and those behind it look out at its
    /// upper right, as a stack of cards does.
    fn put_stack(&self, quads: &mut Vec<Quad>, item: &Placed, x: f32, top: f32) {
        let (ItemKey::App(app), true) = (item.key, item.stack > 0.0) else { return };
        let Some(&key) = self.icons.get(app) else { return };
        let (icon, unit) = (self.scene.icon(), self.scale * item.size);
        let y = top + ((HEIGHT * self.scale - icon) / 2.0).round() + icon / 2.0 + item.y;
        // Two behind it stand a little closer.
        let step = ((STEP - (item.stack - 1.0).clamp(0.0, 1.0)) * unit).round().max(2.0);
        // The stack stands in the middle of its place, and ends before the next app begins.
        let half = (icon / 2.0 * item.size + PLATE * unit).min(item.room / 2.0 - step * item.stack.min(2.0)).round();
        for (n, strong) in [(2.0, 0.75), (1.0, 1.0), (0.0, 0.8)] {
            // They slide out from under the first.
            let clear = if n == 0.0 { item.stack.min(1.0) } else { (item.stack - n + 1.0).clamp(0.0, 1.0) };
            if clear <= 0.0 {
                continue;
            }
            let by = (n - 1.0 + clear).max(0.0) * step;
            let (x, y) = (x + by, y - by);
            let under = (n > 0.0).then_some(([-step * clear, step * clear], (GAP * unit).max(1.0)));
            let look = Look::Plate { key, radius: RADIUS * unit, strong, under };
            let rect = [x - half, y - half, x + half, y + half];
            quads.push(Quad { rect, clip: None, alpha: item.alpha * clear, look });
        }
    }
}

/// Opens an app, and tells if that did not work.
pub fn open_or_tell(target: &str, key: AppKey) {
    open(target, or_tell(key));
}

fn or_tell(key: AppKey) -> impl FnOnce(bool) + Send + 'static {
    move |worked| {
        if !worked {
            tell(News::Failed(key));
        }
    }
}

/// What the user moves along the bar with this.
fn block_of(key: &ItemKey) -> Option<Block> {
    Some(match key {
        ItemKey::Start => Block::Start,
        ItemKey::App(_) | ItemKey::Window(..) => Block::Apps,
        ItemKey::Widget(widget) => Block::Widget(*widget),
        ItemKey::Drawer => Block::Drawer,
        ItemKey::Store => Block::Store,
        ItemKey::Settings => Block::Settings,
        ItemKey::Clock => Block::Clock,
        ItemKey::Tray(_) | ItemKey::Update | ItemKey::Line(_) | ItemKey::Gap(_) => return None,
    })
}

/// The windows that this on the bar stands for.
pub fn windows_of<'a>(apps: &'a Apps, key: &ItemKey) -> &'a [WindowId] {
    let windows = key.app().and_then(|app| apps.get(app)).map_or(&[][..], |app| &app.windows);
    let ItemKey::Window(_, id) = key else { return windows };
    let at = windows.iter().position(|window| window == id);
    at.map_or(&[], |at| &windows[at..=at])
}

fn picture_of(app: &App, side: u32) -> SpriteKey {
    SpriteKey::of(&(&app.key, &app.icon, side))
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock_core::apps::Window;
    use dock_system::gpu::{Device, Pixels};
    use windows::Win32::{
        Graphics::Gdi::HMONITOR,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
    };

    fn icon() -> Option<Icon> {
        Some(Icon { exact: Pixels { width: 8, height: 8, bgra: vec![255; 256] }, large: None })
    }

    /// Only these are pinned, and no windows are looked at.
    fn content(pins: usize) -> (Content, Sprites) {
        // SAFETY: COM stays for the life of this test's thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let pin = |n| Pin {
            name: format!("App {n}"),
            app_id: None,
            exe: None,
            open: format!(r"D:\none\{n}.exe"),
            icon: None,
        };
        let mut content = Content::new(Config::default(), Apps::new((0..pins).map(pin).collect())).unwrap();
        content.apps.update(&[]);
        (content, Sprites::new(&Device::for_monitor(HMONITOR::default()).unwrap()).unwrap())
    }

    fn arrange(content: &mut Content, sprites: &mut Sprites, monitor: u32) -> SpriteKey {
        content.arrange(sprites, (monitor, 1080), 1.0).unwrap();
        *content.asked.iter().next().expect("an icon was asked for")
    }

    #[test]
    fn every_window_can_have_a_place_of_its_own() {
        let (mut content, mut sprites) = content(0);
        let window = |id, exe: &str| Window { id, exe: exe.into(), ..Window::default() };
        content.apps.update(&[window(1, r"C:\a.exe"), window(2, r"C:\b.exe"), window(3, r"C:\a.exe")]);
        let keys: Vec<AppKey> = content.apps.list().iter().map(|app| app.key.clone()).collect();
        let alone = |n: usize, id| ItemKey::Window(keys[n].clone(), id);
        let shown = |content: &Content| {
            let all = content.scene.items().map(|item| item.key.clone());
            all.filter(|key| key.app().is_some()).collect::<Vec<_>>()
        };
        content.config.options[Toggle::Titles] = true;
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        assert_eq!(shown(&content), [alone(0, 1), alone(0, 3), alone(1, 2)]);
        assert_eq!(content.item_of(3), Some(alone(0, 3)));
        assert_eq!(windows_of(&content.apps, &alone(0, 3)), [3]);
        assert!(windows_of(&content.apps, &alone(0, 9)).is_empty(), "gone meanwhile");
        let app = ItemKey::App(keys[0].clone());
        assert_eq!(content.scene.middle_of(&app), content.scene.middle_of(&alone(0, 1)), "its first window");
        content.attention = vec![3];
        content.set_marks();
        let mark = |n: usize| content.scene.items().nth(n + 1).unwrap().mark.colour;
        assert_ne!(mark(0), mark(1), "only that one calls");
        // Behind the other app: its windows stay together.
        let x = content.scene.middle_of(&alone(1, 2)).unwrap() + 60.0;
        content.drag_app(&alone(0, 1), x);
        assert!(content.drop_app(&alone(0, 1), LetGo::Drop));
        assert_eq!(content.apps.list()[1].key, keys[0]);
    }

    #[test]
    fn an_icon_shows_that_comes_while_the_icons_change_their_size() {
        let (mut content, mut sprites) = content(20);
        let first = arrange(&mut content, &mut sprites, 1920);
        assert!(content.take_icon(&mut sprites, first.0, icon()).unwrap());
        content.asked.clear();
        while content.scene.step(0.007) {}
        // Less room: they shrink, one frame at a time.
        let smaller = arrange(&mut content, &mut sprites, 900);
        content.scene.step(0.007);
        assert!(content.scene.icon() > 26.0, "they are still on their way");
        assert!(content.take_icon(&mut sprites, smaller.0, icon()).unwrap());
    }

    #[test]
    fn what_is_dropped_is_pinned_opened_or_kept() {
        let (mut content, mut sprites) = content(3);
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        while content.scene.step(0.007) {}
        content.config.widgets.put(Widget::Files, Place::Off);
        let keys: Vec<AppKey> = content.apps.list().iter().map(|app| app.key.clone()).collect();
        let at = |content: &Content, n: usize| content.scene.middle_of(&ItemKey::App(keys[n].clone())).unwrap();
        let (first, second) = (at(&content, 0), at(&content, 1));
        assert_eq!(content.leaves(true, Some(second - 3.0)), Some(Leave::Pin(1)));
        assert_eq!(content.leaves(true, Some(second + 3.0)), Some(Leave::Pin(2)));
        assert_eq!(content.leaves(false, Some(first)), None, "a pin without a program opens no files");
        content.pin_at(
            vec![Pin {
                name: "Mới".into(), app_id: None, exe: Some("x.exe".into()), open: "x.exe".into(), icon: None
            }],
            1,
        );
        assert_eq!(content.apps.list()[1].name, "Mới");
        assert!(content.apps.list()[1].pinned && content.wants.save);
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        while content.scene.step(0.007) {}
        let new = content.apps.list()[1].key.clone();
        let x = content.scene.middle_of(&ItemKey::App(new.clone()));
        assert_eq!(content.leaves(false, x), Some(Leave::With(new)));
        // Elsewhere they are kept, if there is a place for them.
        assert_eq!((content.leaves(false, None), content.leaves(true, None)), (None, None));
        content.config.widgets.put(Widget::Files, Place::Drawer);
        assert_eq!(content.leaves(false, None), Some(Leave::Keep));
    }

    #[test]
    fn anything_on_the_bar_can_be_taken_to_another_place() {
        let (mut content, mut sprites) = content(3);
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        while content.scene.step(0.007) {}
        let left = |content: &Content| content.scene.bar()[0];
        let zones = |content: &Content| content.config.zones.all(&content.config.widgets);
        let usual = zones(&content);
        // Within its place nothing moves, past the end of the bar it gets a zone of its own.
        let start = content.scene.middle_of(&ItemKey::Start).unwrap();
        assert_eq!(content.drag_block(&ItemKey::Start, start + 4.0), (true, false));
        assert_eq!(content.drag_block(&ItemKey::Start, start + 4.0), (false, false));
        let out = left(&content) - 5.0;
        assert_eq!(content.drag_block(&ItemKey::Start, out), (true, true));
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        assert_eq!(content.drag_block(&ItemKey::Start, out - 1.0), (true, false), "it stays there");
        assert!(content.drop_app(&ItemKey::Start, LetGo::Drop));
        assert_eq!(zones(&content)[0], [Block::Start]);
        // All of the apps go along with one of them, over the clock.
        let app = ItemKey::App(content.apps.list()[1].key.clone());
        let end = content.scene.bar()[2] - 10.0;
        assert_eq!(content.drag_block(&app, end), (true, true));
        assert_eq!(zones(&content)[2].last(), Some(&Block::Apps));
        assert!(!content.drop_app(&app, LetGo::Back), "it was taken away from the bar");
        assert_eq!(zones(&content)[1], [Block::Apps]);
        assert_eq!(zones(&content)[2], usual[2]);
    }

    #[test]
    fn a_wide_bar_can_be_three_pieces_of_glass() {
        let (mut content, mut sprites) = content(3);
        let options = &mut content.config.options;
        (options[Toggle::Wide], options[Toggle::Split]) = (true, true);
        content.config.zones.put(&content.config.widgets, Block::Start, 0, 0);
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        while content.scene.step(0.007) {}
        let ((now, count), rest) = (content.scene.pieces(false), content.scene.pieces(true));
        assert_eq!((now, count), rest);
        assert_eq!(count, 3);
        let [first, middle, last] = now;
        assert_eq!(first, [-946.0, -946.0 + 64.0]);
        // Half a point aside: icons stand on whole ones.
        assert!((middle[0] + middle[1]).abs() < 1.0);
        assert_eq!(last[1], 946.0);
        assert!((middle[1] - middle[0] - 3.0 * 48.0 - 16.0).abs() < 1.0);
        // Without something at the left the bar begins in the middle.
        content.config.zones = Zones::default();
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        assert_eq!(content.scene.pieces(true).1, 2);
        content.config.options[Toggle::Split] = false;
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        assert_eq!(content.scene.pieces(true).1, 1);
    }

    #[test]
    fn an_app_that_was_gone_when_its_icon_came_gets_it_the_next_time() {
        let (mut content, mut sprites) = content(1);
        let key = arrange(&mut content, &mut sprites, 1920);
        let pin = content.apps.pins();
        content.apps = Apps::new(Vec::new());
        assert!(!content.take_icon(&mut sprites, key.0, icon()).unwrap());
        assert!(content.asked.is_empty(), "it is not on its way any more");
        content.apps = Apps::new(pin);
        assert_eq!(arrange(&mut content, &mut sprites, 1920), key);
        // Without a picture it gets a letter.
        assert!(content.take_icon(&mut sprites, key.0, None).unwrap() && sprites.has(key));
    }

    #[test]
    fn a_window_that_flashes_on_and_on_is_remembered_once() {
        let (mut content, _) = content(1);
        (0..100).for_each(|_| _ = content.wants_attention(7));
        assert_eq!(content.attention, [7]);
        content.config.options[Toggle::Calls] = false;
        content.wants_attention(8);
        assert_eq!(content.attention, [7], "the user does not want to hear of it");
    }

    #[test]
    fn the_mark_tells_what_an_app_does() {
        let (mut content, mut sprites) = content(2);
        content.arrange(&mut sprites, (1920, 1080), 1.0).unwrap();
        content.scene.calm = true;
        let app = content.apps.list()[0].key.clone();
        let mark = |content: &mut Content| {
            content.set_marks();
            content.scene.step(0.1);
            let mark = content.scene.items().find(|item| *item.key == ItemKey::App(app.clone())).unwrap().mark;
            (mark.alpha, mark.width)
        };
        assert_eq!(mark(&mut content).0, 0.0);
        content.starting.insert(app.clone(), Instant::now());
        assert_eq!(mark(&mut content), (1.0, 6.0), "it was clicked");
        content.failed(&app);
        assert_eq!(mark(&mut content).0, 0.0, "it could not be started");
        content.starting.insert(app.clone(), Instant::now() - START_TIME);
        assert_eq!(mark(&mut content).0, 0.0, "it never showed a window");
    }
}
