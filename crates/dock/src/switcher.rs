//! Alt+Tab: the dock grows into a tray with the windows, a drop of glass goes from one to the
//! next, and the chosen one flies out of the tray to its place. Win+Tab: all windows at once, and
//! on the dock the virtual desktops.

use std::{
    mem::replace,
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    apps::AppKey,
    config::{AltTab, WinTab},
    geometry::{HEIGHT, Rect},
    scenery::Show,
    speech::say,
    spring::Spring,
    switch::{EDGE, Laid, NAME, Sheet, Switch, Turn, Way, fits, lay},
    views::most,
};
use dock_render::{Align, Film, Name};
use dock_system::{
    actions::{close, is_minimised},
    desktops::{self, Desktops, wallpaper},
    gpu::Device,
    keys::KeySignal,
    log,
    thumbnails::{Picture, Place, Thumbnails},
    window_list::{exists, from_the_top, front, is_there, process_of, seen_at, title},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND},
        UI::WindowsAndMessaging::{LWA_ALPHA, SetLayeredWindowAttributes},
    },
    core::Result,
};

use crate::{
    bar::Frame,
    content::Content,
    deck::{Deck, Table},
    flights::Pane,
    news::{News, tell},
    page::{Face, INK, Page, PartId, SOFT, Then, block, id, symbol, text},
};

/// Who only taps the keys goes to the last window at once, and sees no tray.
pub const TAP: Duration = Duration::from_millis(90);
/// How dark the screen behind the tray is, and behind cards in the air.
const DARK: f32 = 0.38;
const DARKER: f32 = 0.62;
const DARKENS: (f32, f32) = (210.0, 29.0);
/// More at once are only confusing.
const MOST: usize = 3;
const LEAP: (f32, f32) = (260.0, 29.0);
/// An icon in place of a picture, and the one beside a name.
const LARGE: f32 = 48.0;
const SMALL: f32 = 16.0;
/// The bubble with the name of the chosen card.
const PLATE: f32 = 46.0;
const BADGE: f32 = 24.0;
const WIDEST: f32 = 420.0;
/// The shape of a card for a window without a picture, at 96 dpi.
const UNSEEN: (f32, f32) = (800.0, 500.0);

/// The line with the name of the chosen window above the desktops, and a desktop.
const TITLE: f32 = 44.0;
/// So much of a picture's title gives way to the button that closes the window.
const CLOSE: f32 = 32.0;
const DESK: (f32, f32) = (132.0, 34.0);
const DESK_GAP: f32 = 8.0;
/// So narrow that only the start of its name can be read, but it can still be hit.
const DESK_LEAST: f32 = 46.0;

/// The line with the number of the page and its two buttons, and how wide they are.
const PAGER: f32 = 32.0;
const PAGES: f32 = 118.0;

/// A window on the tray. What is known of it stays as it was when the tray came.
struct Tile {
    app: Option<AppKey>,
    title: String,
    size: Option<(f32, f32)>,
}

/// The windows to choose from.
pub struct Tray {
    pub switch: Switch,
    pub show: Show,
    tiles: Vec<(WindowId, Tile)>,
    laid: Laid,
    /// Left of the tiles, as the tray is never narrower than the bar.
    left: f32,
    size: (f32, f32),
    /// So many windows are shown at once.
    most: usize,
    /// How far the wheel has turned since it last did something.
    wheel: i32,
    /// The window whose picture the pointer is on, which can be closed there.
    over: Option<WindowId>,
    /// What there is besides the windows, while all of them are shown.
    around: Option<Around>,
}

struct Around {
    desktops: Desktops,
    /// The window in use when it began.
    front: Option<WindowId>,
    /// Another one is, since the last look.
    other: bool,
}

/// What happened since the last look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AroundNow {
    Same,
    /// Another desktop is seen, or one was made, closed or named.
    Desktops,
    /// The user went on elsewhere.
    Left,
}

impl Around {
    fn look(&mut self, desktops: Desktops, front: Option<WindowId>, still: impl Fn(WindowId) -> bool) -> AroundNow {
        if desktops != self.desktops {
            // Each has a window of its own in use.
            (self.front, self.other) = (front, false);
            self.desktops = desktops;
            return AroundNow::Desktops;
        }
        if front == self.front || !self.front.is_some_and(still) {
            // One that was closed leaves another one in use.
            (self.front, self.other) = (front, false);
            return AroundNow::Same;
        }
        // On the way to another desktop this is known a moment before that.
        if std::mem::replace(&mut self.other, true) { AroundNow::Left } else { AroundNow::Same }
    }
}

