//! What the bubble shows and when, what the pointer and the keys do there, and the name over
//! an icon.

use std::{
    borrow::Cow,
    mem::take,
    rc::Rc,
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    apps::AppKey,
    geometry::HEIGHT,
    options::{Slider, Toggle},
    row::ItemKey,
    says,
    speech::say,
    spring::Spring,
    widgets::Widget,
};
use dock_render::{Align, Look, Quad, Sprites, TextBlock, TextLine};
use dock_system::{
    actions::offers,
    clipboard::clipboard_text,
    drop::carry,
    keys::KeySignal,
    recent::{JumpList, jump_list},
    thumbnails::Thumbnails,
    window_list::{double_click, front_process, title},
};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

use crate::{
    bubble::{Bubble, EDGE, GAP, Key, Picture},
    content::{Content, Leave, windows_of},
    menus::{
        WindowLook, app_menu, dock_menu, failed_menu, own_menu, small_menu, tools_menu, update_menu, widget_menu,
        window_menu, windows_page,
    },
    news::{News, tell},
    page::{Does, Face, INK, Page, Then, id},
    switcher::Tray,
    text_field::TextField,
    widgets::{Room, hint},
};

/// The pointer rests this long on an app before its windows show, and stays away this long
/// before they go.
const REST: Duration = Duration::from_millis(400);
const LEAVE: Duration = Duration::from_millis(250);
/// Before a window is looked at.
const PEEK: Duration = Duration::from_millis(500);
/// The caret goes on and off this often, for as long as `BLINKS` after a key.
const BLINK: Duration = Duration::from_millis(560);
const BLINKS: Duration = Duration::from_secs(5);
/// So often it is looked whether the menu of a program is still what the user is at, and a
/// menu has this long to come.
const GUEST: Duration = Duration::from_millis(120);
const COMES: Duration = Duration::from_millis(900);
/// A name is looked for this long after its last letter.
const TYPED: Duration = Duration::from_millis(450);
const RECENT: usize = 6;
/// Ctrl and V, as a letter.
const PASTE: u16 = 0x16;
const HIGHLIGHT: [f32; 4] = [1.0, 1.0, 1.0, 0.11];
const TIP: [f32; 4] = [0.035, 0.075, 0.075, 0.86];

#[derive(Clone, Debug, PartialEq)]
pub enum Panel {
    Windows {
        of: ItemKey,
        /// Whether it only shows while the pointer is near.
        passing: bool,
    },
    App(AppKey),
    /// What one window can do.
    Window(AppKey, WindowId),
    /// The menu of the Start button.
    Tools,
    Dock,
    /// That of the small icon of the dock.
    Own,
    /// That of a small icon whose program cannot be told of a click.
    Small(dock_core::tray::Key),
    Failed(AppKey),
    Start,
    /// The notifications and the month.
    Notes,
    /// What Windows would show on the screen.
    Banner,
    Settings,
    Widget(Widget),
    /// What the right button offers on a widget.
    Menu(Widget),
    /// What to do about a newer version of the dock.
    Update,
    /// The small icons that are not on the bar.
    Drawer,
    /// The widgets that are not.
    Store,
    /// The windows to choose from with Alt and Tab.
    Switch,
}

/// What the bubble's own window heard.
#[derive(Clone, Copy, Debug)]
pub enum PanelNews {
    /// Where the pointer is on it, in pixels.
    Pointer(Option<(f32, f32)>),
    Button {
        down: bool,
        right: bool,
    },
    /// So many notches up.
    Wheel(f32),
    /// Something else took the pointer.
    LetGo,
    Key {
        key: VIRTUAL_KEY,
        ctrl: bool,
        shift: bool,
    },
    /// A unit of a letter that was typed. `again`: its key is held down.
    Letter {
        unit: u16,
        again: bool,
    },
    /// The keyboard belongs to another window now.
    Away,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Next {
    Show,
    Leave,
    /// Look at the window whose picture is under the pointer.
    Peek,
    Blink,
    /// See whether the user went on to another program.
    Guest,
    /// Look for the city whose name was typed.
    Find,
}

/// The name of what is under the pointer.
struct Tip {
    text: Option<Picture>,
    x: Spring,
    alpha: Spring,
}

pub struct Panels {
    pub bubble: Bubble,
    pub open: Option<Panel>,
    pub tray: Option<Tray>,
    /// Half the width of the screen, and how high a bubble can be, at 96 dpi.
    side: f32,
    pub tall: f32,
    hovered: Option<ItemKey>,
    /// The window whose picture is under the pointer, and whether it has rested there.
    tile: Option<WindowId>,
    rested: bool,
    due: Option<(Instant, Next)>,
    /// What the tip says about which item.
    named: Option<(ItemKey, Option<String>)>,
    tip: Tip,
    /// What the app offers whose menu is open.
    pub recent: JumpList,
    /// The notification below which an answer is being typed.
    pub answers: Option<u64>,
    /// The user has asked once to end the app whose menu is open.
    pub asks_end: bool,
    /// Something was typed that the page does not show yet.
    pub typed: bool,
    last_key: Instant,
    /// Whether the caret shows now.
    pub caret: bool,
    /// The slider that is held was moved.
    slid: bool,
    /// The program whose small icon was clicked with the right button, once it shows something,
    /// and when that was: the panel stays with it.
    guest: Option<(u32, Instant)>,
}

impl Default for Panels {
    fn default() -> Self {
        Self {
            bubble: Bubble::default(),
            open: None,
            tray: None,
            side: 960.0,
            tall: 900.0,
            hovered: None,
            tile: None,
            rested: false,
            due: None,
            named: None,
            tip: Tip { text: None, x: Spring::new(0.0, 500.0, 40.0), alpha: Spring::new(0.0, 400.0, 40.0) },
            recent: JumpList::default(),
            answers: None,
            asks_end: false,
            typed: false,
            last_key: Instant::now(),
            caret: false,
            slid: false,
            guest: None,
        }
    }
}

impl Panels {
    /// `room` is as wide as the monitor and as high as from its top to the foot of the bar.
    pub fn set_look(&mut self, room: (f32, f32), scale: f32, calm: bool, hold: f32) {
        (self.side, self.tall) = (room.0 / 2.0, room.1 - HEIGHT - GAP - EDGE);
        self.bubble.set_look(scale, calm, hold);
    }

    /// How large a page can be, at 96 dpi.
    pub fn room(&self) -> (f32, f32) {
        ((self.side - EDGE) * 2.0, self.tall)
    }

    /// The graphics device is a new one: nothing can be shown until it is made again.
    pub fn forget(&mut self) {
        self.bubble.gone();
        (self.open, self.due, self.named, self.tip.text) = (None, None, None, None);
        self.tip.alpha.snap(0.0);
    }

    /// When `Content::panel_due` wants to be called.
    pub fn due(&self) -> Option<Instant> {
        self.due.map(|(at, _)| at)
    }

    /// Whether the open panel takes the keyboard.
    pub fn wants_keys(&self) -> bool {
        self.open.as_ref().is_some_and(|open| match open {
            Panel::Windows { passing, .. } => !passing,
            // It comes without having been asked for.
            Panel::Banner => self.answers.is_some(),
            // Alt has to come up in the window that is in use.
            Panel::Switch => false,
            _ => true,
        })
    }

    /// Whether the panel may take the keyboard and lie above all others now. While the menu of a
    /// program is open beside it, or a click has just brought its window, it may not: that would
    /// end up below.
    pub fn comes_first(&self) -> bool {
        self.guest.is_none() && !matches!(self.due, Some((_, Next::Leave)))
    }

    /// A click means something else than looking.
    pub fn stop_waiting(&mut self) {
        self.due = None;
    }

    pub fn close(&mut self) {
        (self.open, self.due, self.typed, self.guest) = (None, None, false, None);
        (self.tile, self.rested, self.answers) = (None, false, None);
        self.bubble.close();
    }

    /// The window that is to be seen on the screen now, without the others.
    pub fn peeks(&self) -> Option<WindowId> {
        self.tile.filter(|_| self.rested)
    }

    /// The menu of a program is about to open beside the panel.
    pub fn invite(&mut self) {
        self.guest = Some((0, Instant::now()));
    }

    /// A small icon was clicked: this goes once a double click would be over.
    pub fn leave_after_click(&mut self) {
        (self.guest, self.due) = (None, Some((Instant::now() + double_click(), Next::Leave)));
    }

    /// Whether the panel stays while `front` is the program with the keyboard.
    /// shortcut: the desktop is the same program as some small icons of Windows itself, so a
    /// click there leaves the panel open after the menu of one; ask for the window if it bothers.
    fn stays_with(&mut self, front: u32, now: Instant) -> bool {
        let Some((guest, since)) = &mut self.guest else { return false };
        if *guest == 0 && now - *since < COMES {
            *guest = front;
        }
        front == 0 || front == *guest
    }

    /// The caret shows, and blinks from now on.
    pub fn wake_caret(&mut self) {
        let now = Instant::now();
        (self.caret, self.last_key, self.due) = (true, now, Some((now + BLINK, Next::Blink)));
    }

    /// Moves everything on by `dt` seconds, the panels as many times as `fast` as that. Returns
    /// whether anything still moves.
    pub fn step(&mut self, dt: f32, fast: f32, calm: bool) -> bool {
        // In several steps: a spring takes no long ones.
        let steps = fast.ceil().max(1.0);
        let mut moving = false;
        (0..steps as u32).for_each(|_| moving = self.bubble.step(dt * fast / steps));
        for spring in [&mut self.tip.x, &mut self.tip.alpha] {
            if calm {
                spring.snap(spring.target);
            } else {
                moving |= spring.step(dt);
            }
        }
        moving
    }

    /// What the slider that is held asks for, if it was moved since the last time.
    pub fn slid(&mut self) -> Option<Does> {
        self.bubble.slid().filter(|_| take(&mut self.slid))
    }
}

impl Content {
    /// Shows a panel, or goes over to it from another one.
    pub fn open_panel(&mut self, panel: Panel, sprites: &mut Sprites, thumbnails: &Thumbnails) {
        if self.panels.open.as_ref() != Some(&panel) {
            self.panels.due = None;
            match &panel {
                Panel::App(key) => {
                    (self.panels.recent, self.panels.asks_end) = (JumpList::default(), false);
                    if let Some(app) = self.apps.get(key) {
                        let (id, exe, key) = (app.app_id.clone(), app.exe.clone(), key.clone());
                        jump_list(id, exe, RECENT, |list| tell(News::Recent(key, list)));
                    }
                }
                Panel::Start => self.begin_start(),
                Panel::Notes => self.begin_board(),
                Panel::Widget(widget) => self.begin_widget(*widget),
                Panel::Settings => _ = self.open_settings(),
                _ => {}
            }
        }
        self.panels.open = Some(panel);
        self.refresh_panel(sprites, thumbnails);
    }

    /// Builds the page of the open panel again, as something on it changed.
    pub fn refresh_panel(&mut self, sprites: &mut Sprites, thumbnails: &Thumbnails) {
        if self.shows_widgets() {
            self.ready_covers(sprites);
        }
        if self.panels.open == Some(Panel::Switch) {
            self.lay_tray(thumbnails);
        }
        let Some(page) = self.page(sprites, thumbnails) else {
            // Nothing is left to show.
            return if self.panels.open.is_some() {
                self.panels.close()
            };
        };
        let home = match self.panels.open {
            Some(Panel::Start) => &ItemKey::Start,
            Some(Panel::Settings) => &ItemKey::Settings,
            _ => &ItemKey::Clock,
        };
        let home = page.over.as_ref().unwrap_or(home);
        let home = self.scene.middle_of(home).unwrap_or(0.0);
        let (scale, panels) = (self.scale, &mut self.panels);
        panels.bubble.stand_on(self.scene.widest());
        panels.bubble.show(page, home, panels.side, |text| sprites.text(text, scale).ok());
        // It would stand in the way of the bubble.
        let tip = &mut panels.tip.alpha;
        (tip.target, tip.k, tip.c) = (0.0, 2500.0, 100.0);
    }