impl Tray {
    fn new(switch: Switch, show: Show, around: Option<Around>) -> Self {
        let (tiles, laid) = (Vec::new(), Laid::default());
        Self { switch, show, tiles, laid, left: 0.0, size: (0.0, 0.0), most: usize::MAX, wheel: 0, over: None, around }
    }

    /// `beside`: the window whose card is next to the chosen one, going there.
    pub fn turn(&mut self, turn: Turn, beside: impl FnOnce(Way) -> Option<WindowId>) {
        let (first, most) = (self.sheet().shown.start, self.most);
        match turn {
            // Held down, Alt+Tab goes round and round. Win+Tab stops at the end, as that of Windows.
            Turn::On { back, again } => self.switch.step(back, again && self.shows_all()),
            Turn::Page { back } => self.switch.turn_page(back, false, most),
            // They go around, and the chosen one is in the middle: one after the other.
            Turn::Toward(way) if self.show == Show::All(WinTab::Planets) => self.switch.step(goes_back(way), false),
            Turn::Toward(way) if self.shows_all() => match beside(way) {
                Some(window) => _ = self.switch.choose(window),
                None if matches!(way, Way::Left | Way::Right) => {
                    self.switch.turn_page(goes_back(way), true, most);
                }
                None => {}
            },
            Turn::Toward(way) => self.switch.toward(way, &self.laid, first),
            _ => {}
        }
    }

    /// The wheel turned so far. With many windows it turns the pages, and cards that come one
    /// after the other go on.
    pub fn wheel(&mut self, far: i16) -> Option<Turn> {
        self.wheel += i32::from(far);
        if self.wheel.abs() < 120 {
            return None;
        }
        // One at a time, however fast.
        let back = std::mem::take(&mut self.wheel) > 0;
        if self.is_tray() || self.shows_all() {
            return (self.sheet().pages > 1).then_some(Turn::Page { back });
        }
        Some(Turn::On { back, again: false })
    }

    /// Whether the dock itself shows the windows, and no cards do.
    pub fn is_tray(&self) -> bool {
        self.show == Show::Turns(AltTab::Tray)
    }

    /// How dark the screen gets.
    pub fn darkens(&self) -> f32 {
        if self.is_tray() { DARK } else { DARKER }
    }

    /// Whether all windows are shown at once.
    pub fn shows_all(&self) -> bool {
        matches!(self.show, Show::All(_))
    }

    /// Leaves out the windows that are not `there` any more. Returns whether it goes on.
    pub fn keep(&mut self, there: &[WindowId]) -> bool {
        self.switch.keep(|window| there.contains(&window))
    }

    /// Looks what happened besides, while all windows are shown.
    pub fn look_around(&mut self) -> AroundNow {
        let still = |window| exists(window) && is_there(window) && !is_minimised(window);
        self.around.as_mut().map_or(AroundNow::Same, |around| around.look(Desktops::read(), front(), still))
    }

    /// Whether it was on the screen.
    pub fn is_shown(&self) -> bool {
        self.size.0 > 0.0
    }

    /// Which of the windows are shown.
    pub fn sheet(&self) -> Sheet {
        self.switch.sheet(self.most)
    }

    pub fn is_laid(&self) -> bool {
        let known = self.tiles.iter().map(|(window, _)| window);
        // One without windows has its size all the same.
        self.size.0 > 0.0 && known.eq(&self.switch.windows()[self.sheet().shown])
    }

    /// Reads what its windows are called and look like, and lays them out in `room`. The bar is
    /// this `wide`.
    fn lay(&mut self, content: &Content, thumbnails: &Thumbnails, room: (f32, f32), wide: f32) {
        let mut known = std::mem::take(&mut self.tiles);
        self.most = match self.show {
            Show::All(style) => most(style),
            Show::Turns(_) if self.is_tray() => fits((room.0, room.1 - PAGER)),
            Show::Turns(_) => usize::MAX,
        };
        let sheet = self.sheet();
        for window in &self.switch.windows()[sheet.shown.clone()] {
            let tile = known.iter().position(|(id, _)| id == window).map(|at| known.swap_remove(at).1);
            let tile = tile.unwrap_or_else(|| Tile {
                app: content.item_of(*window).and_then(|item| item.app().cloned()),
                title: title(*window),
                size: thumbnails.size(*window),
            });
            self.tiles.push((*window, tile));
        }
        let sizes: Vec<_> = self.tiles.iter().map(|(_, tile)| tile.size).collect();
        if self.shows_all() {
            self.size = (wide.max(WIDEST + 2.0 * EDGE).min(room.0), TITLE + DESK.1 + EDGE);
            return;
        }
        let pager = if sheet.pages > 1 { PAGER } else { 0.0 };
        self.laid = lay(&sizes, (room.0, room.1 - pager));
        self.size = (self.laid.size.0.max(wide), self.laid.size.1 + pager);
        self.left = (self.size.0 - self.laid.size.0) / 2.0;
    }

    /// How large the pictures of its windows are, for cards in the air.
    pub fn sizes(&self, scale: f32) -> Vec<(WindowId, (f32, f32))> {
        let size = |tile: &Tile| tile.size.filter(|(w, h)| *w > 0.0 && *h > 0.0);
        let unseen = (UNSEEN.0 * scale, UNSEEN.1 * scale);
        self.tiles.iter().map(|(window, tile)| (*window, size(tile).unwrap_or(unseen))).collect()
    }

    /// What its windows are called, for the cards.
    pub fn names(&self, content: &Content) -> Vec<Name> {
        let icon = |tile: &Tile| tile.app.as_ref().and_then(|app| content.icon_of(app));
        self.tiles.iter().map(|(_, tile)| Name { icon: icon(tile), title: tile.title.clone() }).collect()
    }

    /// `width`: how wide a text is in this size and weight.
    pub fn page(&self, width: &mut dyn FnMut(&str, f32, u16) -> f32) -> Page {
        if let Some(around) = &self.around {
            return self.desks(&around.desktops, width);
        }
        if !self.is_tray() {
            return self.name(width);
        }
        let mut page = Page {
            size: (self.size.0, self.size.1 + HEIGHT),
            grows: true,
            first: self.switch.chosen().map(|window| id(("switch", window))),
            keeps: Some(id("switch")),
            ..Page::default()
        };
        for (n, (window, tile)) in self.tiles.iter().enumerate() {
            let (window, x) = (*window, self.left);
            let [l, t, r, b] = self.laid.tiles[n];
            let whole = page.put(("switch", window), [l + x, t, r + x, b], Face::Area);
            // A pointer that rests there chooses nothing, only a click does.
            whole.quiet = true;
            whole.does(move |content| {
                content.wants.window = Some(window);
                Then::Stay
            });
            let icon = |app: &AppKey| Face::Icon(app.clone());
            let mut name = l + x + EDGE + 2.0;
            if let Some(app) = &tile.app {
                let top = t + (NAME - SMALL) / 2.0;
                page.put(("switch icon", window), [name, top, name + SMALL, top + SMALL], icon(app));
                name += SMALL + 7.0;
            }
            let closes = self.over == Some(window);
            let end = r + x - if closes { CLOSE } else { EDGE };
            let title = text(&tile.title, 12.0, 400, INK, end - name, Align::Left);
            page.put(("switch name", window), [name, t, end, t + NAME], title);
            if closes {
                let cross = [end, t + 1.0, r + x - 3.0, t + NAME - 1.0];
                page.put(("switch close", window), cross, symbol('\u{E711}', 10.0, INK)).does(move |_| {
                    close(window);
                    // The others can still be chosen.
                    Then::Stay
                });
            }
            let [l, t, r, b] = self.laid.picture(n);
            let (x, y) = ((l + r) / 2.0 + x, (t + b) / 2.0);
            let (face, (w, h)) = match (tile.size, &tile.app) {
                (Some((w, h)), _) if w > 0.0 && h > 0.0 => {
                    let fit = ((r - l) / w).min((b - t) / h).min(1.0);
                    (Face::Window(window), (w * fit, h * fit))
                }
                (_, Some(app)) => (icon(app), (LARGE.min(b - t), LARGE.min(b - t))),
                _ => continue,
            };
            page.put(("switch picture", window), [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0], face);
        }
        let (wide, low) = (self.size.0, self.laid.size.1);
        self.pager(&mut page, (wide - PAGES) / 2.0, low - EDGE / 2.0);
        page
    }

    /// The pointer is on these pictures now. Returns whether that shows.
    pub fn point(&mut self, on: impl Fn(PartId) -> bool) -> bool {
        let over = self.tiles.iter().map(|(window, _)| *window).find(|window| on(id(("switch", *window))));
        over != replace(&mut self.over, over)
    }