    fn page(&self, sprites: &mut Sprites, thumbnails: &Thumbnails) -> Option<Page> {
        let mut width = |text: &str, size: f32, weight: u16| {
            sprites.width(&TextLine { text: text.into(), size, weight, colour: INK, symbol: false }, self.scale)
        };
        Some(match self.panels.open.as_ref()? {
            Panel::Dock => dock_menu(),
            Panel::Own => own_menu(&self.shelf.known),
            Panel::Small(key) => small_menu(self.shelf.known.small(*key)?, self.panels.asks_end),
            Panel::Menu(widget) => widget_menu(*widget, &self.shelf.known, &self.config.widgets),
            Panel::App(key) => app_menu(self.apps.get(key)?, &self.panels.recent, self.panels.asks_end),
            Panel::Window(key, id) => {
                let app = self.apps.get(key).filter(|app| app.windows.contains(id))?;
                window_menu(app, *id, &offers(*id))
            }
            Panel::Tools => tools_menu(),
            Panel::Update => update_menu(self.new_version()?, self.can_update()),
            Panel::Failed(key) => match self.apps.get(key) {
                Some(app) => failed_menu(&app.name, ItemKey::App(key.clone()), app.pinned),
                None => failed_menu(&self.start.app(key)?.name, ItemKey::Start, false),
            },
            Panel::Windows { of, .. } => {
                let (app, windows) = (self.apps.get(of.app()?)?, windows_of(&self.apps, of));
                if windows.is_empty() {
                    return None;
                }
                let buttons = |id: &WindowId| self.bands.get(id).map_or_else(Vec::new, |band| band.buttons.clone());
                let look = |id: &_| WindowLook {
                    id: *id,
                    title: title(*id),
                    size: thumbnails.size(*id),
                    buttons: buttons(id),
                };
                windows_page(app, of.clone(), &windows.iter().map(look).collect::<Vec<_>>())
            }
            Panel::Start => self.start_page(&mut width),
            Panel::Notes => self.board(&mut width),
            Panel::Banner => self.banner_page(&mut width)?,
            Panel::Settings => self.settings_page(&mut width),
            Panel::Widget(widget) => self.widget_page(*widget, &mut width)?,
            Panel::Drawer => self.tray_page(&mut width),
            Panel::Store => self.store_page(&mut width),
            Panel::Switch => self.panels.tray.as_ref()?.page(&mut width),
        })
    }

    pub fn is_start_open(&self) -> bool {
        self.panels.open == Some(Panel::Start)
    }

    /// The bubble's window heard something. Returns what the user asked for with it.
    pub fn hear_panel(&mut self, news: PanelNews) -> Option<Does> {
        let bubble = &mut self.panels.bubble;
        if !bubble.is_open() {
            return None;
        }
        match news {
            PanelNews::Pointer(at) => {
                let shows = bubble.pointer(at);
                self.panels.slid |= shows && bubble.sliding().is_some();
                self.wants.frame |= shows;
                if let Some(tray) = &mut self.panels.tray {
                    self.panels.typed |= tray.point(|part| bubble.is_over(part));
                }
                let block = bubble.dragged_block();
                if let Some(files) = bubble.take_carried() {
                    // SAFETY: Whoever carries the files has the pointer from now on.
                    let _ = unsafe { ReleaseCapture() };
                    carry(files);
                }
                if let Some((block, at)) = block {
                    self.drag_in_order(block, at);
                }
                None
            }
            PanelNews::Button { down, right } => bubble.press(down, right),
            PanelNews::Wheel(notches) if let Some(tray) = &mut self.panels.tray => {
                if let Some(turn) = tray.wheel((notches * 120.0) as i16) {
                    tell(News::Key(KeySignal::Switch(turn)));
                }
                None
            }
            PanelNews::Wheel(notches) => {
                self.wants.frame |= bubble.wheel(notches);
                None
            }
            PanelNews::LetGo => {
                self.wants.frame = true;
                bubble.let_go()
            }
            PanelNews::Letter { again, .. } if again && self.panels.bubble.takes_letters() => None,
            PanelNews::Letter { unit, .. }
                if let Some(does) =
                    char::from_u32(unit.into()).and_then(|letter| self.panels.bubble.letter(letter)) =>
            {
                Some(does)
            }
            PanelNews::Letter { unit, .. } => {
                self.type_letter(unit);
                None
            }
            PanelNews::Key { key, ctrl, shift } => {
                self.wants.frame = true;
                self.press_key(key, ctrl, shift)
            }
            PanelNews::Away if self.panels.guest.is_some() => {
                self.panels.due = Some((Instant::now() + GUEST, Next::Guest));
                None
            }
            PanelNews::Away if self.panels.open == Some(Panel::Banner) => {
                (self.panels.answers, self.panels.due, self.panels.typed) = (None, None, true);
                None
            }
            PanelNews::Away if self.panels.wants_keys() => Some(Rc::new(|_| Then::Leave)),
            PanelNews::Away => None,
        }
    }

    /// What takes the letters now.
    fn field(&mut self) -> Option<&mut TextField> {
        match self.panels.open {
            Some(Panel::Start) => Some(self.start.typing()),
            Some(Panel::Settings) if self.finds_in_settings() => Some(&mut self.settings.field),
            Some(Panel::Notes) => Some(&mut self.shelf.field),
            Some(Panel::Banner) if self.panels.answers.is_some() => Some(&mut self.shelf.field),
            Some(Panel::Widget(widget)) if self.types_in(widget) => Some(&mut self.shelf.field),
            _ => None,
        }
    }

    fn field_changed(&mut self) {
        self.panels.typed = true;
        if self.is_start_open() {
            return self.start_changed();
        }
        self.panels.wake_caret();
        if (self.shows_widgets() || self.is_board_open()) && self.place_typed() {
            self.panels.due = Some((Instant::now() + TYPED, Next::Find));
        }
    }

    /// Takes over a letter as Windows sends it.
    fn type_letter(&mut self, unit: u16) {
        // In the menu of the power button numbers are minutes. Other letters look for something.
        let digit = (u16::from(b'0')..=u16::from(b'9')).contains(&unit);
        let minutes = &mut self.start.minutes;
        let typed = minutes.text().len();
        if self.panels.open == Some(Panel::Start)
            && self.start.over == crate::start::Over::Powers
            && (digit || typed > 0 && unit == 8)
        {
            if !digit || typed < 4 {
                minutes.unit(unit);
                self.panels.wake_caret();
                self.panels.typed = true;
            }
            return;
        }
        let Some(field) = self.field() else { return };
        let paste = || clipboard_text().unwrap_or_default();
        if if unit == PASTE { field.insert(&paste()) } else { field.unit(unit) } {
            self.field_changed();
        }
        // To mark everything changes no letter.
        self.panels.typed |= unit == 1;
    }

    pub fn press_key(&mut self, key: VIRTUAL_KEY, ctrl: bool, shift: bool) -> Option<Does> {
        let starts = self.is_start_open();
        // The arrows choose in Start until something is typed.
        let edits = !starts || self.start.is_renaming() || !self.start.field.text().is_empty();
        let (settings, finds) = (self.panels.open == Some(Panel::Settings), self.shelf.finds && self.shows_widgets());
        let (city, places) = (self.config.widgets.city.is_some(), self.has_places());
        let (cities, board) = (self.panels.open == Some(Panel::Widget(Widget::Cities)), self.is_board_open());
        let (answers, today) = (self.panels.answers.is_some(), self.shelf.known.today());
        let away = self.inbox.day != today;
        let fonts = settings && self.settings.lists;
        let in_room = self.panels.open == Some(Panel::Widget(Widget::Quick)) && self.shelf.room != Room::All;
        match (key, self.field()) {
            (VK_ESCAPE, _) if starts => return Some(Rc::new(Content::go_back)),
            (VK_ESCAPE, _) if finds && city => {
                return Some(Rc::new(|content| {
                    content.shelf.finds = false;
                    Then::Stay
                }));
            }
            (VK_ESCAPE, _) if in_room => {
                return Some(Rc::new(|content| {
                    let room = if content.shelf.picked.is_some() { content.shelf.room } else { Room::All };
                    content.enter(room)
                }));
            }
            (VK_ESCAPE, Some(field)) if settings && !field.text().is_empty() => {
                *field = TextField::default();
                self.field_changed();
            }
            (VK_ESCAPE, _) if fonts => return Some(Rc::new(|content| content.list_fonts(false))),
            (VK_ESCAPE, Some(field)) if board && !field.text().is_empty() => self.type_anew(),
            (VK_ESCAPE, _) if board && away => self.inbox.day = today,
            (VK_ESCAPE, Some(_)) if answers => {
                (self.panels.answers, self.panels.due, self.panels.typed) = (None, None, true);
            }
            (VK_ESCAPE, _) => return Some(Rc::new(|_| Then::Close)),
            (VK_RETURN, _) if starts => return self.enter_in_start(ctrl, shift),
            (VK_RETURN, Some(field)) if finds && !places => {
                if !field.text().trim().is_empty() {
                    self.shelf.find();
                    self.panels.wake_caret();
                    self.panels.typed = true;
                }
            }
            (VK_RETURN, Some(field)) if !settings && !finds && !field.text().is_empty() => {
                let chosen = if cities { self.panels.bubble.key(Key::Enter) } else { None };
                return chosen.or_else(|| Some(Rc::new(Content::add_typed)));
            }
            (VK_RETURN, _) | (VK_SPACE, None) => return self.panels.bubble.key(Key::Enter),
            (VK_DELETE, Some(field)) => {
                if field.delete() {
                    self.field_changed();
                }
            }
            (VK_LEFT | VK_RIGHT | VK_HOME | VK_END, Some(field)) if edits => {
                field.go(key);
                self.panels.wake_caret();
                self.panels.typed = true;
            }
            (VK_APPS, _) => return self.panels.bubble.menu_key(),
            _ => return self.panels.bubble.key(arrow(key, shift)?),
        }
        None
    }

    /// The pointer moved on the bar or on the bubble. Returns the panel to go over to.
    pub fn hovering(&mut self, on_bubble: bool) -> Option<Panel> {
        let over = self.scene.over().filter(|key| key.app().is_some());
        let new = over != self.panels.hovered.as_ref();
        if new {
            self.panels.hovered = over.cloned();
        }
        let previews = self.config.options[Toggle::Previews];
        let over = over.filter(|key| previews && !windows_of(&self.apps, key).is_empty());
        let now = Instant::now();
        let tile = match &self.panels.open {
            Some(Panel::Windows { of, .. }) if on_bubble && self.config.options[Toggle::Peek] => {
                let over = |window: &&WindowId| self.panels.bubble.is_over(id(("tile", **window)));
                windows_of(&self.apps, of).iter().find(over).copied()
            }
            _ => None,
        };
        let rest = REST.div_f32(self.config.options[Slider::Panels]);
        let Panels { due, tile: known, rested, open, answers, .. } = &mut self.panels;
        if *known != tile {
            // From one to the next it goes at once.
            (*known, *rested) = (tile, *rested && tile.is_some());
            *due = tile.filter(|_| !*rested).map(|_| (now + PEEK, Next::Peek));
        }
        match &*open {
            // An answer that is being written would be lost.
            None | Some(Panel::Banner) if new && answers.is_none() => *due = over.map(|_| (now + rest, Next::Show)),
            Some(Panel::Windows { of, passing: true }) => {
                if on_bubble || over == Some(of) {
                    due.take_if(|(_, next)| *next != Next::Peek);
                } else if let Some(of) = over {
                    return Some(Panel::Windows { of: of.clone(), passing: true });
                } else if due.is_none() {
                    *due = Some((now + LEAVE, Next::Leave));
                }
            }
            _ => {}
        }
        None
    }

    /// The pointer has rested or been away for long enough, or the caret is to blink. Returns
    /// the panel to open, or to show again.
    pub fn panel_due(&mut self, now: Instant) -> Option<Panel> {
        let panels = &mut self.panels;
        let (_, next) = panels.due.take_if(|(at, _)| *at <= now)?;
        match next {
            Next::Show => panels.hovered.clone().map(|of| Panel::Windows { of, passing: true }),
            Next::Peek => {
                panels.rested = true;
                None
            }
            Next::Leave => {
                panels.close();
                None
            }
            Next::Guest => {
                let front = front_process();
                if front == std::process::id() {
                    // The panel has the keyboard again, and hears when it goes.
                    panels.guest = None;
                } else if panels.stays_with(front, now) {
                    panels.due = Some((now + GUEST, Next::Guest));
                } else {
                    panels.close();
                }
                None
            }
            Next::Find => {
                self.shelf.find();
                self.panels.due = Some((now + BLINK, Next::Blink));
                self.panels.open.clone()
            }
            Next::Blink => {
                // Later it stays, so that the dock can rest.
                let rests = now - panels.last_key > BLINKS;
                panels.caret = rests || !panels.caret;
                panels.due = (!rests).then_some((now + BLINK, Next::Blink));
                panels.open.clone()
            }
        }
    }