    /// Which page of the windows this is, if there are several, and buttons to turn them.
    fn pager(&self, page: &mut Page, l: f32, t: f32) {
        let Sheet { page: at, pages, .. } = self.sheet();
        if pages < 2 {
            return;
        }
        let (b, r) = (t + PAGER - 4.0, l + PAGES);
        let says = format!("{} / {pages}", at + 1);
        page.put(("page of", at), [l + 30.0, t, r - 30.0, b], text(&says, 12.5, 600, INK, PAGES - 60.0, Align::Middle));
        for (back, l, sign) in [(true, l, '\u{E76B}'), (false, r - 30.0, '\u{E76C}')] {
            page.put(("page to", back), [l, t, l + 30.0, b], block(10.0, [1.0, 1.0, 1.0, 0.08])).does(move |_| {
                tell(News::Key(KeySignal::Switch(Turn::Page { back })));
                Then::Stay
            });
            page.put(("page sign", back), [l, t, l + 30.0, b], symbol(sign, 10.0, INK));
        }
    }

    fn chosen(&self) -> Option<&Tile> {
        self.tiles.iter().find(|(window, _)| Some(*window) == self.switch.chosen()).map(|(_, tile)| tile)
    }

    /// What the chosen one is called, and below that the desktops. The windows are in the air.
    fn desks(&self, all: &Desktops, width: &mut dyn FnMut(&str, f32, u16) -> f32) -> Page {
        let (wide, tall) = self.size;
        let mut page = Page { size: (wide, tall + HEIGHT), grows: true, keeps: Some(id("switch")), ..Page::default() };
        let none = say("Không có cửa sổ nào ở đây", "No windows here");
        let (window, tile) = (self.switch.chosen(), self.chosen());
        let (app, title) = tile.map_or((None, none), |tile| (tile.app.as_ref(), tile.title.as_str()));
        let before = if app.is_some() { BADGE + 10.0 } else { 0.0 };
        // The pages are to the right of it.
        let room = if self.sheet().pages > 1 { wide - 2.0 * (PAGES + 2.0 * EDGE) } else { WIDEST };
        let long = (width(title, 14.0, 500) + 1.0).min(room.min(WIDEST) - before);
        self.pager(&mut page, wide - PAGES - EDGE, (TITLE - PAGER) / 2.0 + 2.0);
        let mut x = (wide - before - long) / 2.0;
        if let Some(app) = app {
            let top = (TITLE - BADGE) / 2.0;
            page.put(("switch icon", window), [x, top, x + BADGE, top + BADGE], Face::Icon(app.clone()));
            x += before;
        }
        let ink = if tile.is_some() { INK } else { SOFT };
        page.put(("switch name", window), [x, 0.0, x + long, TITLE], text(title, 14.0, 500, ink, long, Align::Left));

        let (count, plus) = (all.all.len(), DESK.1 + DESK_GAP);
        let free = wide - 2.0 * EDGE - plus;
        let most = ((free / (DESK_LEAST + DESK_GAP)) as usize).max(1);
        let shown = around(all.at, count, most);
        let each = (free / shown.len() as f32 - DESK_GAP).min(DESK.0);
        let mut l = (wide - shown.len() as f32 * (each + DESK_GAP) - plus + DESK_GAP) / 2.0;
        let (t, b) = (TITLE, TITLE + DESK.1);
        for n in shown {
            let (r, here, desktops) = (l + each, n == all.at, all.clone());
            let face = block(10.0, [1.0, 1.0, 1.0, if here { 0.24 } else { 0.08 }]);
            page.put(("desk", n), [l, t, r, b], face).does(move |_| {
                desktops.go(n);
                Then::Stay
            });
            // Only the one that is seen can be closed: Windows has no other way.
            let closes = here && count > 1 && each > 90.0;
            let end = if closes { r - 28.0 } else { r - 10.0 };
            let name = all.all[n].name.clone().unwrap_or_else(|| format!("{} {}", say("Màn hình", "Desktop"), n + 1));
            let name = if each < 80.0 { (n + 1).to_string() } else { name };
            let name = text(
                name,
                12.5,
                if here { 600 } else { 400 },
                if here { INK } else { SOFT },
                end - l - 10.0,
                Align::Middle,
            );
            page.put(("desk name", n), [if closes { l + 28.0 } else { l + 10.0 }, t, end, b], name);
            if closes {
                let cross = [r - 27.0, t + 5.0, r - 3.0, b - 5.0];
                page.put("desk cross", cross, symbol('\u{E711}', 9.5, SOFT)).does(|_| {
                    desktops::close();
                    Then::Stay
                });
            }
            l = r + DESK_GAP;
        }
        page.put("desk plus", [l, t, l + DESK.1, b], block(10.0, [1.0, 1.0, 1.0, 0.08])).does(|_| {
            desktops::add();
            Then::Stay
        });
        page.put("desk plus sign", [l, t, l + DESK.1, b], symbol('\u{E710}', 12.0, INK));
        page
    }