    /// Names what is under the pointer, unless a panel is open. Returns whether that shows.
    pub fn name_item(&mut self, sprites: &mut Sprites) -> bool {
        let shows = self.config.options[Toggle::Names] && !self.panels.bubble.is_open();
        let over = self.scene.over().filter(|_| shows);
        let name: Option<Cow<str>> = match over {
            Some(_) if let Some(leaves) = &self.leaves => Some(match leaves {
                Leave::Pin(_) => say("Ghim vào dock", "Pin to dock").into(),
                Leave::With(app) => {
                    says!("Mở bằng {}", "Open with {}", self.apps.get(app).map_or("", |app| &app.name)).into()
                }
                Leave::Keep => say("Để vào File tạm", "Put on the file shelf").into(),
            }),
            Some(ItemKey::App(key)) => self.apps.get(key).map(|app| (&*app.name).into()),
            Some(ItemKey::Window(_, id)) => Some(title(*id).into()),
            Some(ItemKey::Start) => Some("Start".into()),
            Some(ItemKey::Widget(widget)) => Some(hint(*widget, &self.config.widgets, &self.shelf.known).into()),
            Some(ItemKey::Drawer) => Some(say("Khay hệ thống", "System tray").into()),
            Some(ItemKey::Update) => Some(say("Có bản mới của dock", "A new version of the dock").into()),
            Some(ItemKey::Store) => Some(say("Kho tiện ích", "Widgets").into()),
            Some(ItemKey::Settings) => Some(say("Cài đặt", "Settings").into()),
            Some(ItemKey::Tray(key)) => self.shelf.known.small(*key).map(|small| {
                let (name, says) = small.says();
                [name, says].join("   ").trim_end().to_string().into()
            }),
            _ => None,
        };
        let known = self.panels.named.as_ref().map(|(key, name)| (key, name.as_deref()));
        if known == over.map(|key| (key, name.as_deref())) {
            return false;
        }
        let middle = over.and_then(|key| self.scene.middle_of(key)).unwrap_or(0.0);
        let name = name.map(Cow::into_owned);
        self.panels.named = over.cloned().map(|key| (key, name.clone()));
        let tip = &mut self.panels.tip;
        let Some(text) = name else {
            tip.alpha.target = 0.0;
            return true;
        };
        let lines = vec![TextLine { text, size: 12.0, weight: 400, colour: INK, symbol: false }];
        let block = TextBlock { lines, align: Align::Middle, widest: Some(260.0), ..Default::default() };
        tip.text = sprites.text(&block, self.scale).ok();
        if tip.alpha.x < 0.05 {
            tip.x.snap(middle);
        }
        (tip.x.target, tip.alpha.target, tip.alpha.k, tip.alpha.c) = (middle, 1.0, 400.0, 40.0);
        true
    }

    /// Draws texts of the open page that are missing, until `end`. Returns whether any are left.
    pub fn fill_panel(&mut self, sprites: &mut Sprites, end: Instant) -> bool {
        let scale = self.scale;
        self.panels.bubble.fill(|| Instant::now() < end, |text| sprites.text(text, scale).ok())
    }

    /// Marks every text of the open page as still needed.
    pub fn keep_texts(&self, sprites: &mut Sprites) {
        self.panels.bubble.texts().for_each(|text| drop(sprites.text(text, self.scale)));
    }

    /// The name and the bubble, over everything on the bar. `middle` and `top` are the bar's
    /// place at rest, in pixels.
    pub fn put_panels(&self, quads: &mut Vec<Quad>, middle: f32, top: f32) {
        self.put_tip(quads, middle, top);
        let (bubble, scale) = (&self.panels.bubble, self.scale);
        let place = |[l, t, r, b]: [f32; 4]| [l + middle, t + top, r + middle, b + top];
        // On the tray it is a drop of glass, see `Bar::draw`.
        let mut highlight = bubble.highlight().filter(|_| bubble.grown().is_none()).map(|(rect, clip, alpha)| {
            let look = Look::Block { radius: bubble.roundness() * scale, colour: HIGHLIGHT };
            Quad { rect: place(rect), clip: Some(place(clip)), alpha, look }
        });
        if bubble.lid().is_none() {
            quads.extend(highlight.take());
        }
        for shown in bubble.parts() {
            let (look, rect) = match &shown.part.face {
                Face::Icon(key) => match self.icon_of(key) {
                    Some(icon) => (Look::Icon(icon), shown.rect),
                    None => continue,
                },
                _ => match look(&shown.part.face, shown.picture, shown.rect, scale, !bubble.is_moving()) {
                    Some(seen) => seen,
                    None => continue,
                },
            };
            quads.push(Quad { rect: place(rect), clip: Some(place(shown.clip)), alpha: shown.alpha, look });
            if bubble.lid() == Some(shown.part.id) {
                quads.extend(highlight.take());
            }
            let ([l, _, r, _], [_, t, right, _]) = (shown.rect, place(shown.rect));
            // Not on the small ones inside a group.
            if let Face::Icon(app) = &shown.part.face
                && r - l > 36.0 * scale
                && self.icon_of(app).is_some()
            {
                let (from, corner) = (quads.len(), (right - 3.0 * scale, t + 3.0 * scale));
                self.badges.put(quads, &ItemKey::App(app.clone()), corner, scale, shown.alpha);
                quads[from..].iter_mut().for_each(|quad| quad.clip = Some(place(shown.clip)));
            }
        }
    }

    fn put_tip(&self, quads: &mut Vec<Quad>, middle: f32, top: f32) {
        let (tip, scale) = (&self.panels.tip, self.scale);
        let alpha = tip.alpha.x.clamp(0.0, 1.0);
        let Some((key, (w, h))) = tip.text.filter(|_| alpha > 0.0) else { return };
        // Its middle is this far above the middle of the bar.
        let up = HEIGHT / 2.0 + self.scene.room_above() + 23.0 - (1.0 - alpha) * 6.0;
        let (x, y) = (middle + tip.x.x * scale, top + (HEIGHT / 2.0 - up) * scale);
        let (l, t) = ((x - w / 2.0).round(), (y - h / 2.0).round());
        let (px, py) = (9.0 * scale, 5.0 * scale);
        let look = Look::Block { radius: 8.0 * scale, colour: TIP };
        quads.push(Quad { rect: [l - px, t - py, l + w + px, t + h + py], clip: None, alpha, look });
        quads.push(Quad { rect: [l, t, l + w, t + h], clip: None, alpha, look: Look::Text(key) });
    }
}

/// The way a key goes from one part to the next.
pub fn arrow(key: VIRTUAL_KEY, shift: bool) -> Option<Key> {
    Some(match key {
        VK_TAB if shift => Key::Up,
        VK_UP => Key::Up,
        VK_DOWN | VK_TAB => Key::Down,
        VK_LEFT => Key::Left,
        VK_RIGHT => Key::Right,
        _ => return None,
    })
}

/// What a part looks like, and where. `round`: on whole pixels.
pub fn look(
    face: &Face,
    picture: Option<Picture>,
    rect: [f32; 4],
    scale: f32,
    round: bool,
) -> Option<(Look, [f32; 4])> {
    let [l, t, r, b] = rect;
    let look = match face {
        Face::Area | Face::Window(_) | Face::Sample(_) | Face::Icon(_) => return None,
        Face::Block { radius, colour } => Look::Block { radius: radius * scale, colour: *colour },
        Face::Drop { radius, colour } => Look::Drop { radius: radius * scale, colour: *colour },
        Face::Cover { key, radius } => Look::Cover { key: *key, radius: radius * scale },
        Face::Picture(key) => Look::Icon(*key),
        Face::Vial { level, colour } => Look::Vial { level: *level, colour: *colour },
        Face::Ring { level, colour, thick } => Look::Ring { level: *level, colour: *colour, thick: thick * scale },
        Face::Field { radius, hue } => Look::Field { radius: radius * scale, hue: *hue },
        Face::Hues { radius } => Look::Hues { radius: radius * scale },
        Face::Text(text) => {
            let (key, (w, h)) = picture?;
            let l = match text.align {
                Align::Left => l,
                Align::Middle => (l + r - w) / 2.0,
                Align::Right => r - w,
            };
            let t = (t + b - h) / 2.0;
            let (l, t) = if round { (l.round(), t.round()) } else { (l, t) };
            return Some((Look::Text(key), [l, t, l + w, t + h]));
        }
    };
    if round && matches!(face, Face::Picture(_)) {
        // As large as it is, or it would look soft.
        let (l, t) = (l.round(), t.round());
        return Some((look, [l, t, l + (rect[2] - rect[0]).round(), t + (rect[3] - rect[1]).round()]));
    }
    Some((look, rect))
}

#[cfg(test)]
pub mod tests {
    use dock_core::{
        apps::{Apps, Window},
        clock::{day_at, hour_text, time_text},
        config::Config,
        options::Font,
        row::{Fit, Part as RowPart, row},
        start::{StartApp, StartLayout},
        taskband::buttons,
        tray::{Entry, Key},
        widgets::Place,
        wifi::{Lock, Network},
        zones::Block,
    };
    use dock_render::Family;
    use dock_system::{
        everything::{Alone, Got, Hit},
        gpu::{Device, Pixels},
        links::Link,
        music::Cover,
        power::Mode,
        recent::Task,
        tray::Said,
    };
    use std::{path::Path, sync::Arc};
    use windows::Win32::{
        Graphics::Gdi::HMONITOR,
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::{SC_CLOSE, SC_MINIMIZE, SC_RESTORE},
    };

    use super::*;
    use crate::{
        grip::LetGo,
        page::{Face, Grip, Page, Part, PartId, id},
        settings::Tab,
        sources::OWN,
        start::{Over, StartNews, View},
        widgets::Small,
    };