    /// Only what the chosen one is called: the windows are cards in the air.
    fn name(&self, width: &mut dyn FnMut(&str, f32, u16) -> f32) -> Page {
        let chosen = self.chosen();
        let (app, title) = chosen.map_or((None, ""), |tile| (tile.app.as_ref(), &tile.title));
        let left = 12.0 + if app.is_some() { BADGE + 10.0 } else { 4.0 };
        let long = (width(title, 14.0, 500) + 1.0).min(WIDEST);
        let mut page = Page { size: (left + long + 18.0, PLATE), keeps: Some(id("switch")), ..Page::default() };
        let window = self.switch.chosen();
        if let Some(app) = app {
            let top = (PLATE - BADGE) / 2.0;
            let place = [12.0, top, 12.0 + BADGE, top + BADGE];
            page.put(("switch icon", window), place, Face::Icon(app.clone()));
        }
        let title = text(title, 14.0, 500, INK, long, Align::Left);
        page.put(("switch name", window), [left, 0.0, left + long, PLATE], title);
        page
    }
}

/// Whether this leads to one before.
pub fn goes_back(way: Way) -> bool {
    matches!(way, Way::Left | Way::Up)
}

/// So many of `count` at most, with `at` among them, in the middle if it can be.
fn around(at: usize, count: usize, most: usize) -> std::ops::Range<usize> {
    let from = at.saturating_sub(most / 2).min(count.saturating_sub(most));
    from..count.min(from + most)
}

impl Content {
    /// Somebody wants another window. Returns whether there is one. For tests: `only` the
    /// windows of this process.
    pub fn begin_switch(&mut self, back: bool, only: Option<u32>) -> bool {
        let order = self.in_order(only, |_| true);
        let show = Show::Turns(self.config.alt_tab);
        self.panels.tray = Switch::new(order, self.front, back).map(|switch| Tray::new(switch, show, None));
        self.panels.tray.is_some()
    }

    /// Somebody wants to see all windows of this desktop. There may be none.
    pub fn begin_spread(&mut self, only: Option<u32>) {
        let around = Around { desktops: Desktops::read(), front: front(), other: false };
        let show = Show::All(self.config.win_tab);
        self.panels.tray = Some(Tray::new(Switch::all(self.in_order(only, is_there)), show, Some(around)));
    }

    /// The windows, the one used last first.
    fn in_order(&mut self, only: Option<u32>, counts: impl Fn(WindowId) -> bool) -> Vec<WindowId> {
        let counts = |window: &WindowId| only.is_none_or(|pid| process_of(*window) == pid) && counts(*window);
        let all: Vec<_> = self.windows().into_iter().filter(counts).collect();
        self.used.order(&from_the_top(&all))
    }

    /// Other windows are there now. Returns whether the tray goes on.
    pub fn renew_tray(&mut self, only: Option<u32>) -> bool {
        let Some(mut tray) = self.panels.tray.take() else { return false };
        let goes = if tray.shows_all() {
            tray.switch.renew(&self.in_order(only, is_there));
            true
        } else {
            tray.keep(&self.windows())
        };
        self.panels.tray = Some(tray);
        goes
    }

    /// Lays the windows out on the tray, if that was not done yet or one is gone.
    pub fn lay_tray(&mut self, thumbnails: &Thumbnails) {
        let Some(mut tray) = self.panels.tray.take() else { return };
        if !tray.is_laid() {
            let (room, bar) = (self.panels.room(), self.scene.widest().1 * 2.0);
            tray.lay(self, thumbnails, room, bar);
        }
        self.panels.tray = Some(tray);
    }
}

/// What lies between the dock and the windows meanwhile.
#[derive(Default)]
pub struct Stage {
    veil: Option<(Pane, Film, Spring)>,
    /// Made before anything moves, and used again and again.
    spare: Vec<Pane>,
    /// The last one is the one that was chosen last.
    leaps: Vec<Leap>,
    last: Option<Instant>,
    /// The windows as cards, and what hides that the chosen one is there already.
    deck: Option<Deck>,
    cover: Option<Cover>,
    /// The desktop in place of the windows, which are all in the air, and how much of it is there.
    backdrop: Option<(Pane, Thumbnails, f32)>,
    /// The cards that have landed, until there is time to clear them away.
    old: Option<Deck>,
}

/// What was above a window until now, so that it is not seen twice.
type Cover = (Thumbnails, Pane, Rect);

/// The chosen window on its way from the tray to its place.
struct Leap {
    cover: Option<Cover>,
    picture: Thumbnails,
    window: WindowId,
    place: [Spring; 4],
    pane: (Pane, Rect),
}

impl Stage {
    pub fn any(&self) -> bool {
        !self.leaps.is_empty()
            || self.deck.is_some()
            || self.veil.as_ref().is_some_and(|(_, _, dark)| dark.x > 0.0 || dark.target > 0.0)
    }

    /// Everything is as if nothing had been there.
    pub fn stop(&mut self) {
        *self = Self::default();
    }

    /// What is on its way is there.
    pub fn land(&mut self) {
        while !self.leaps.is_empty() {
            self.end(0);
        }
        self.sweep_up();
    }

    /// The cards are gone from the screen.
    fn sweep_up(&mut self) {
        // This goes first: the card has to hide that.
        if let Some((_, below, _)) = self.cover.take() {
            below.hide();
            self.spare.push(below);
        }
        if let Some(deck) = self.deck.take() {
            deck.hide();
            self.old = Some(deck);
        }
        self.take_backdrop();
    }

    fn take_backdrop(&mut self) {
        if let Some((pane, pictures, _)) = self.backdrop.take() {
            pane.hide();
            drop(pictures);
            shade(&pane, 1.0);
            self.spare.push(pane);
        }
    }

    /// Puts the desktop above all windows, not to be seen yet.
    fn put_backdrop(&mut self, place: Rect) {
        let Some((veil, desktop)) = self.veil.as_ref().map(|(veil, ..)| veil.0).zip(wallpaper()) else { return };
        // It may reach over several screens.
        let Some(all) = seen_at(desktop) else { return };
        let made = self.pane(place, veil).map(|pane| {
            shade(&pane, 0.0);
            let mut pictures = Thumbnails::new(pane.0);
            let rect = Rect { l: all.l - place.l, t: all.t - place.t, r: all.r - place.l, b: all.b - place.t };
            let cut = Rect { l: 0, t: 0, r: place.width(), b: place.height() };
            pictures.show(&[Place { cut, ..Place::whole(desktop, rect) }]);
            (pane, pictures, 0.0)
        });
        self.backdrop = made.inspect_err(|e| log!("switch: the windows stay in sight: {e}")).ok();
    }

    /// Clears away the cards of the last time. Takes longer than a frame, so it waits until
    /// nothing moves.
    pub fn tidy(&mut self, device: &Device) {
        if !self.any() && self.old.take().is_some() {
            device.trim();
        }
    }

    /// Lays the windows of the tray out as cards.
    pub fn deal(&mut self, table: Table, tray: &Tray, side: f32) {
        if let Some((_, below, _)) = self.cover.take() {
            below.hide();
            self.spare.push(below);
        }
        if !tray.shows_all() {
            self.take_backdrop();
        } else if self.backdrop.is_none() {
            self.put_backdrop(table.place);
        }
        let old = self.deck.take().or_else(|| self.old.take());
        let shown = tray.sheet().shown;
        let sizes = tray.sizes(table.scale);
        let made = Deck::deal(table, &sizes, tray.switch.at() - shown.start, side, old);
        self.deck = made.inspect_err(|e| log!("switch: no cards: {e}")).ok();
    }

    /// The cards somebody chooses from.
    pub fn deck(&mut self) -> Option<&mut Deck> {
        self.deck.as_mut().filter(|deck| !deck.leaves())
    }

    /// Nobody chooses any more: the card of `window` flies to where that is, and the others go.
    /// Call it before the window comes to the front. The rest as in `leap`.
    pub fn leave(&mut self, window: Option<WindowId>, above: &[WindowId], under: HWND, monitor: Rect) {
        let place = Rect { b: monitor.b - 1, ..monitor };
        let to = window.and_then(seen_at).filter(|to| to.intersects(place));
        // The desktop hides all of them already.
        if let (Some(window), Some(to), None) = (window, to, &self.backdrop) {
            let cover = self.hide(window, to.within(place), above, under);
            self.cover = cover.inspect_err(|e| log!("switch: a window is seen too soon: {e}")).ok().flatten();
        }
        if let Some(deck) = &mut self.deck {
            deck.leave(window.filter(|_| to.is_some()));
        }
    }

    /// Covers this part of the screen, where `window` is, with what is `above` it until now.
    fn hide(&mut self, window: WindowId, hidden: Rect, above: &[WindowId], under: HWND) -> Result<Option<Cover>> {
        // What is below what darkens the screen has to stay as dark as the rest.
        let veil = self.veil.as_ref().map(|(veil, ..)| veil.0);
        let above = above.iter().take_while(|other| **other != window);
        let mut above: Vec<_> = above.filter_map(|other| Some((*other, seen_at(*other)?))).collect();
        above.retain(|(_, at)| at.intersects(hidden));
        if above.is_empty() {
            return Ok(None);
        }
        let below = self.pane(hidden, veil.unwrap_or(under))?;
        let mut pictures = Thumbnails::new(below.0);
        // Windows draws the last one on top.
        for (other, at) in above.into_iter().rev() {
            cover_with(&mut pictures, &below, other, at, hidden);
        }
        Ok(Some((pictures, below, hidden)))
    }