    pub fn content() -> (Content, Vec<AppKey>) {
        let window = |id: isize, exe: &str| Window { id, exe: exe.into(), name: exe.into(), ..Window::default() };
        // SAFETY: COM stays for the life of this test's thread.
        unsafe { _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut content = Content::new(Config::default(), Apps::new(Vec::new())).unwrap();
        content.apps.update(&[window(1, r"C:\a.exe"), window(2, r"C:\b.exe")]);
        let keys = content.apps.list().iter().map(|app| app.key.clone()).collect();
        (content, keys)
    }

    fn press(content: &mut Content, key: VIRTUAL_KEY) -> Option<Then> {
        let does = content.press_key(key, false, false);
        does.map(|does| does(content))
    }

    pub fn write(content: &mut Content, text: &str) {
        text.encode_utf16().for_each(|unit| content.type_letter(unit));
    }

    /// Presses what a page of a widget has under this name.
    fn click(content: &mut Content, name: PartId) -> Option<Then> {
        let page = content.widget_page(Widget::Quick, &mut |text, _, _| text.len() as f32)?;
        let does = page.parts.into_iter().find(|part| part.id == name)?.click?;
        Some(does(content))
    }

    #[test]
    fn a_network_is_joined_with_the_password_that_was_typed_and_never_shows_it() {
        let (mut content, _) = content();
        let network = |name: &str, lock, known: bool| Network {
            name: name.into(),
            id: name.into(),
            bars: 3,
            lock,
            cipher: 4,
            on: false,
            known: known.then(|| name.into()),
            auto: true,
        };
        content.open_widget(Widget::Quick);
        content.enter(Room::Wifi);
        content.shelf.known.links.wifi = Some(true);
        let list = vec![network("known", Lock::Wpa2, true), network("new", Lock::Wpa2, false)];
        content.shelf.known.around.list = list;
        let row = |name: &str| id(("widget page", (id(("network", Vec::from(name))), "row")));
        // One that Windows knows needs no password.
        assert_eq!(click(&mut content, row("known")), Some(Then::Stay));
        assert_eq!(content.shelf.known.around.joining, Some("known".into()));
        assert!(content.field().is_none());
        click(&mut content, row("new"));
        write(&mut content, "short");
        assert_eq!(press(&mut content, VK_RETURN), Some(Then::Stay));
        assert!(content.shelf.wrong && content.shelf.known.around.joining == Some("known".into()));
        write(&mut content, "er than this");
        let page = content.widget_page(Widget::Quick, &mut |text, _, _| text.len() as f32).unwrap();
        let shows = |page: &Page, what: &str| {
            page.parts.iter().any(|part| matches!(&part.face, Face::Text(text) if format!("{text:?}").contains(what)))
        };
        assert!(shows(&page, "•••••") && !shows(&page, "short"));
        // Windows is to join it by itself, unless it is told not to.
        assert!(content.shelf.auto && click(&mut content, id(("widget page", ("by itself", "row")))).is_some());
        assert!(!content.shelf.auto && content.shelf.field.text() == "shorter than this");
        press(&mut content, VK_RETURN);
        assert_eq!(content.shelf.known.around.joining, Some("new".into()));
        assert!(content.shelf.auto, "the next one is asked anew");
        assert!(content.field().is_none() && content.shelf.field.text().is_empty());
        // The keys lead back one step at a time.
        click(&mut content, row("new"));
        assert!(content.field().is_some());
        press(&mut content, VK_ESCAPE);
        assert!(content.field().is_none() && content.shelf.room == Room::Wifi);
        press(&mut content, VK_ESCAPE);
        assert_eq!(content.shelf.room, Room::All);
        assert_eq!(press(&mut content, VK_ESCAPE), Some(Then::Close));
    }

    fn small(id: u32, name: &str, tip: &str) -> Small {
        let key = Key::Own { window: 1, id };
        let entry = Entry { key, window: 1, id, callback: 0x400, icon: 0, tip: tip.into(), hidden: false, version: 0 };
        let pixels = Arc::new(Pixels { width: 16, height: 16, bgra: vec![255; 1024] });
        let picture = Some(Cover { print: id.into(), pixels, tone: [0.0; 3], dye: [0.0; 3] });
        Small { entry, picture, wide: 16.0, name: name.into(), program: format!("{id}.exe"), kept: false }
    }

    pub fn says(page: &Page) -> Vec<String> {
        let words = |part: &Part| match &part.face {
            Face::Text(text) => Some(text.lines.iter().map(|line| &*line.text).collect()),
            _ => None,
        };
        page.parts.iter().filter_map(words).collect()
    }

    #[test]
    fn the_keyboard_walks_along_the_dock_and_round_its_ends() {
        let (mut content, keys) = content();
        let apps = keys.iter().map(|key| ItemKey::App(key.clone())).collect::<Vec<_>>();
        let fit = Fit { icon: 30.0, room: 48.0, most: 1892.0, wide: false, split: false };
        content.scene.set_row(&row([&[], &[RowPart::Start, RowPart::Apps], &[RowPart::Clock(76.0)]], &keys, fit));
        let walk = |from: Option<&ItemKey>, key, only_apps| content.next_item(from, key, only_apps).unwrap();
        // Windows and T begins with the first app and stays among them.
        assert_eq!(walk(None, VK_RIGHT, true), apps[0]);
        assert_eq!(walk(Some(&apps[1]), VK_RIGHT, true), apps[0]);
        assert_eq!(walk(None, VK_LEFT, true), apps[1]);
        // The arrows go on to everything else, over the line.
        assert_eq!(walk(Some(&apps[1]), VK_RIGHT, false), ItemKey::Clock);
        assert_eq!(walk(Some(&ItemKey::Clock), VK_TAB, false), ItemKey::Start);
        assert_eq!(walk(Some(&ItemKey::Start), VK_LEFT, false), ItemKey::Clock);
        assert_eq!(
            [walk(Some(&apps[0]), VK_HOME, false), walk(Some(&apps[0]), VK_END, false)],
            [ItemKey::Start, ItemKey::Clock]
        );
    }

    #[test]
    fn the_menu_of_an_app_has_its_own_tasks_and_ends_it_only_when_asked_twice() {
        let (mut content, keys) = content();
        let task = |group: &str, name: &str| Task { group: group.into(), name: name.into(), ..Task::default() };
        let mut tasks: Vec<_> = (0..9).map(|n| task("Hay mở", &format!("Trang {n}"))).collect();
        tasks.push(task("", "Cửa sổ ẩn danh"));
        content.panels.open = Some(Panel::App(keys[0].clone()));
        content.panels.recent = JumpList { files: Vec::new(), tasks };
        let page = |content: &Content| {
            app_menu(content.apps.get(&keys[0]).unwrap(), &content.panels.recent, content.panels.asks_end)
        };
        let words = says(&page(&content));
        assert!(words.contains(&"Hay mở".into()) && words.contains(&"Cửa sổ ẩn danh".into()), "{words:?}");
        assert_eq!(words.iter().filter(|word| word.starts_with("Trang")).count(), 5);
        let end = page(&content).parts.into_iter().find(|part| part.id == id(("row", "Kết thúc tác vụ", 0usize)));
        assert!(end.unwrap().click.unwrap()(&mut content) == Then::Stay, "it asks first");
        let words = says(&page(&content));
        assert!(words.iter().any(|word| word.starts_with("Mất phần chưa lưu")), "{words:?}");
    }

    #[test]
    fn what_an_app_tells_the_taskbar_shows() {
        let (mut content, keys) = content();
        content.side = 30;
        let mut says = |said: Said| (content.take_said(1, said), take(&mut content.wants.frame));
        assert_eq!(says(Said::Along(0.5)), (false, true));
        assert_eq!(says(Said::Along(0.505)), (false, false), "not a pixel further");
        assert_eq!(says(Said::State(None)), (false, true));
        let told = [&[2, 14, 7, 0, 1][..], &[0; 130], &[0, 14, 8, 0, 1], &[0; 130], &[1]].concat();
        let told = buttons(&told.iter().flat_map(|n: &u32| n.to_le_bytes()).collect::<Vec<_>>());
        let picture = small(5, "", "").picture;
        let told = told.into_iter().map(|button| button.map(|_| picture.clone())).collect();
        assert_eq!(says(Said::Buttons(told)), (true, false));
        let app = content.apps.get(&keys[0]).unwrap();
        let look = |buttons| WindowLook { id: 1, title: String::new(), size: None, buttons };
        let (bare, page) = (
            windows_page(app, ItemKey::App(keys[0].clone()), &[look(Vec::new())]),
            windows_page(app, ItemKey::App(keys[0].clone()), &[look(content.bands[&1].buttons.clone())]),
        );
        assert_eq!(page.size.1, bare.size.1 + 32.0);
        let pressed = |n: u32| page.parts.iter().any(|part| part.id == id(("thumb", 1isize, n)));
        assert!(pressed(7) && !pressed(8), "the second one is off");
    }

    #[test]
    fn a_window_offers_what_it_can_do_now() {
        let (mut content, keys) = content();
        let app = content.apps.get(&keys[0]).unwrap().clone();
        let words = says(&window_menu(&app, 1, &[SC_RESTORE, SC_MINIMIZE, SC_CLOSE]));
        assert!(words.iter().skip(1).step_by(2).eq(["Khôi phục", "Thu nhỏ", "Đóng"]), "{words:?}");
        // Its picture has that menu, too.
        let page = windows_page(
            &app,
            ItemKey::App(app.key.clone()),
            &[WindowLook { id: 1, title: String::new(), size: None, buttons: Vec::new() }],
        );
        let tile = page.parts.into_iter().find(|part| part.id == id(("tile", 1isize))).unwrap();
        assert!(tile.right.unwrap()(&mut content) == Then::Stay);
        assert_eq!(content.panels.open, Some(Panel::Window(keys[0].clone(), 1)));
    }

    #[test]
    fn a_file_that_was_found_has_a_page_and_the_way_back_leads_to_the_others() {
        let (mut content, _) = content();
        content.config.start = Some(StartLayout::default());
        content.config.options[Toggle::Everything] = false;
        content.panels.open = Some(Panel::Start);
        let hit = |path: &str, size: Option<u64>| Hit { path: path.into(), is_folder: size.is_none(), size };
        write(&mut content, "bài");
        content.start.files = vec![hit(r"D:\Học\Bài 1.docx", Some(1536)), hit(r"D:\Học\Bài", None)];
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        let page = content.start_page(&mut wide);
        let words = says(&page);
        for wanted in ["Bài 1.docx", "Học", "1,5 KB", "Bài"] {
            assert!(words.iter().any(|word| word == wanted), "{wanted}: {words:?}");
        }
        let row = page.parts.iter().find(|part| part.id == id(("row", "Bài 1.docx", "Học"))).unwrap();
        assert!(row.right.clone().unwrap()(&mut content) == Then::Stay);
        let words = says(&content.start_page(&mut wide));
        for wanted in ["Mở bằng app khác", "Đổi tên", "Xóa vào thùng rác", "Thuộc tính", "Thêm tùy chọn"]
        {
            assert!(words.iter().any(|word| word == wanted), "{wanted}: {words:?}");
        }
        assert!(!words.iter().any(|word| word.starts_with("Chạy")), "it is no program");
        // Its new name is typed where its name stood; Escape goes back one step at a time.
        let View::File(file) = content.start.view.clone() else { panic!() };
        content.go(View::NameFile(file));
        assert_eq!(content.start.typing().text(), "Bài 1.docx");
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay));
        assert!(matches!(content.start.view, View::File(_)));
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay));
        assert_eq!(
            (content.start.field.text(), &content.start.view, content.start.files.len()),
            ("bài", &View::Pinned, 2)
        );
        // A pinned file stands in Start like an app.
        content.pin_file(Path::new(r"D:\Học\Bài 1.docx"));
        let key = content.config.start.as_ref().unwrap().apps[0].clone();
        assert_eq!(content.start.app(&key).unwrap().name, "Bài 1.docx");
    }

    #[test]
    fn start_offers_everything_to_those_who_do_not_have_it() {
        let (mut content, _) = content();
        content.config.options[Toggle::Everything] = false;
        content.panels.open = Some(Panel::Start);
        write(&mut content, "zzzz");
        content.start.alone = Some(Alone::Missing);
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        let get = "Tìm nhanh hơn, cả máy: cài Everything";
        let has = |page: &Page, words: &str| says(page).iter().any(|word| word == words);
        let page = content.start_page(&mut wide);
        assert!(has(&page, get));
        // Return opens the first one, and must never install anything.
        assert_eq!(page.first, Some(id(("row", "Tìm “zzzz” trên web", ""))));
        // One that is there only has to be started.
        content.start.alone = Some(Alone::Stopped);
        let page = content.start_page(&mut wide);
        assert!(has(&page, "Tìm nhanh hơn, cả máy: mở Everything") && !has(&page, get));
        // It tells how things go, and comes back as it was if the user says no to Windows.
        content.start.alone = Some(Alone::Missing);
        content.start.getting = true;
        assert!(has(&content.start_page(&mut wide), "Đang chuẩn bị Everything, xong sẽ tự tìm lại"));
        assert!(content.take_start(StartNews::Got(Got::Refused)));
        assert!(has(&content.start_page(&mut wide), get));
        content.start.getting = true;
        content.take_start(StartNews::Got(Got::Failed));
        assert!(has(&content.start_page(&mut wide), "Chưa cài được. Mở trang tải của Everything"));
        content.take_start(StartNews::Got(Got::Works));
        assert!(!content.start.getting && !content.start.failed);
        // Whoever does not want it is not asked again.
        content.wants.save = false;
        let page = content.start_page(&mut wide);
        let no = page.parts.iter().find(|part| part.id == id("no everything")).unwrap();
        assert!(no.click.clone().unwrap()(&mut content) == Then::Stay);
        assert!(!has(&content.start_page(&mut wide), get) && content.wants.save && !content.config.offers);
    }

    #[test]
    fn start_tells_at_once_what_everything_is_good_for() {
        let (mut content, _) = content();
        content.panels.open = Some(Panel::Start);
        let page = |content: &Content| content.start_page(&mut |text, _, _| text.len() as f32);
        let press = |content: &mut Content, name: &str| {
            let part = page(content).parts.into_iter().find(|part| part.id == id(name)).unwrap();
            part.click.unwrap()(content)
        };
        let has = |content: &Content, name: &str| page(content).parts.iter().any(|part| part.id == id(name));
        // Not before it is known that it is not there.
        assert!(!has(&content, "get everything"));
        assert!(content.take_start(StartNews::Lacks(true)) && has(&content, "get everything"));
        assert!(press(&mut content, "about everything") == Then::Stay);
        assert_eq!(content.start.over, Over::Everything);
        assert_eq!(page(&content).parts.iter().filter(|part| part.id == id("get everything")).count(), 1);
        // Return only closes it, and so does the key.
        assert_eq!(page(&content).first, Some(id("everything later")));
        assert!(press(&mut content, "everything later") == Then::Stay && content.start.over == Over::Nothing);
        // It makes room for what is typed, and shows on no other page.
        write(&mut content, "a");
        assert!(!has(&content, "get everything"));
        content.go(View::All);
        assert!(!has(&content, "get everything"));
        content.go(View::Pinned);
        content.start.getting = true;
        assert!(!has(&content, "get everything") && has(&content, "getting everything"));
        content.take_start(StartNews::Got(Got::Works));
        assert!(!has(&content, "get everything") && !has(&content, "getting everything"));
        // Whoever does not want it is not asked again, there and among what was found.
        content.start.lacks = true;
        content.lay_over(Over::Everything);
        press(&mut content, "everything never");
        assert!(!has(&content, "get everything") && !content.config.offers && content.wants.save);
    }

    #[test]
    fn a_day_of_the_month_lists_what_there_is_to_do() {
        use dock_core::dates::{date_of, day_number};
        let (mut content, _) = content();
        // Far ahead: typing asks the real clock, and refuses what has passed.
        let then = (day_number(2126, 12, 25) * 86_400 + 6 * 3600) as f64;
        (content.shelf.known.now, content.shelf.known.east) = (then, 7 * 3600);
        content.panels.open = Some(Panel::Notes);
        content.begin_board();
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        // It is about today until another day is chosen, and tells the time as well.
        let (plain, today) = (content.board(&mut wide), content.shelf.known.today());
        assert!(content.field().is_some() && content.inbox.day == today);
        for wanted in [&*time_text(&content.now, false, false), "Thông báo", "Nhắc việc", "Chưa có việc nào"]
        {
            assert!(says(&plain).iter().any(|word| word == wanted), "{wanted}");
        }
        let day = today + 3;
        content.inbox.day = day;
        content.shelf.known.things.add_reminder("nộp bài".into(), then + 7.0 * 3600.0);
        for (typed, wrong) in [("15:00 họp", false), ("gọi mẹ", false), ("", false), ("9h", true)] {
            write(&mut content, typed);
            press(&mut content, VK_RETURN).into_iter().for_each(|then| assert!(then == Then::Stay));
            assert_eq!(content.shelf.wrong, wrong, "{typed}");
        }
        let all = &content.shelf.known.things.reminders;
        let known: Vec<_> = all.iter().map(|r| (&*r.text, hour_text(r.at, 7 * 3600), day_at(r.at, 7 * 3600))).collect();
        assert_eq!(
            known,
            [
                ("nộp bài", "20:00".to_string(), today),
                ("gọi mẹ", "8:00".to_string(), day),
                ("họp", "15:00".to_string(), day)
            ]
        );
        content.shelf.known.now = then;
        let page = content.board(&mut wide);
        // One list has those of all days, beside the month, and the panel is as tall as before.
        assert!(page.size == plain.size && page.size.0 > page.size.1);
        for wanted in ["họp", "15:00", "Thứ bảy, 28/12", "nộp bài", "Hôm nay, 25/12"] {
            assert!(says(&page).iter().any(|word| word == wanted), "{wanted}");
        }
        assert_eq!(date_of(day), (2126, 12, 28));
        // A click says that it is done; it stays, and calls nobody.
        let which = all[1].id;
        let row = page.parts.iter().find(|part| part.id == id(("to do", which, "whole"))).unwrap();
        assert!(row.click.clone().unwrap()(&mut content) == Then::Stay);
        assert!(content.shelf.known.things.reminders[1].done);
        assert_eq!(content.shelf.known.things.to_do().count(), 2);
        content.shelf.known.now = then;
        // Escape clears what is typed, then goes back to today, and only then closes the panel.
        assert!(press(&mut content, VK_ESCAPE).is_none() && content.shelf.field.text().is_empty());
        assert_eq!(content.inbox.day, day);
        assert!(press(&mut content, VK_ESCAPE).is_none() && content.inbox.day == today);
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Close));
    }

    #[test]
    fn the_files_at_hand_can_be_taken_one_by_one_or_all_at_once() {
        let (mut content, _) = content();
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        let mut carried = |content: &Content| {
            let page = content.widget_page(Widget::Files, &mut wide).unwrap();
            let texts =
                |files: Vec<std::path::PathBuf>| files.iter().map(|file| file.to_str().unwrap().into()).collect();
            page.parts.iter().filter_map(|part| part.carries.clone()).map(texts).collect::<Vec<Vec<String>>>()
        };
        assert!(carried(&content).is_empty() && content.files_at_hand().is_empty());
        content.add_files(vec!["D:\\a".into()]);
        assert_eq!(carried(&content), [["D:\\a"]], "one needs no row for all");
        content.add_files(["D:\\gone", "D:\\b"].map(Into::into).to_vec());
        content.shelf.known.missing = vec!["D:\\gone".into()];
        let rows = carried(&content);
        assert_eq!(
            (rows.len(), &rows[3]),
            (4, &vec!["D:\\a".to_string(), "D:\\b".into()]),
            "without the one that is gone"
        );
        // Left on the dock again, they stand as they did.
        content.shelf.known.missing.clear();
        let before = content.shelf.known.things.files.clone();
        content.add_files(content.files_at_hand());
        assert_eq!(content.shelf.known.things.files, before);
    }

    #[test]
    fn the_page_of_claude_says_when_the_tokens_come_back() {
        let (mut content, _) = content();
        let known = &mut content.shelf.known;
        // 11:00 in Vietnam, with an answer at 9:47.
        let at = dock_core::dates::day_number(2026, 12, 25) * 86_400 + 4 * 3600;
        (known.now, known.east) = (at as f64 + 20.0, 7 * 3600);
        let usage = r#""usage":{"output_tokens":5}"#;
        let message = format!(r#"{{"id":"a","model":"claude-a",{usage}}}"#);
        let line = format!(r#"{{"type":"assistant","timestamp":"2026-12-25T02:47:00Z","message":{message}}}"#);
        let mut used = dock_core::claude::Ledger::default();
        used.take("f", [&*line].into_iter(), 1, known.east);
        known.claude = Some(used);
        content.config.widgets.week = Some(1_798_545_600);
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        let words = says(&content.widget_page(Widget::Claude, &mut wide).unwrap());
        for wanted in ["5 giờ: hồi lúc khoảng 14:40", "còn 3 giờ 40 phút", "Tuần: hồi T3 19:00", "còn 4 ngày 8 giờ"]
        {
            assert!(words.iter().any(|word| word == wanted), "{wanted}: {words:?}");
        }
    }

    #[test]
    fn the_menu_of_a_small_icon_leaves_the_tray_open() {
        let (mut content, _) = content();
        content.panels.open = Some(Panel::Drawer);
        content.shelf.known.tray = vec![
            small(1, "Trình điều khiển âm thanh độ nét cao của máy tính này", "Loa\r\n50%"),
            small(2, "", "Pin\r\nĐầy"),
            Small { kept: true, ..small(3, "Trên dock", "") },
        ];
        content.shelf.known.tray.extend((4..9).map(|n| small(n, "App", "")));
        let page = content.tray_page(&mut |text, size, _| text.chars().count() as f32 * size / 2.0);
        let all = says(&page).join(" ");
        for name in ["Trình điều khiển", "Loa", "Pin", "Trên dock", "Khay", "Icon ẩn"] {
            assert!(!all.contains(name), "only icons: {all}");
        }
        let cells: Vec<[f32; 4]> =
            page.parts.iter().filter(|part| part.right.is_some()).map(|part| part.rect).collect();
        // The one on the bar is not among them; five stand in a row.
        assert_eq!(cells.len(), 7);
        assert!(cells[..5].iter().all(|cell| cell[1] == cells[0][1]) && cells[5][1] == cells[0][3]);
        assert_eq!(cells[5][0], cells[0][0]);
        let row = page.parts.iter().find(|part| part.right.is_some()).unwrap();
        let now = Instant::now();
        assert!(!content.panels.stays_with(7, now), "nobody was asked in");
        assert!(content.panels.comes_first());
        assert!(row.right.clone().unwrap()(&mut content) == Then::Stay);
        assert!(
            content.panels.stays_with(0, now)
                && content.panels.stays_with(7, now)
                && content.panels.stays_with(7, now + COMES * 9)
        );
        assert!(!content.panels.stays_with(8, now), "the user went on");
        assert!(!content.panels.comes_first(), "the panel must not cover the menu each time it is made anew");
        // The left button brings the app up, and the panel goes.
        assert!(row.click.clone().unwrap()(&mut content) == Then::Stay);
        assert!(content.panels.guest.is_none() && content.panels.due.is_some());
        assert!(!content.panels.comes_first(), "nor the window that a click brings");
    }

    #[test]
    fn an_icon_of_windows_that_says_nothing_has_a_name() {
        let mut power = small(1, "", "");
        assert_eq!(power.says().0, "Không tên");
        // As Windows writes it in its registry: {7820AE75-23E3-4229-82C1-E41CB67D5B9C}.
        power.entry.key =
            Key::Guid([0x75, 0xae, 0x20, 0x78, 0xe3, 0x23, 0x29, 0x42, 0x82, 0xc1, 0xe4, 0x1c, 0xb6, 0x7d, 0x5b, 0x9c]);
        assert_eq!(power.says().0, "Pin và nguồn điện");
        power.entry.tip = "Còn 80 %".into();
        assert_eq!(power.says().0, "Còn 80 %");
    }

    #[test]
    fn small_icons_stand_on_the_bar_in_the_order_they_are_put() {
        let (mut content, _) = content();
        let mut sprites = Sprites::new(&Device::for_monitor(HMONITOR::default()).unwrap()).unwrap();
        content.shelf.known.tray = (1..4).map(|n| small(n, "App", "")).collect();
        let key = |id| Key::Own { window: 1, id };
        let shown = |content: &mut Content, sprites: &mut Sprites| -> Vec<Key> {
            // What the readers do.
            content.shelf.known.kept = content.config.widgets.tray.clone();
            content.arrange(sprites, (1920, 1080), 1.0).unwrap();
            while content.scene.step(0.007) {}
            content
                .scene
                .items()
                .filter_map(|item| if let ItemKey::Tray(key) = item.key { Some(*key) } else { None })
                .collect()
        };
        assert_eq!(shown(&mut content, &mut sprites), []);
        content.keep_small(key(3), true);
        content.keep_small(key(1), true);
        assert_eq!(shown(&mut content, &mut sprites), [key(3), key(1)]);
        assert!(content.wants.save);
        // To the right of the other one, then off the bar.
        let end = content.scene.middle_of(&ItemKey::Tray(key(1))).unwrap() + 3.0;
        content.drag_block(&ItemKey::Tray(key(3)), end);
        content.drop_app(&ItemKey::Tray(key(3)), LetGo::Drop);
        assert_eq!(shown(&mut content, &mut sprites), [key(1), key(3)]);
        content.drag_block(&ItemKey::Tray(key(1)), 0.0);
        content.drop_app(&ItemKey::Tray(key(1)), LetGo::Back);
        assert_eq!(shown(&mut content, &mut sprites), [key(1), key(3)], "something else took the pointer");
        content.drop_app(&ItemKey::Tray(key(1)), LetGo::Off);
        assert_eq!(shown(&mut content, &mut sprites), [key(3)]);
    }

    #[test]
    fn the_power_button_has_its_menu_beside_it_and_nothing_else_acts_meanwhile() {
        let (mut content, _) = content();
        content.panels.open = Some(Panel::Start);
        content.start.can_rest = (true, true);
        let page = |content: &Content| content.start_page(&mut |text, _, _| text.len() as f32);
        let before = page(&content);
        let button = before.parts.iter().find(|part| part.id == id(("foot", '\u{E7E8}'))).unwrap().clone();
        assert_eq!(button.click.clone().unwrap()(&mut content), Then::Stay);
        let open = page(&content);
        let acts: Vec<_> = open.parts.iter().filter(|part| part.acts()).collect();
        assert_eq!((acts.len(), acts.iter().filter(|part| part.quiet).count()), (11, 1));
        // To shut down one goes hardly any way from the button, and Enter by mistake only locks.
        let down = acts.iter().find(|part| part.id == id(("power", '\u{E7E8}'))).unwrap();
        assert!(button.rect[1] - down.rect[3] < 20.0 && down.rect[0] < button.rect[0] && down.rect[2] > button.rect[0]);
        assert_eq!(open.first, Some(id(("power", '\u{E72E}'))));
        // What is chosen lights up on the bed of the menu, not below it, and never on its way there.
        content.panels.bubble.show(before, 0.0, 900.0, |_| None);
        while content.panels.bubble.step(0.01) {}
        content.panels.bubble.show(page(&content), 0.0, 900.0, |_| None);
        loop {
            let moves = content.panels.bubble.step(0.01);
            let mut quads = Vec::new();
            content.put_panels(&mut quads, 0.0, 0.0);
            let at = |colour: &dyn Fn([f32; 4]) -> bool| {
                quads.iter().rposition(|quad| matches!(quad.look, Look::Block { colour: c, .. } if colour(c)))
            };
            let (light, bed) = (at(&|c| c == HIGHLIGHT), at(&|c| c[3] == 1.0 && c[0] < 0.1));
            assert!(light.is_none() || light > bed, "{light:?} {bed:?}");
            // Nothing shows through the bed, and what is on it is never seen beside it.
            let bed_now = &quads[bed.unwrap()];
            assert_eq!(bed_now.alpha, 1.0);
            let clips = quads[bed.unwrap() + 2..].iter().filter_map(|quad| quad.clip);
            let ([l, t, r, b], near) = (bed_now.rect, 0.01);
            assert!(clips.clone().count() > 0 || moves);
            assert!({ clips }.all(|c| c[0] >= l - near && c[1] >= t - near && c[2] <= r + near && c[3] <= b + near));
            let lock = acts.iter().find(|part| Some(part.id) == open.first).unwrap().rect;
            assert!(light.is_none_or(|at| (quads[at].rect[3] - quads[at].rect[1] - (lock[3] - lock[1])).abs() < 0.1));
            if !moves {
                assert!(light.is_some() && bed.is_some());
                break;
            }
        }
        // A click beside it, the key and typing close it, and Start stays.
        let beside = acts.iter().find(|part| part.quiet).unwrap().click.clone().unwrap();
        assert!(beside(&mut content) == Then::Stay && content.start.over == Over::Nothing);
        content.lay_over(Over::Powers);
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay) && content.start.over == Over::Nothing);
        content.lay_over(Over::Powers);
        write(&mut content, "a");
        assert!(content.start.over == Over::Nothing);
    }

    #[test]
    fn the_menu_of_the_power_button_turns_the_computer_off_later() {
        let (mut content, _) = content();
        assert!(content.open_powers() == Then::Stay && content.is_start_open());
        let chips = |content: &Content| {
            let page = content.start_page(&mut |text, _, _| text.len() as f32);
            let bed = |part: &Part| matches!(part.face, Face::Block { radius: 10.0, .. });
            page.parts.into_iter().filter(|part| part.click.is_some() && bed(part)).collect::<Vec<_>>()
        };
        let press = |content: &mut Content, n: usize| chips(content)[n].click.clone().unwrap()(content);
        let left = |content: &Content| content.shelf.known.off.map(|(at, _)| at - content.shelf.known.now);
        assert_eq!((chips(&content).len(), left(&content)), (4, None));
        assert!(press(&mut content, 1) == Then::Stay);
        assert!(left(&content).is_some_and(|left| (left - 3600.0).abs() < 5.0));
        assert_eq!(chips(&content).len(), 2);
        press(&mut content, 0);
        assert!(left(&content).is_some_and(|left| (left - 5400.0).abs() < 5.0));
        press(&mut content, 1);
        assert_eq!(left(&content), None);
        // Any number of minutes can be typed there, and counts from now.
        press(&mut content, 0);
        let enter = |content: &mut Content| {
            let does = content.press_key(VK_RETURN, false, false).expect("Enter does something");
            assert!(does(content) == Then::Stay);
        };
        let sets = |content: &Content| {
            let page = content.start_page(&mut |text, _, _| text.len() as f32);
            page.parts.iter().any(|part| part.id == id("minutes set") && part.click.is_some())
        };
        write(&mut content, "45");
        assert!(sets(&content) && content.start.over == Over::Powers && content.start.field.text().is_empty());
        enter(&mut content);
        assert!(left(&content).is_some_and(|left| (left - 2700.0).abs() < 5.0));
        assert!(!sets(&content) && content.start.minutes.text().is_empty());
        // Neither nothing nor more than a day, and Enter does not go on to what is chosen.
        for typed in ["0", "1441", "99999"] {
            write(&mut content, typed);
            assert!(!sets(&content), "{typed}");
            enter(&mut content);
            write(&mut content, "\u{8}\u{8}\u{8}\u{8}");
        }
        assert!(content.start.minutes.text().is_empty() && content.start.over == Over::Powers);
        assert!(left(&content).is_some_and(|left| (left - 2700.0).abs() < 5.0));
        write(&mut content, "1440");
        enter(&mut content);
        assert!(left(&content).is_some_and(|left| (left - 86400.0).abs() < 5.0));
        write(&mut content, "a");
        assert!(content.start.over == Over::Nothing && content.start.field.text() == "a");
        assert!(content.start.minutes.text().is_empty());
    }

    #[test]
    fn how_busy_the_computer_is_fits_on_a_small_screen() {
        let (mut content, _) = content();
        for (wide, page) in [(1920.0, 960.0), (984.0, 960.0), (983.0, 640.0), (853.0, 640.0)] {
            content.panels.set_look((wide, 1000.0), 1.0, false, 1.0);
            let shown = content.widget_page(Widget::System, &mut |text, _, _| text.len() as f32).unwrap();
            assert_eq!(shown.size.0, page, "{wide}");
        }
    }

    #[test]
    fn the_panel_of_the_dock_has_what_were_widgets_of_their_own() {
        let (mut content, _) = content();
        content.open_widget(Widget::Quick);
        let has = |content: &Content, name: PartId| {
            let page = content.widget_page(Widget::Quick, &mut |text, _, _| text.len() as f32).unwrap();
            page.parts.iter().any(|part| part.id == name)
        };
        // Without a radio there is nothing to silence, and what Windows does not have is left out.
        assert!(
            !has(&content, id(("widget page", ("tile", "Máy bay"))))
                && !has(&content, id(("widget page", ("switch", '\u{F08C}'))))
        );
        let known = &mut content.shelf.known;
        (known.links.wifi, known.links.bluetooth) = (Some(true), Some(false));
        (known.warm, known.mode) = (Some(false), Some(Mode::Balanced));
        let radios = |content: &Content| (content.shelf.known.links.wifi, content.shelf.known.links.bluetooth);
        let fly = id(("widget page", ("tile", "Máy bay")));
        click(&mut content, fly).unwrap();
        assert_eq!((radios(&content), content.shelf.known.flies()), ((Some(false), Some(false)), Some(true)));
        click(&mut content, fly).unwrap();
        assert_eq!(radios(&content), (Some(true), Some(false)), "only what it had turned off comes back");
        content.shelf.turn(Link::Wifi, false);
        click(&mut content, fly).unwrap();
        assert_eq!(radios(&content), (Some(true), Some(true)), "others had turned them off");
        let known = |content: &Content| (content.shelf.known.mode, content.shelf.known.warm, content.shelf.known.awake);
        for sign in ['\u{EC4A}', '\u{F08C}', '\u{EC32}'] {
            click(&mut content, id(("widget page", ("switch", sign)))).unwrap();
        }
        assert_eq!(known(&content), (Some(Mode::Fast), Some(true), true));
        for sign in ['\u{EC4A}', '\u{F08C}', '\u{EC32}'] {
            click(&mut content, id(("widget page", ("switch", sign)))).unwrap();
        }
        assert_eq!(known(&content), (Some(Mode::Saving), Some(false), false));
        // The arrow of the sound leads to all of it, and there is a way back.
        click(&mut content, id(("widget page", ("tile more", "Âm thanh")))).unwrap();
        assert!(content.shelf.room == Room::Sound);
        // A right click on the colours shows those that were picked.
        content.shelf.room = Room::All;
        let page = content.widget_page(Widget::Quick, &mut |text, _, _| text.len() as f32).unwrap();
        let pick = page.parts.into_iter().find(|part| part.id == id(("widget page", ("switch", '\u{EF3C}')))).unwrap();
        pick.right.unwrap()(&mut content);
        assert!(content.shelf.room == Room::Colours);
        // From the foot to the menu of the power button.
        content.shelf.room = Room::All;
        click(&mut content, id(("widget page", ("foot", '\u{E7E8}')))).unwrap();
        assert!(content.is_start_open() && content.start.over == Over::Powers);
    }

    #[test]
    fn letters_choose_in_the_menu_of_windows_and_x_down_to_turning_off() {
        let (mut content, _) = content();
        let show = |content: &mut Content, page: Page| {
            content.panels.bubble.show(page, 0.0, 900.0, |_| None);
            content.panels.bubble.choose_first();
        };
        let powers = |content: &Content| content.start_page(&mut |text, _, _| text.len() as f32);
        let letters = |page: &Page| page.parts.iter().filter_map(|part| part.letter).collect::<String>();
        let mut all: Vec<_> = letters(&tools_menu()).chars().collect();
        all.sort_unstable();
        assert_eq!(all.iter().collect::<String>(), "adegikmnoprtuvwy", "each of them once");
        content.panels.open = Some(Panel::Tools);
        show(&mut content, tools_menu());
        assert!(content.panels.bubble.letter('ư').is_some() && content.panels.bubble.letter('z').is_none());
        // The key that is held down goes no further by itself.
        assert!(content.hear_panel(PanelNews::Letter { unit: u16::from(b'u'), again: true }).is_none());
        let does = content.hear_panel(PanelNews::Letter { unit: u16::from(b'U'), again: false }).unwrap();
        assert!(does(&mut content) == Then::Stay && content.is_start_open() && content.start.over == Over::Powers);
        let page = powers(&content);
        let down = page.parts.iter().find(|part| part.letter == Some('u')).unwrap();
        assert_eq!(down.id, id(("power", '\u{E7E8}')));
        show(&mut content, page);
        assert!(content.hear_panel(PanelNews::Letter { unit: u16::from(b'u'), again: true }).is_none());
        assert!(content.hear_panel(PanelNews::Letter { unit: u16::from(b'u'), again: false }).is_some());
        // Out of the button of Start they are for the search.
        content.begin_start();
        content.lay_over(Over::Powers);
        assert_eq!(letters(&powers(&content)), "");
    }

    #[test]
    fn the_small_icon_of_the_dock_leads_to_its_settings_and_out_of_it() {
        let (mut content, _) = content();
        let mut own = small(1, "Dock", "");
        own.entry.key = OWN;
        content.shelf.known.tray = vec![own];
        content.panels.open = Some(Panel::Drawer);
        let row = |content: &Content| {
            let page = content.tray_page(&mut |text, _, _| text.len() as f32);
            page.parts.iter().find(|part| part.right.is_some()).unwrap().clone()
        };
        let row = row(&content);
        assert!(row.right.unwrap()(&mut content) == Then::Stay && content.panels.open == Some(Panel::Own));
        let menu = own_menu(&content.shelf.known);
        assert_eq!(menu.over, Some(ItemKey::Drawer));
        let quit = menu.parts.iter().rfind(|part| part.click.is_some()).unwrap();
        assert!(quit.click.clone().unwrap()(&mut content) == Then::Close && content.wants.quit);
        assert!(row.click.unwrap()(&mut content) == Then::Stay && content.panels.open == Some(Panel::Settings));
        assert_eq!(content.click(&ItemKey::Tray(OWN), dock_core::apps::Ask::Plain, 0.0), Some(Panel::Settings));
        // On the bar its menu opens above it.
        content.shelf.known.tray[0].kept = true;
        assert_eq!(own_menu(&content.shelf.known).over, Some(ItemKey::Tray(OWN)));
    }

    #[test]
    fn small_icons_can_be_hidden_and_come_back() {
        let (mut content, _) = content();
        content.shelf.known.tray = (1..4).map(|n| small(n, "App", "")).collect();
        content.click(&ItemKey::Drawer, dock_core::apps::Ask::Plain, 0.0);
        let page = |content: &Content| content.tray_page(&mut |text, _, _| text.len() as f32);
        let icons = |content: &Content| page(content).parts.into_iter().filter(|part| part.right.is_some());
        let sort = |content: &mut Content| {
            let button = page(content).parts.into_iter().rfind(|part| part.click.is_some()).unwrap();
            assert!(button.click.unwrap()(content) == Then::Stay);
        };
        sort(&mut content);
        let second = |content: &mut Content| icons(content).nth(1).unwrap().click.unwrap()(content);
        assert!(second(&mut content) == Then::Stay && content.wants.save);
        assert_eq!(icons(&content).count(), 3, "it can still be brought back");
        sort(&mut content);
        assert_eq!(icons(&content).count(), 2);
        assert!(says(&page(&content)).iter().any(|word| word.contains("1 đang ẩn")));
        sort(&mut content);
        second(&mut content);
        sort(&mut content);
        assert_eq!(icons(&content).count(), 3);
        // With all of them hidden there is still the way back.
        content.config.widgets.hidden = content.shelf.known.tray.iter().map(|small| small.program.clone()).collect();
        assert_eq!(icons(&content).count(), 0);
        sort(&mut content);
        assert_eq!(icons(&content).count(), 3);
        // The next look at the tray begins with the icons, not with choosing.
        content.click(&ItemKey::Drawer, dock_core::apps::Ask::Plain, 0.0);
        assert_eq!(icons(&content).count(), 0);
    }

    #[test]
    fn an_icon_that_hears_no_clicks_has_a_menu_of_the_dock() {
        let (mut content, _) = content();
        let mut deaf = small(1, "App", "");
        deaf.entry.callback = 0;
        let hears = small(2, "App", "");
        let keys = [deaf.entry.key, hears.entry.key];
        content.shelf.known.tray = vec![deaf, hears];
        assert_eq!(keys.map(|key| content.shelf.known.is_deaf(key)), [true, false]);
        content.panels.open = Some(Panel::Drawer);
        let page = content.tray_page(&mut |text, _, _| text.len() as f32);
        let row = page.parts.iter().find(|part| part.right.is_some()).unwrap();
        assert!(row.right.clone().unwrap()(&mut content) == Then::Stay);
        assert_eq!(content.panels.open, Some(Panel::Small(keys[0])));
        let menu = |content: &Content| small_menu(&content.shelf.known.tray[0], content.panels.asks_end);
        let last = |content: &Content| menu(content).parts.into_iter().rfind(|part| part.click.is_some()).unwrap();
        // It ends only on a second click.
        assert!(last(&content).click.unwrap()(&mut content) == Then::Stay && content.panels.asks_end);
        assert!(says(&menu(&content)).iter().any(|word| word.starts_with("Mất phần chưa lưu")));
        let hide = menu(&content).parts.into_iter().filter(|part| part.click.is_some()).nth(1).unwrap();
        assert!(hide.click.unwrap()(&mut content) == Then::Stay && content.panels.open == Some(Panel::Drawer));
        assert_eq!(content.config.widgets.hidden, ["1.exe"]);
    }

    #[test]
    fn escape_goes_back_one_step_at_a_time_in_start() {
        let (mut content, _) = content();
        let app = StartApp::new("Maker.One!App", "Một", None);
        let mut layout = StartLayout::default();
        layout.pin(&app.key);
        content.config.start = Some(layout);
        content.take_start(StartNews::Apps(vec![app]));
        content.panels.open = Some(Panel::Start);
        content.go(View::All);
        write(&mut content, "xyz");
        assert_eq!(content.start.field.text(), "xyz");
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay));
        assert_eq!((content.start.field.text(), &content.start.view), ("", &View::All));
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay));
        assert_eq!(content.start.view, View::Pinned);
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Close), "nothing to go back to");
    }

    #[test]
    fn the_settings_take_letters_only_among_the_widgets_and_the_fonts() {
        let (mut content, _) = content();
        content.panels.open = Some(Panel::Settings);
        write(&mut content, "a");
        assert_eq!(content.settings.field.text(), "");
        content.settings.tab = Tab::Widgets;
        write(&mut content, "pin");
        assert_eq!(content.settings.field.text(), "pin");
        assert!(press(&mut content, VK_ESCAPE).is_none(), "takes the text away first");
        assert_eq!(content.settings.field.text(), "");
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Close));
    }

    #[test]
    fn previews_come_after_a_rest_and_go_after_a_while() {
        let (mut content, keys) = content();
        let device = dock_system::gpu::Device::for_monitor(Default::default()).unwrap();
        content.arrange(&mut Sprites::new(&device).unwrap(), (1920, 1080), 1.0).unwrap();
        let point = |content: &mut Content, app: Option<&AppKey>| {
            let x = app.and_then(|app| content.scene.middle_of(&ItemKey::App(app.clone())));
            content.scene.pointer(x);
        };
        let (a, b) = (keys[0].clone(), keys[1].clone());
        let shows = |app: &AppKey| Some(Panel::Windows { of: ItemKey::App(app.clone()), passing: true });
        point(&mut content, Some(&a));
        assert_eq!(content.hovering(false), None);
        let due = content.panels.due().unwrap();
        assert_eq!(content.panel_due(due - Duration::from_millis(1)), None, "too early");
        assert_eq!(content.panel_due(due), shows(&a));
        content.panels.open = shows(&a);
        point(&mut content, Some(&b));
        assert_eq!(content.hovering(false), shows(&b), "at once from one to the next");
        content.panels.open = shows(&b);
        point(&mut content, None);
        content.hovering(false);
        let due = content.panels.due().unwrap();
        content.hovering(true);
        assert_eq!(content.panels.due(), None, "it stays while the pointer is on the bubble");
        content.hovering(false);
        assert_eq!(content.panel_due(due + LEAVE), None);
        assert_eq!(content.panels.open, None);
        // Under a banner as well, but not while the user writes an answer there: it would be lost.
        content.panels.open = Some(Panel::Banner);
        point(&mut content, Some(&a));
        content.hovering(false);
        assert_eq!(content.panel_due(Instant::now() + REST), shows(&a));
        content.panels.answers = Some(1);
        content.panels.wake_caret();
        let blinks = content.panels.due();
        point(&mut content, Some(&b));
        content.hovering(false);
        assert_eq!(content.panels.due(), blinks);
    }

    #[test]
    fn a_window_is_looked_at_once_the_pointer_rests_on_its_picture() {
        let (mut content, keys) = content();
        let (of, tile) = (ItemKey::App(keys[0].clone()), id(("tile", 1isize)));
        content.panels.open = Some(Panel::Windows { of: of.clone(), passing: true });
        let look = |id| WindowLook { id, title: String::new(), size: None, buttons: Vec::new() };
        let page = windows_page(content.apps.get(&keys[0]).unwrap(), of, &[look(1)]);
        let [l, t, ..] = page.parts.iter().find(|part| part.id == tile).unwrap().rect;
        content.panels.bubble.show(page, 0.0, 960.0, |_| None);
        content.hovering(true);
        assert_eq!(content.panels.due(), None, "not on a picture");
        content.panels.bubble.pointer(Some((l + 5.0, t + 5.0)));
        content.hovering(true);
        let due = content.panels.due().unwrap();
        content.hovering(true);
        assert_eq!((content.panels.due(), content.panels.peeks()), (Some(due), None));
        content.panel_due(due);
        assert_eq!(content.panels.peeks(), Some(1));
        content.hovering(false);
        assert_eq!(content.panels.peeks(), None, "the pointer has left");
        content.panels.bubble.pointer(Some((l + 5.0, t + 5.0)));
        content.config.options[Toggle::Peek] = false;
        content.hovering(true);
        assert_eq!(content.panels.due(), None);
    }

    #[test]
    fn the_caret_comes_to_rest() {
        let (mut content, _) = content();
        content.panels.open = Some(Panel::Start);
        content.panels.wake_caret();
        let mut blinks = 0;
        while let Some(due) = content.panels.due() {
            content.panel_due(due);
            blinks += 1;
            assert!(blinks < 100);
        }
        assert!(content.panels.caret && blinks > 5);
    }

    #[test]
    fn a_widget_has_its_own_entries_before_those_of_the_dock() {
        let (mut content, _) = content();
        let mut wide = |text: &str, size: f32, _: u16| text.chars().count() as f32 * size / 2.0;
        let press = |content: &mut Content, widget, words: &str| {
            content.panels.open = Some(Panel::Menu(widget));
            let page = widget_menu(widget, &content.shelf.known, &content.config.widgets);
            let said = says(&page);
            assert!(said.iter().any(|text| text == "Cài đặt dock"), "{said:?}");
            let row =
                page.parts.iter().find(|part| matches!(&part.face, Face::Text(text) if text.lines[0].text == words));
            let at = row.unwrap_or_else(|| panic!("{words}: {said:?}")).rect;
            let middle = (at[1] + at[3]) / 2.0;
            let area =
                page.parts.iter().find(|part| part.click.is_some() && part.rect[1] < middle && middle < part.rect[3]);
            area.unwrap().click.clone().unwrap()(content)
        };
        assert!(press(&mut content, Widget::Timer, "Đặt 15 phút") == Then::Close);
        assert!(content.shelf.known.timer.runs());
        press(&mut content, Widget::Timer, "Tạm dừng");
        assert!(!content.shelf.known.timer.runs());
        press(&mut content, Widget::Timer, "Bỏ hẹn giờ");
        content.config.widgets.put(Widget::Timer, Place::Dock);
        press(&mut content, Widget::Timer, "Chuyển vào kho");
        assert_eq!(content.config.widgets.place(Widget::Timer), Place::Drawer);
        press(&mut content, Widget::Timer, "Tắt tiện ích này");
        assert_eq!(content.config.widgets.place(Widget::Timer), Place::Off);
        press(&mut content, Widget::Notes, "Chọn tiện ích");
        assert_eq!(content.panels.open, Some(Panel::Settings));
        let page = content.settings_page(&mut wide);
        assert!(says(&page).iter().any(|text| text == "Ghi chú"), "{:?}", says(&page));
    }

    #[test]
    fn the_keyboard_is_told_and_chosen_as_in_the_taskbar() {
        use crate::widgets::glance;
        use dock_core::typing::Typing;
        use dock_system::language::{Language, Tongue};

        let (mut content, _) = content();
        let keyboard = |layout, short: &str, keys: &str, usual| Language {
            layout,
            short: short.into(),
            name: format!("Tiếng {short}"),
            keys: keys.into(),
            method: None,
            usual,
        };
        let says_now = |content: &Content| glance(Widget::Language, &content.shelf.known).map(|seen| seen.says);
        let known = &mut content.shelf.known;
        known.languages = vec![keyboard(0x0409_0409, "ENG", "US", true)];
        known.tongue = Some(Tongue { layout: 0x0409_0409, typing: None });
        assert_eq!(says_now(&content), None, "nothing to choose, nothing to show");
        let known = &mut content.shelf.known;
        known.languages.push(keyboard(0x0411_0411, "JPN", "Microsoft IME", true));
        known.languages.push(keyboard(0x042A_042A, "VIE", "Telex", false));
        known.languages.push(keyboard(0x042A_042A, "VIE", "VNI", true));
        assert_eq!(says_now(&content).as_deref(), Some("ENG"));

        let press = |content: &mut Content, menu: bool, words: &str| {
            let (known, widgets) = (&content.shelf.known, &content.config.widgets);
            content.panels.open =
                Some(if menu { Panel::Menu(Widget::Language) } else { Panel::Widget(Widget::Language) });
            let page = if menu {
                widget_menu(Widget::Language, known, widgets)
            } else {
                content.widget_page(Widget::Language, &mut wide).unwrap()
            };
            let is = |part: &&Part| matches!(&part.face, Face::Text(text) if text.lines[0].text == words);
            let at = page.parts.iter().find(is).unwrap_or_else(|| panic!("{words}: {:?}", says(&page))).rect;
            let middle = (at[1] + at[3]) / 2.0;
            let holds = |part: &&Part| part.click.is_some() && part.rect[1] < middle && middle < part.rect[3];
            page.parts.iter().find(holds).unwrap().click.clone().unwrap()(content)
        };
        // Two that share a language are told apart by what was chosen.
        assert_eq!(content.shelf.known.language(), content.shelf.known.languages.first());
        assert!(press(&mut content, false, "Telex") == Then::Close);
        assert_eq!(content.shelf.known.language().unwrap().keys, "Telex");
        assert_eq!(says_now(&content).as_deref(), Some("VIE"));
        press(&mut content, false, "Microsoft IME");
        assert_eq!(says_now(&content).as_deref(), Some("JPN"), "its mode is not known yet");
        content.shelf.known.tongue =
            Some(Tongue { layout: 0x0411_0411, typing: Some(Typing { open: true, bits: 25 }) });
        assert_eq!(says_now(&content).as_deref(), Some("JPN あ"));
        press(&mut content, false, "Katakana");
        assert_eq!(says_now(&content).as_deref(), Some("JPN カ"));
        press(&mut content, true, "A   Chữ Latinh (romaji)");
        assert_eq!(says_now(&content).as_deref(), Some("JPN A"));
        press(&mut content, true, "あ   Hiragana");
        assert_eq!(says_now(&content).as_deref(), Some("JPN あ"));
    }

    fn wide(text: &str, size: f32, _: u16) -> f32 {
        text.chars().count() as f32 * size / 2.0
    }

    #[test]
    fn what_few_people_need_waits_below_one_button() {
        let (mut content, _) = content();
        content.config.frames.insert("vẽ.exe".into(), false);
        content.open_settings();
        content.settings.tab = Tab::System;
        let deep = ["App tự vẽ thông báo", "Kính nhìn xuyên", "Mở thư mục cài đặt"];
        let all = says(&content.settings_page(&mut wide));
        assert!(!all.iter().any(|word| deep.contains(&&**word)), "{all:?}");
        assert!(!all.iter().any(|word| word.contains("Chia sẻ") || word.contains("Banner")), "{all:?}");
        let press = |content: &mut Content, key: PartId| {
            let page = content.settings_page(&mut wide);
            let part = page.parts.iter().find(|part| part.id == key);
            part.unwrap_or_else(|| panic!("{:?}", says(&page))).click.clone().unwrap()(content);
        };
        press(&mut content, id(("button", "Nâng cao")));
        let all = says(&content.settings_page(&mut wide));
        assert!(deep.iter().all(|word| all.iter().any(|said| said == word)), "{all:?}");
        for app in ["Vẽ", "Zalo"] {
            press(&mut content, id(("pick", "App tự vẽ thông báo", app)));
        }
        assert_eq!((content.config.frames["vẽ.exe"], content.config.frames["zalo.exe"]), (true, false));
        content.open_settings();
        assert_eq!(content.hear_panel(PanelNews::Away).is_some(), content.panels.bubble.is_open());
    }

    #[test]
    fn hidden_folders_are_listed_and_taken_away_in_the_settings() {
        let (mut content, _) = content();
        for folder in [r"D:\Phim\Riêng", r"E:\", r"C:\Riêng", r"C:\a\Ảnh"] {
            assert!(content.config.hidden.add(folder));
        }
        content.open_settings();
        content.go_to(Tab::System, 0);
        let all = says(&content.settings_page(&mut wide));
        assert!(all.iter().any(|said| said == "Đang ẩn 4 folder"), "{all:?}");
        assert!(!all.iter().any(|said| said.contains("Riêng") || said.contains("Ảnh")), "nobody asked: {all:?}");
        let page = content.settings_page(&mut wide);
        let part = page.parts.into_iter().find(|part| part.id == id(("button", "Đang ẩn 4 folder"))).unwrap();
        part.click.unwrap()(&mut content);
        let all = says(&content.settings_page(&mut wide));
        for word in ["Thêm folder không cho tìm thấy", "Riêng (Phim)", "Riêng (C:)", "E:", "Ảnh"] {
            assert!(all.iter().any(|said| said == word), "{word}: {all:?}");
        }
        assert!(!all.iter().any(|said| said.contains('\\')), "no path is on the screen: {all:?}");
        let page = content.settings_page(&mut wide);
        let part = page.parts.into_iter().find(|part| part.id == id(("folder out", r"D:\Phim\Riêng"))).unwrap();
        assert!(part.click.unwrap()(&mut content) == Then::Stay && content.wants.save);
        assert_eq!(content.config.hidden.list(), ["E:", r"C:\Riêng", r"C:\a\Ảnh"]);
    }

    #[test]
    fn every_look_has_its_mark_in_the_middle_of_its_picture() {
        let (mut content, _) = content();
        content.open_settings();
        let page = content.settings_page(&mut wide);
        let middle = |what: &str, n: usize| {
            let part = page.parts.iter().find(|part| part.id == id(("look", what, n))).unwrap();
            (part.rect[0] + part.rect[2]) / 2.0
        };
        assert!((0..5).all(|n| (middle("mark", n) - middle("sky", n)).abs() < 0.1));
    }

    #[test]
    fn a_colour_is_mixed_by_dragging() {
        use dock_core::{mix::Colour, options::Paint};
        let (mut content, _) = content();
        content.open_settings();
        let part = |content: &Content, key: PartId| {
            let page = content.settings_page(&mut wide);
            page.parts.into_iter().find(|part| part.id == key).unwrap()
        };
        part(&content, id(("own colour area", "Màu nhấn"))).click.unwrap()(&mut content);
        let before = content.config.options.skin.accent;
        assert_eq!(content.config.options.skin.accent, before, "looking changes nothing");
        let hues = part(&content, id("hues")).slide.unwrap();
        (hues.sets)(&mut content, [2.0 / 3.0, 0.0], false);
        assert!(content.wants.look && !content.wants.save, "it is kept once it is let go of");
        let field = part(&content, id("field of colours")).slide.unwrap();
        (field.sets)(&mut content, [1.0, 0.0], true);
        assert_eq!(content.config.options.skin.accent, Paint::Own(Colour([0, 0, 1023])));
        assert!(content.wants.save);
        // In the dark corner the hue is not forgotten.
        (field.sets)(&mut content, [0.0, 1.0], true);
        assert_eq!(content.config.options.skin.accent, Paint::Own(Colour([0; 3])));
        (field.sets)(&mut content, [1.0, 0.0], true);
        assert_eq!(content.config.options.skin.accent, Paint::Own(Colour([0, 0, 1023])));
        // The glass is mixed on its own.
        part(&content, id(("own colour area", "Màu kính"))).click.unwrap()(&mut content);
        let field = part(&content, id("field of colours")).slide.unwrap();
        (field.sets)(&mut content, [0.0, 0.5], true);
        assert!(matches!(content.config.options.skin.tint, Paint::Own(_)));
        // And so are the letters.
        let accent = content.config.options.skin.accent;
        part(&content, id(("own colour area", "Màu chữ"))).click.unwrap()(&mut content);
        let field = part(&content, id("field of colours")).slide.unwrap();
        content.wants.look = false;
        (field.sets)(&mut content, [0.5, 0.0], false);
        assert!(!content.wants.look, "letters wait until it is let go of");
        (field.sets)(&mut content, [0.0, 0.0], true);
        assert!(content.wants.look);
        assert_eq!(content.config.options.skin.ink, Paint::Own(Colour([1023; 3])));
        assert_eq!(content.config.options.skin.accent, accent);
    }

    #[test]
    fn any_font_of_the_computer_can_be_found_and_chosen() {
        let (mut content, _) = content();
        let font = |name: &str| Font::new(name).unwrap();
        let family = |(name, viet): (&str, bool)| Family { font: font(name), viet };
        let all = || [("Arial", true), ("Comic Sans MS", false), ("Segoe UI", true)].map(family).to_vec();
        let part = |content: &Content, id: PartId| {
            let page = content.settings_page(&mut wide);
            page.parts.into_iter().find(|part| part.id == id).unwrap()
        };
        let names = |content: &Content| -> Vec<String> {
            let parts = content.settings_page(&mut wide).parts;
            let name = |part: &Part| match &part.face {
                Face::Text(block) => block.font.as_ref().map(|font| {
                    assert_eq!(font.family(), block.lines[0].text, "it is written in itself");
                    block.lines[0].text.clone()
                }),
                _ => None,
            };
            parts.iter().filter_map(name).collect()
        };
        content.open_settings();
        content.go_to(Tab::Icons, 0);
        let opens = part(&content, id(("pick", "Phông chữ", "Tất cả font"))).click.unwrap();
        assert!(opens(&mut content) == Then::Stay && names(&content).is_empty(), "they are still read");
        // The dock is written in one that is not among them.
        content.config.options.font = font("Gone");
        content.take_fonts(all());
        assert_eq!(names(&content), ["Gone", "Arial", "Comic Sans MS", "Segoe UI"]);
        write(&mut content, "sans");
        assert_eq!(names(&content), ["Comic Sans MS"]);
        part(&content, id(("font", "Comic Sans MS"))).click.unwrap()(&mut content);
        assert_eq!(content.config.options.font, font("Comic Sans MS"));
        assert!(content.wants.look && content.wants.save && content.settings.lists, "the next one can be tried");
        write(&mut content, "zz");
        assert!(names(&content).is_empty());
        // Back one step at a time.
        assert!(press(&mut content, VK_ESCAPE).is_none() && names(&content).len() == 4);
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Stay) && !content.settings.lists);
        write(&mut content, "a");
        assert_eq!(content.settings.field.text(), "");
        // The one in use has its name among the usual ones.
        part(&content, id(("on", "Phông chữ", "")));
        part(&content, id(("pick", "Phông chữ", "Comic Sans MS")));
        assert!(press(&mut content, VK_ESCAPE) == Some(Then::Close));
        // One that Windows cannot name does no harm, nor does none at all.
        content.list_fonts(true);
        content.take_fonts(Vec::new());
        assert!(names(&content).is_empty());
    }

    #[test]
    fn what_stands_on_the_dock_is_dragged_to_its_place_in_the_settings() {
        let (mut content, _) = content();
        content.open_settings();
        content.settings.tab = Tab::Widgets;
        content.settings.group = crate::settings::ORDER;
        let middle = |content: &Content, block: Block| {
            let page = content.settings_page(&mut wide);
            let part = page.parts.iter().find(|part| part.id == id(("block", block))).unwrap();
            assert_eq!(part.drag, Some(Grip::Block(block)));
            let [l, t, r, b] = part.rect;
            ((l + r) / 2.0, (t + b) / 2.0)
        };
        let zones = |content: &Content| content.config.zones.all(&content.config.widgets);
        let (usual, clock) = (zones(&content), middle(&content, Block::Clock));
        content.drag_in_order(Block::Clock, clock);
        assert!(zones(&content) == usual && !content.wants.save, "it has not left its place");
        let start = middle(&content, Block::Start);
        content.drag_in_order(Block::Clock, start);
        assert_eq!(zones(&content)[1], [Block::Clock, Block::Start, Block::Apps]);
        assert!(content.wants.save && content.wants.look);
        // Far below the last one is the end, and an empty zone takes it, too.
        content.drag_in_order(Block::Clock, (start.0, 2000.0));
        assert_eq!(zones(&content)[1], [Block::Start, Block::Apps, Block::Clock]);
        content.drag_in_order(Block::Clock, (0.0, start.1));
        assert_eq!(zones(&content)[0], [Block::Clock]);
        content.drag_in_order(Block::Clock, clock);
        assert_eq!(zones(&content), usual);
    }
}