    /// The leap `at` is over. Returns whose it was.
    fn end(&mut self, at: usize) -> WindowId {
        let Leap { cover, picture, window, pane: (pane, _), .. } = self.leaps.remove(at);
        // This goes first: what flies has to hide that.
        if let Some((_, below, _)) = cover {
            below.hide();
            self.spare.push(below);
        }
        pane.hide();
        drop(picture);
        self.spare.push(pane);
        window
    }

    /// Makes what is needed for the next change while nothing moves yet: it takes longer than a
    /// frame the first time.
    pub fn prepare(&mut self, device: &Device, under: HWND, monitor: Rect) {
        while self.spare.len() < 2
            && let Ok(pane) = Pane::new()
        {
            self.spare.push(pane);
        }
        self.darken(None, device, under, monitor);
    }

    fn pane(&mut self, place: Rect, under: HWND) -> Result<Pane> {
        let pane = self.spare.pop().map_or_else(Pane::new, Ok)?;
        pane.put(place, under)?;
        Ok(pane)
    }

    /// Darkens the screen below the window `under` so much, or lets the light in again.
    pub fn darken(&mut self, on: Option<f32>, device: &Device, under: HWND, monitor: Rect) {
        // One row less than the screen: Windows would take it for a game.
        let place = Rect { b: monitor.b - 1, ..monitor };
        if self.veil.is_none() {
            let made = Pane::new().and_then(|pane| {
                shade(&pane, 0.0);
                Film::new(device, pane.0, place).map(|film| (pane, film, Spring::new(0.0, DARKENS.0, DARKENS.1)))
            });
            self.veil = made.inspect_err(|e| log!("switch: the screen stays bright: {e}")).ok();
        }
        if let Some((pane, _, dark)) = &mut self.veil {
            dark.target = on.unwrap_or(0.0);
            if on.is_some()
                && let Err(e) = pane.put(place, under)
            {
                log!("switch: the screen stays bright: {e}");
            }
        }
    }

    /// Has the picture of `window` fly from `from` to where the window is, and hides that it is
    /// there already. Call it before the window comes to the front. `above`: all windows from the
    /// top to the bottom.
    pub fn leap(&mut self, window: WindowId, from: Rect, above: &[WindowId], under: HWND, monitor: Rect) {
        let Some(to) = seen_at(window).filter(|to| to.intersects(monitor)) else { return };
        let place = Rect { b: monitor.b - 1, ..monitor };
        self.leaps.retain(|leap| leap.window != window);
        if self.leaps.len() == MOST {
            self.end(0);
        }
        let made = self.pane(place, under).and_then(|air| {
            let cover = self.hide(window, to.within(place), above, air.0)?;
            let mut springs = from.edges().map(|edge| Spring::new(edge, LEAP.0, LEAP.1));
            springs.iter_mut().zip(to.edges()).for_each(|(spring, edge)| spring.target = edge);
            let picture = Thumbnails::new(air.0);
            Ok(Leap { picture, window, place: springs, pane: (air, place), cover })
        });
        match made {
            Ok(mut leap) => {
                leap.show();
                self.leaps.push(leap);
            }
            Err(e) => log!("switch: a window comes without its flight: {e}"),
        }
    }

    /// Moves everything on. `beat`: from one frame to the next. `speed`: 1 is usual, and
    /// switching is `fast` times as fast as that.
    pub fn step(&mut self, now: Instant, beat: Duration, (speed, fast): (f32, f32), calm: bool) -> Option<Frame> {
        if !self.any() {
            self.last = None;
            return None;
        }
        let dt = self.last.replace(now).map_or(beat, |last| now - last).as_secs_f32() * speed;
        if let Some((pane, _, dark)) = &mut self.veil {
            let was = dark.x;
            // The spring is made for lengths, and this one goes from 0 to 1.
            if calm {
                dark.snap(dark.target);
            } else {
                let mut long = Spring { x: dark.x * 100.0, v: dark.v * 100.0, target: dark.target * 100.0, ..*dark };
                long.step_fast(dt, fast);
                (dark.x, dark.v) = (long.x / 100.0, long.v / 100.0);
            }
            if dark.x != was {
                shade(pane, dark.x);
            }
            if was > 0.0 && dark.target == 0.0 && dark.x <= 0.004 {
                dark.snap(0.0);
                pane.hide();
            }
        }
        let mut at = 0;
        while let Some(leap) = self.leaps.get_mut(at) {
            // All four, whatever the first one says.
            let flies = leap.place.iter_mut().fold(false, |flies, edge| edge.step_fast(dt, fast) | flies);
            if flies && !calm {
                leap.show();
                at += 1;
                continue;
            }
            // Those that still fly hide what is there now, and this one has just arrived.
            let there = self.end(at);
            let Some(place) = seen_at(there) else { continue };
            for (pictures, below, hidden) in self.leaps[at..].iter_mut().filter_map(|leap| leap.cover.as_mut()) {
                if place.intersects(*hidden) {
                    cover_with(pictures, below, there, place, *hidden);
                }
            }
        }
        let deck = self.deck.as_mut()?;
        let drawn = deck.step(now, beat, (speed, fast), calm);
        if let Some((pane, _, seen)) = &mut self.backdrop {
            let there = deck.backdrop();
            if *seen != there {
                shade(pane, there);
                *seen = there;
            }
        }
        if drawn.is_none() {
            self.sweep_up();
        }
        drawn
    }

    /// Whether anything still moves.
    pub fn moves(&self) -> bool {
        !self.leaps.is_empty()
            || self.deck.as_ref().is_some_and(Deck::moves)
            || self.veil.as_ref().is_some_and(|(_, _, dark)| dark.x != dark.target)
    }
}

impl Leap {
    fn show(&mut self) {
        let at = self.pane.1;
        let [l, t, r, b] = [0, 1, 2, 3].map(|n: usize| self.place[n].x.round() as i32);
        let rect = Rect { l: l - at.l, t: t - at.t, r: r - at.l, b: b - at.t };
        self.picture.show(&[Place::whole(self.window, rect)]);
    }
}

/// Puts the window `other`, which is `at` this place, on what hides `hidden`, above the rest.
fn cover_with(pictures: &mut Thumbnails, below: &Pane, other: WindowId, at: Rect, hidden: Rect) {
    let rect = Rect { l: at.l - hidden.l, t: at.t - hidden.t, r: at.r - hidden.l, b: at.b - hidden.t };
    if let Some(picture) = Picture::new(below.0.0 as WindowId, other) {
        pictures.put(picture, Place::whole(other, rect));
    }
}

fn shade(pane: &Pane, dark: f32) {
    let alpha = (dark.clamp(0.0, 1.0) * 255.0).round() as u8;
    // SAFETY: A live window of this thread.
    let _ = unsafe { SetLayeredWindowAttributes(pane.0, COLORREF(0), alpha, LWA_ALPHA) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_held_down_goes_round_with_alt_and_stops_with_windows() {
        let ends = |show, back| {
            let mut tray = Tray::new(Switch::all(vec![1, 2, 3]), show, None);
            [(); 4].map(|()| {
                tray.turn(Turn::On { back, again: true }, |_| None);
                tray.switch.chosen().unwrap()
            })
        };
        let (turns, all) = (Show::Turns(AltTab::Waves), Show::All(WinTab::Desk));
        assert_eq!((ends(turns, false), ends(turns, true)), ([2, 3, 1, 2], [3, 2, 1, 3]));
        assert_eq!((ends(all, false), ends(all, true)), ([2, 3, 3, 3], [1, 1, 1, 1]));
    }

    #[test]
    fn only_the_picture_the_pointer_is_on_can_be_closed() {
        let switch = Switch::new(vec![1, 2, 3], Some(1), false).unwrap();
        let mut tray = Tray::new(switch, Show::Turns(AltTab::Tray), None);
        let tile = || Tile { app: None, title: "Ghi chú".into(), size: Some((800.0, 600.0)) };
        tray.tiles = [1, 2, 3].map(|window| (window, tile())).into();
        tray.laid = lay(&[Some((800.0, 600.0)); 3], (1200.0, 700.0));
        let closes = |tray: &Tray| {
            let page = tray.page(&mut |text, _, _| text.len() as f32);
            let there = |window: &WindowId| page.parts.iter().any(|part| part.id == id(("switch close", *window)));
            [1, 2, 3].into_iter().filter(there).collect::<Vec<_>>()
        };
        assert!(closes(&tray).is_empty());
        assert!(tray.point(|part| part == id(("switch", 3 as WindowId))) && closes(&tray) == [3]);
        assert!(!tray.point(|part| part == id(("switch", 3 as WindowId))), "nothing changed");
        assert!(tray.point(|_| false) && closes(&tray).is_empty());
    }
}
