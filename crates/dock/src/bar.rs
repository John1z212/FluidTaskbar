//! The bar on the screen: one window that shows the glass and lets every click through, so its
//! shadow never gets in the way, and one exactly as large as the bar that takes the pointer
//! and shows nothing. Another one takes it over the bubble.

use std::{
    cell::Cell,
    mem::{replace, size_of},
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};

use dock_core::{
    apps::Ask,
    config::Hover,
    geometry::{HEIGHT, Rect, bar_rect},
    options::{Options, Skin, Slider},
    row::ItemKey,
    scenery::Show,
    widgets::Widget,
};
use dock_render::{Drawn, Glass, GlassParams, MARGIN, MELT, Name, Names, Sprites, UNCUT, reach_of};
use dock_system::{
    actions::switch_to,
    capture::{Capture, CaptureEvent},
    drop::{DropNews, DropWatch, carry, watch_drops},
    gpu::{Backdrop, Device},
    home::own_name,
    icons::Icon,
    log,
    thumbnails::Place,
    wallpaper::wallpaper,
    window_list::lay_on_top,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DWMWA_CLOAK, DWMWA_EXCLUDED_FROM_PEEK, DwmSetWindowAttribute},
            Gdi::{
                CombineRgn, CreateRectRgn, DeleteObject, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTOPRIMARY,
                MONITORINFO, MonitorFromPoint, RGN_OR, SetWindowRgn,
            },
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Controls::WM_MOUSELEAVE,
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::*,
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, Result, w},
};

use crate::{
    badges::Badges,
    content::Content,
    grip::{Button, Grip, LetGo, Press},
    news::{News, tell},
    page::{Face, PartId},
    panel_window::{PanelWindow, hear_leave, point, procedure},
    panels::Panel,
    samples::{Samples, Tile},
    sources::later,
};

/// Room above the bar for icons that rise or grow, and for names, at 96 dpi.
const ABOVE: f32 = 112.0;
/// How much farther a zoomed bar reaches on either side, at 96 dpi.
const ZOOM: f32 = 32.0;
/// The picture of the screen grows and shrinks in steps of this many pixels, so that most apps
/// come and go without a new one.
const STEP: i32 = 64;
/// While a panel is open so much is drawn beside it and the bar: the bar may grow. Once something needs
/// more, all of the monitor is drawn, see `is_cut`.
const ROOM: f32 = MARGIN + ZOOM;
/// The window ends this far below the top of the monitor: Windows takes one that covers
/// everything for a game.
const TOP: f32 = 24.0;
/// What Start needs above the bar, with its distance from both ends.
const START: f32 = 520.0 + 16.0 + 12.0;

/// Files rest this long on an app before its window shows.
const FILES_REST: Duration = Duration::from_millis(500);

/// How long one frame may spend on drawing texts for a panel that opens.
const TEXTS: Duration = Duration::from_micros(1500);

/// What a mouse button did.
#[derive(Clone, Debug, PartialEq)]
pub enum Did {
    Click {
        key: ItemKey,
        button: Button,
        ask: Ask,
        /// How far from the middle of the item, at 96 dpi.
        x: f32,
    },
    /// An icon was dragged; whether it stands in another place now.
    Drop(bool),
}

/// Where everything is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Layout {
    monitor: Rect,
    /// What the bar stands on.
    area: Rect,
    /// The bar at rest.
    bar: Rect,
    window: Rect,
    /// The part of the window that is drawn.
    view: Rect,
    scale: f32,
    /// See `Options::stand`.
    stand: (f32, f32),
}

/// What drawing one frame took.
#[derive(Clone, Copy, Debug)]
pub struct Frame {
    /// Since the frame before, if both belong to one movement.
    pub interval: Option<Duration>,
    pub drawn: Drawn,
}

impl Layout {
    /// `replace`: the bar takes the place of the taskbar instead of sitting above it.
    fn new(monitor: HMONITOR, replace: bool, options: &Options) -> Result<Self> {
        let mut info = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let (mut dpi, mut same) = (96, 96);
        // SAFETY: Valid outputs; `info` carries its size.
        unsafe {
            GetMonitorInfoW(monitor, &mut info).ok()?;
            GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut same)?;
        }
        let rect = |r: RECT| Rect { l: r.left, t: r.top, r: r.right, b: r.bottom };
        let area = rect(if replace { info.rcMonitor } else { info.rcWork });
        Ok(Self::on(rect(info.rcMonitor), area, dpi as f32 / 96.0, options))
    }

    fn on(monitor: Rect, area: Rect, dpi: f32, options: &Options) -> Self {
        let stand = options.stand();
        // No larger than Start fits above it.
        let largest = (monitor.height() as f32 / dpi / (START + HEIGHT + stand.0)).max(1.0);
        let scale = dpi * options[Slider::Size].min(largest);
        let bar = bar_rect(area, HEIGHT, stand, scale);
        let px = |v: f32| (v * scale).ceil() as i32;
        // As wide as the monitor: the bar grows and shrinks without a new window.
        let view = Rect { t: (bar.t - px(ABOVE)).max(monitor.t), b: (bar.b + px(MARGIN)).min(monitor.b), ..monitor };
        // High enough for any panel. What is not drawn costs nothing.
        let window = Rect { t: monitor.t + px(TOP), ..view };
        Self { monitor, area, bar, window, view, scale, stand }
    }

    /// The part of the screen the glass can show.
    fn behind(&self, hover: Hover, skin: &Skin) -> Rect {
        let zoom = if hover == Hover::Zoom { ZOOM } else { 0.0 };
        let near = self.bar.grown((reach_of(skin) * self.scale).ceil() as i32).within(self.monitor);
        let sides = ((near.l - self.monitor.l - (zoom * self.scale) as i32) / STEP * STEP).max(0);
        // An even number of rows: the glass is given half of them.
        let (t, b) = ((near.t - self.monitor.t) & !1, (near.b - self.monitor.t + 1) & !1);
        Rect {
            l: self.monitor.l + sides,
            r: self.monitor.r - sides,
            t: self.monitor.t + t,
            b: (self.monitor.t + b).min(self.monitor.b),
        }
    }

    /// What is drawn once a bubble stands `at` this place, with all of its shadow, if it is `view`
    /// now. No wider than needed: a panel is high, and Windows keeps three pictures of it all.
    fn with_shadow(&self, at: Rect, view: Rect) -> Rect {
        let all = at.grown((MARGIN * self.scale).ceil() as i32).within(self.monitor);
        let top = all.t.max(self.window.t);
        if top >= view.t && all.l >= view.l && all.r <= view.r {
            return view;
        }
        let near = self.bar.union(at).grown((ROOM * self.scale) as i32).within(self.monitor);
        let near = if view == self.view { near } else { near.union(view) };
        Rect { l: near.l, r: near.r, t: top.min(view.t), ..view }
    }

    /// Whether something at these places of the `view` goes past its sides.
    fn is_cut(&self, view: Rect, mut edges: impl Iterator<Item = (f32, f32)>) -> bool {
        let (left, right) = (view.l > self.monitor.l, view.r < self.monitor.r);
        (left || right) && edges.any(|(l, r)| left && l < 0.0 || right && r > view.width() as f32)
    }

    /// Pixels measured from the middle of the bar and its top at rest, on the screen.
    fn on_screen(&self, [l, t, r, b]: [f32; 4]) -> Rect {
        let (x, y) = (self.monitor.l + self.monitor.width() / 2, self.bar.t);
        Rect { l: x + l as i32, t: y + t as i32, r: x + r as i32, b: y + b as i32 }
    }

    /// The same place for a bar of another width at 96 dpi.
    fn fitted(self, width: f32) -> Self {
        Self { bar: bar_rect(self.area, width, self.stand, self.scale), ..self }
    }
}

/// The visual window and the input window. The first owns the second, which goes with it.
struct Windows(HWND, HWND);

impl Drop for Windows {
    fn drop(&mut self) {
        // SAFETY: Both belong to this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

pub struct Bar {
    replace: bool,
    layout: Layout,
    /// The part of the screen that is drawn. A bubble needs more than the bar.
    view: Rect,
    device: Device,
    glass: Glass,
    sprites: Sprites,
    /// How soft the glass is, and at which scale.
    frosted: (f32, f32),
    /// Its width at 96 dpi.
    width: f32,
    /// Where there is glass at rest.
    pieces: Vec<Rect>,
    /// The part of the screen that is captured, and the one that is enough once the bar has
    /// shrunk.
    region: Rect,
    region_due: Option<Rect>,
    /// The pictures of a larger one are still held.
    shrinks: bool,
    /// The part of the screen the wallpaper was read for.
    papered: Rect,
    /// Where the pointer is in the input window.
    pub pointer: Option<(f32, f32)>,
    /// What a button went down on.
    pressed: Option<Grip>,
    monitor: HMONITOR,
    /// The screen behind the bar. None if the glass shows the wallpaper only.
    capture: Option<Capture>,
    /// Whether the screen can be captured.
    capturing: bool,
    /// Since when the drop has been running by itself.
    demo: Option<Instant>,
    moving: bool,
    /// Something changed that no frame shows yet.
    dirty: bool,
    /// When the last frame was drawn, while things move.
    last: Option<Instant>,
    /// A bubble has gone since the graphics card last gave back what it does not need.
    trim_due: bool,
    // It needs the window of the panel, so it goes first.
    samples: Option<Samples>,
    pub panel: PanelWindow,
    /// Whether files can be left here now, and what hears of them.
    takes: Rc<Cell<[bool; 2]>>,
    _drops: [Option<DropWatch>; 2],
    /// Files are dragged over one of the windows.
    dragged: Option<bool>,
    /// What they rest on, and since when. `None` once its window was shown.
    under_files: Option<(ItemKey, Option<Instant>)>,
    /// After everything that draws into them.
    windows: Windows,
}

impl Bar {
    /// `live`: the glass shows the screen behind it and not only the wallpaper.
    pub fn new(replace: bool, live: bool, demo: bool, content: &mut Content) -> Result<Self> {
        let monitor = primary();
        let layout = Layout::new(monitor, replace, &content.config.options)?;
        let (windows, panel) = windows()?;
        let device = Device::for_monitor(monitor)?;
        let glass = Glass::new(&device, windows.0, (0, layout.view.t - layout.window.t), size(layout.view))?;
        let mut sprites = Sprites::new(&device)?;
        sprites.set_font(&content.config.options.font);
        sprites.set_ink(content.config.options.skin.ink.ink());
        content.forget_pictures();
        let width = content.arrange(&mut sprites, size(layout.monitor), layout.scale)?;
        let layout = layout.fitted(width);
        let region = layout.behind(content.config.hover, &content.config.options.skin);
        let takes = Rc::new(Cell::new([false; 2]));
        // Without them no files can be left here.
        let drops = [(windows.1, true), (panel, false)].map(|(window, bar)| {
            let takes = takes.clone();
            let hears = move |news| {
                tell(News::Files { bar, news });
                takes.get()[usize::from(bar)]
            };
            watch_drops(window, hears).inspect_err(|e| log!("dock: no files can be dropped here: {e}")).ok()
        });
        let mut bar = Self {
            replace,
            layout,
            view: layout.view,
            device,
            glass,
            sprites,
            frosted: (content.config.options[Slider::Frost], layout.scale),
            width,
            pieces: Vec::new(),
            region,
            region_due: None,
            shrinks: false,
            papered: region,
            pointer: None,
            pressed: None,
            monitor,
            capture: None,
            capturing: false,
            demo: demo.then(Instant::now),
            // It rises into its place.
            moving: true,
            dirty: false,
            last: None,
            trim_due: false,
            samples: None,
            panel: PanelWindow::new(panel),
            takes,
            _drops: drops,
            dragged: None,
            under_files: None,
            windows,
        };
        bar.pieces = bar.pieces_at(content);
        bar.place(true)?;
        // Live, the bar appears with the first picture, a moment later. Reading the wallpaper as
        // well would be the most expensive part of the start.
        bar.set_live(live, content)?;
        if bar.capture.is_none() {
            bar.show_wallpaper(content)?;
        }
        Ok(bar)
    }

    /// Has the glass show the screen or the wallpaper from now on.
    pub fn set_live(&mut self, live: bool, content: &Content) -> Result<()> {
        // Following a video would keep a processor that draws busy all the time.
        let live = live && !self.device.is_slow;
        if live == self.capture.is_some() {
            return Ok(());
        }
        if live {
            let on = |event| tell(News::Captured(event));
            self.capture = Some(Capture::start(&self.device, self.monitor, self.region, &self.seen(), on)?);
            return Ok(());
        }
        (self.capture, self.capturing) = (None, false);
        self.show_wallpaper(content)
    }

    /// Has the graphics card time every frame from now on.
    pub fn measure(&mut self) -> Result<()> {
        self.glass.measure()
    }

    /// Whether the bar still is on the main monitor, and drawn by a card if there is one: while its
    /// driver starts anew there is none.
    pub fn is_well_placed(&self) -> bool {
        let has_card = || Device::each(self.monitor).next().is_some_and(|device| !device.is_slow);
        self.monitor == primary() && !(self.device.is_slow && has_card())
    }

    /// The monitor or its work area may have changed, or the wallpaper has. Returns whether the
    /// dock lies elsewhere now.
    pub fn relayout(&mut self, content: &mut Content, repainted: bool) -> Result<bool> {
        let layout = Layout::new(self.monitor, self.replace, &content.config.options)?.fitted(self.width);
        let moved = layout != self.layout;
        if moved {
            self.layout = layout;
            content.panels.forget();
            self.samples = None;
            self.panel.hide();
            self.see(layout.view)?;
        }
        self.arrange(content)?;
        // The capture sends a picture of the new place by itself.
        if !self.is_live() && (moved || repainted) {
            self.show_wallpaper(content)?;
        }
        self.place(true)?;
        Ok(moved)
    }

    /// Something on the bar came, went or changed its size.
    pub fn arrange(&mut self, content: &mut Content) -> Result<()> {
        let Layout { monitor, scale, bar, .. } = self.layout;
        self.width = content.arrange(&mut self.sprites, size(monitor), scale)?;
        self.layout = self.layout.fitted(self.width);
        self.want_region(content)?;
        self.wake();
        let pieces = self.pieces_at(content);
        let same = pieces == replace(&mut self.pieces, pieces.clone()) && bar == self.layout.bar;
        if same { Ok(()) } else { self.place(false) }
    }

    fn pieces_at(&self, content: &Content) -> Vec<Rect> {
        let ((all, count), bar) = (content.scene.pieces(true), self.layout.bar);
        if count == 1 && !content.scene.is_split() {
            return vec![bar];
        }
        all[..count].iter().map(|[l, r]| Rect { b: bar.b, ..self.layout.on_screen([*l, 0.0, *r, 0.0]) }).collect()
    }

    /// The pieces of glass it stands on when it is up.
    pub fn pieces(&self) -> &[Rect] {
        &self.pieces
    }

    /// The widgets know something new. Returns whether that changed the bar.
    pub fn follow_widgets(&mut self, content: &mut Content) -> Result<bool> {
        let changed = content.have_faces_changed(&mut self.sprites);
        if changed {
            self.arrange(content)?;
        }
        Ok(changed)
    }

    /// Files are dragged over the bar or the bubble. Returns those that were left there, and
    /// where on the bar.
    pub fn hear_files(&mut self, bar: bool, news: DropNews) -> Option<(Vec<PathBuf>, Option<f32>)> {
        let Rect { l, t, .. } = self.layout.bar;
        let here = |(x, y): (i32, i32)| ((x - l) as f32, (y - t) as f32);
        let (at, pins) = match news {
            DropNews::Files(files, at) => return Some((files, bar.then(|| self.centred(here(at)).0))),
            DropNews::Over(at, pins) => (at, pins),
        };
        self.dragged = at.map(|_| pins);
        // Windows says nothing else about the pointer meanwhile.
        if bar {
            self.pointer = at.map(here);
        }
        None
    }

    /// Shows the window of the app on which files rest, so that they can be left there.
    fn follow_files(&mut self, content: &mut Content, now: Instant) {
        let x = self.pointer.map(|at| self.centred(at).0);
        content.leaves = self.dragged.and_then(|pins| content.leaves(pins, x));
        self.takes.set([content.leaves(false, None).is_some(), content.leaves.is_some()]);
        // What is to be pinned is not for a window.
        let over = content.scene.over().filter(|_| self.dragged == Some(false));
        if self.under_files.as_ref().map(|(key, _)| key) != over {
            self.under_files = over.map(|key| (key.clone(), Some(now)));
        } else if let Some((key, since)) = &mut self.under_files
            && since.take_if(|since| now - *since > FILES_REST).is_some()
        {
            content.show_app(key);
        }
    }

    /// Whether the font of the dock was not there and is now.
    pub fn font_came(&self) -> bool {
        self.sprites.font_came()
    }

    /// Fonts came or went: everything is written anew.
    pub fn renew_fonts(&mut self, content: &mut Content) -> Result<()> {
        self.sprites.renew_fonts();
        content.badges = Badges::default();
        self.restyle(content)
    }

    /// The user changed the look or the ways of the dock.
    pub fn restyle(&mut self, content: &mut Content) -> Result<()> {
        let options = &content.config.options;
        if self.sprites.set_font(&options.font) {
            content.badges = Badges::default();
        }
        self.sprites.set_ink(options.skin.ink.ink());
        let layout = Layout::new(self.monitor, self.replace, options)?.fitted(self.width);
        let frosted = (options[Slider::Frost], layout.scale);
        if frosted != replace(&mut self.frosted, frosted) {
            self.glass.frost(frosted.0, frosted.1);
        }
        content.scene.set_hover(content.config.hover);
        let was = replace(&mut self.layout, layout);
        // The bubble stays open, and may reach above what the bar needs.
        let now = if self.panel.at.is_some() { self.view } else { layout.view };
        let view = Rect { t: layout.view.t.min(now.t), l: now.l, r: now.r, ..layout.view };
        if (was.window, self.view) != (layout.window, view) {
            self.see(view)?;
        }
        self.arrange(content)?;
        self.dirty = true;
        if was == self.layout { Ok(()) } else { self.place(false) }
    }

    /// Draws into this part of the screen from the next frame on.
    fn see(&mut self, view: Rect) -> Result<()> {
        (self.view, self.dirty) = (view, true);
        self.glass.place((view.l - self.layout.window.l, view.t - self.layout.window.t), size(view))
    }

    /// Looks at the part of the screen that the bar and the bubble can show.
    fn want_region(&mut self, content: &Content) -> Result<()> {
        let (Layout { monitor, scale, .. }, skin) = (self.layout, &content.config.options.skin);
        let mut region = self.layout.behind(content.config.hover, skin);
        if let Some(place) = content.panels.bubble.stands_at() {
            let near = self.layout.on_screen(place).grown((reach_of(skin) * scale).ceil() as i32).within(monitor);
            let step = |v: i32| v / STEP * STEP;
            let (l, r) = (monitor.l + step(near.l - monitor.l), monitor.r - step(monitor.r - near.r));
            region = region.union(Rect { l, r, t: monitor.t + step(near.t - monitor.t), b: region.b });
        }
        if self.region.union(region) == self.region {
            // Something still needs the larger one while it shrinks.
            self.region_due = (region != self.region).then_some(region);
            return Ok(());
        }
        self.look_at(region, content)
    }

    /// Opens a panel or goes over to it.
    pub fn open_panel(&mut self, content: &mut Content, panel: Panel) -> Result<()> {
        content.open_panel(panel, &mut self.sprites, &self.panel.pictures);
        self.fit(content)
    }

    /// Something on the open panel changed.
    pub fn refresh_panel(&mut self, content: &mut Content) -> Result<()> {
        content.refresh_panel(&mut self.sprites, &self.panel.pictures);
        self.fit(content)
    }

    /// Closes the panel. `back` gives the keyboard to the window that had it.
    pub fn close_panel(&mut self, content: &mut Content, back: bool) -> Result<()> {
        content.panels.close();
        if let Some(window) = content.front.filter(|id| *id != 0 && back && self.panel.has_keys()) {
            switch_to(window);
        }
        self.fit(content)
    }

    /// Puts the bubble's own window where the bubble comes to rest, and draws a part of the
    /// screen that holds it.
    fn fit(&mut self, content: &Content) -> Result<()> {
        self.wake();
        if let Some(place) = content.panels.bubble.stands_at() {
            let at = self.layout.on_screen(place);
            // The bar goes on hearing what is done to it.
            let at = Rect { b: at.b.min(self.layout.bar.t), ..at };
            self.panel.place(at, content.panels.wants_keys(), content.panels.comes_first())?;
            let view = self.layout.with_shadow(at, self.view);
            if view != self.view {
                self.see(view)?;
            }
        } else if !self.panel.pictures.any() {
            // Pictures of windows stay until the bubble has closed over them.
            self.panel.hide();
        }
        self.want_region(content)
    }

    /// Follows the pointer from app to app while their windows show.
    pub fn follow_hover(&mut self, content: &mut Content, now: Instant) -> Result<()> {
        self.follow_files(content, now);
        if self.dragged.is_some() {
            return Ok(());
        }
        let next = content.hovering(self.panel.hovered).or_else(|| content.panel_due(now));
        self.panel.pictures.peek(content.panels.peeks());
        if content.name_item(&mut self.sprites) {
            self.wake();
        }
        match next {
            Some(panel) => self.open_panel(content, panel),
            // `panel_due` may have closed it.
            None if self.panel.at.is_some() && !content.panels.bubble.is_open() => self.fit(content),
            None => Ok(()),
        }
    }

    /// The windows that show something.
    fn seen(&self) -> [HWND; 2] {
        [self.windows.0, self.panel.hwnd]
    }

    fn look_at(&mut self, region: Rect, content: &Content) -> Result<()> {
        self.shrinks = self.capturing && region.width() * region.height() < self.region.width() * self.region.height();
        (self.region, self.region_due) = (region, None);
        if let Some(capture) = &self.capture {
            capture.set_region(region);
        }
        if self.is_live() || !self.glass.prepared() || self.papered.union(region) == self.papered {
            return Ok(());
        }
        self.show_wallpaper(content)
    }

    pub fn take_icon(&mut self, content: &mut Content, name: u64, icon: Option<Icon>) -> Result<()> {
        if content.take_icon(&mut self.sprites, name, icon)? {
            self.glass.forget();
            self.wake();
        }
        Ok(())
    }

    /// Something happened to the picture of the screen.
    pub fn captured(&mut self, event: CaptureEvent, content: &Content) -> Result<()> {
        let Some(capture) = &self.capture else { return Ok(()) };
        match event {
            CaptureEvent::Changed => {
                if let Some(picture) = capture.latest().filter(|picture| picture.rect == self.region) {
                    let frost = content.config.options[Slider::Frost];
                    self.glass.prepare(&picture, frost, self.layout.scale)?;
                    if replace(&mut self.shrinks, false) {
                        self.trim_due = true;
                    }
                    self.dirty = true;
                }
            }
            CaptureEvent::Recovered => {
                self.capturing = true;
                // Windows hands out the next picture when something is drawn.
                self.dirty = true;
            }
            CaptureEvent::Lost => {
                (self.capturing, self.shrinks) = (false, false);
                self.show_wallpaper(content)?;
            }
        }
        Ok(())
    }

    /// Lets go of the screen while nobody looks at it.
    pub fn away(&self, on: bool) {
        if let Some(capture) = &self.capture {
            capture.pause(on);
        }
    }

    /// Whether windows as large as the screen fly over it.
    pub fn sweep(&self, on: bool) {
        if let Some(capture) = &self.capture {
            capture.sweep(on);
        }
    }

    /// Takes its windows off the screen, or puts them back. Nothing may stay over an app that
    /// fills the screen: Windows would have to mix the two in every frame.
    pub fn vanish(&mut self, on: bool, content: &mut Content) {
        content.scene.settle();
        // The time it is away is no time between two frames.
        self.last = None;
        // Hidden, the window does not hear that the pointer has left.
        self.pointer = None;
        for window in [self.windows.0, self.windows.1] {
            let on = BOOL::from(on);
            // Hiding and showing takes up to 30 ms while Windows minimises another window, and
            // that is when the dock comes back.
            // SAFETY: This thread's own live windows and a value of the size given.
            let _ =
                unsafe { DwmSetWindowAttribute(window, DWMWA_CLOAK, (&raw const on).cast(), size_of::<BOOL>() as u32) };
        }
    }

    /// Whether the glass shows the screen behind it, and not the wallpaper.
    fn is_live(&self) -> bool {
        self.capturing
    }

    /// See `Capture::retry`.
    pub fn retry_capture(&self) {
        if let Some(capture) = &self.capture {
            capture.retry();
        }
    }

    /// Call a while after the start: the bar must not stay unseen if the screen sends no
    /// picture.
    pub fn insist(&mut self, content: &Content) -> Result<()> {
        if self.glass.prepared() { Ok(()) } else { self.show_wallpaper(content) }
    }

    /// Reads the wallpaper again and draws with it.
    fn show_wallpaper(&mut self, content: &Content) -> Result<()> {
        let Layout { monitor, scale, .. } = self.layout;
        // As wide as the monitor, so that a growing bar needs no new one.
        self.papered = Rect { l: monitor.l, r: monitor.r, ..self.region };
        let picture = Backdrop::from_wallpaper(&self.device, &wallpaper(monitor), monitor, self.papered)?;
        self.glass.prepare(&picture, content.config.options[Slider::Frost], scale)?;
        self.dirty = true;
        Ok(())
    }

    /// Lies above all others again.
    pub fn rise(&self) -> Result<()> {
        self.place(true)
    }

    /// `first`: above all others. Not when it only grows, as the menu of a program may be open.
    fn place(&self, first: bool) -> Result<()> {
        for (hwnd, r) in [(self.windows.0, self.layout.window), (self.windows.1, self.layout.bar)] {
            lay_on_top(hwnd, r, first)?;
        }
        // Between its pieces clicks go to what is below.
        let input = self.layout.bar;
        // SAFETY: Windows owns the region once it is set, and the others are given back here.
        unsafe {
            let whole = (self.pieces.len() > 1).then(|| CreateRectRgn(0, 0, 0, 0));
            for piece in self.pieces.iter().filter(|_| whole.is_some()) {
                let one = CreateRectRgn(piece.l - input.l, 0, piece.r - input.l, input.height());
                CombineRgn(whole, whole, Some(one), RGN_OR);
                let _ = DeleteObject(one.into());
            }
            SetWindowRgn(self.windows.1, whole, false);
        }
        Ok(())
    }

    /// A place in the input window, measured from the middle of the bar.
    fn centred(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let Layout { monitor, bar, .. } = self.layout;
        (x + (bar.l - monitor.l - monitor.width() / 2) as f32, y)
    }

    /// A click counts when the button comes up over the item it went down on.
    pub fn press(&mut self, Press { button, down, at }: Press, content: &mut Content) -> Option<Did> {
        let Rect { l, t, r, b } = self.layout.bar;
        let inside = |(x, y): &(f32, f32)| (0.0..(r - l) as f32).contains(x) && (0.0..(b - t) as f32).contains(y);
        let inside = at.as_ref().is_some_and(inside);
        if !down && at.is_some() && !inside {
            self.pointer = None;
        }
        let at = at.map(|at| self.centred(at));
        let over = at.filter(|_| inside).and_then(|(x, _)| content.scene.under(x)).cloned();
        if self.pressed.as_ref().is_some_and(|grip| grip.dragging && at.is_some() && grip.button != button) {
            // Another button means nothing while something is dragged.
            return None;
        }
        let held = over.as_ref().filter(|_| down && button == Button::Left);
        content.held = held.and_then(|key| content.would_move(key));
        // SAFETY: Only asks for the state of a key.
        let [shift, ctrl] = [VK_SHIFT, VK_CONTROL].map(|key| unsafe { GetKeyState(i32::from(key.0)) } < 0);
        let mut did = None;
        if down {
            self.pressed = over.zip(at).map(|(key, at)| Grip::new(button, key, at, shift));
        } else if let Some(grip) = self.pressed.take().filter(|grip| at.is_none() || grip.button == button) {
            did = match grip.let_go(at, over.as_ref(), self.layout.scale) {
                LetGo::Click => {
                    let middle = content.scene.items().find(|item| *item.key == grip.key).map_or(0.0, |item| item.x);
                    let x = at.map_or(0.0, |(x, _)| (x - middle) / self.layout.scale);
                    Some(Did::Click { key: grip.key, button, ask: Ask::held(shift, ctrl, false), x })
                }
                end @ (LetGo::Drop | LetGo::Back | LetGo::Off) => Some(Did::Drop(content.drop_app(&grip.key, end))),
                LetGo::Nothing => None,
            };
        }
        if button == Button::Left && content.scene.press(down) {
            self.wake();
        }
        did
    }

    /// Where the bar stands when it is up, on this monitor and at this scale.
    pub fn stands_at(&self) -> (Rect, Rect, f32) {
        (self.layout.bar, self.layout.monitor, self.layout.scale)
    }

    /// Where the icon of an app is on the screen, or will be while the bar is out of sight.
    pub fn icon_at(&self, content: &Content, key: &ItemKey, hidden: bool) -> Option<Rect> {
        let (scene, scale) = (&content.scene, self.layout.scale);
        let x = scene.middle_of(key)? * scale;
        let y = (HEIGHT / 2.0 + if hidden { scene.hidden } else { 0.0 }) * scale;
        let half = scene.icon() / 2.0;
        Some(self.layout.on_screen([x - half, y - half, x + half, y + half]))
    }

    /// Where a part of the open panel is on the screen now.
    pub fn part_at(&self, content: &Content, part: PartId) -> Option<Rect> {
        let shown = content.panels.bubble.parts().find(|shown| shown.part.id == part)?;
        Some(self.layout.on_screen(shown.rect.map(f32::round)))
    }

    pub fn device(&self) -> &Device {
        &self.device
    }

    /// Everything the bar shows is in this window or above it.
    pub fn lowest(&self) -> HWND {
        self.windows.0
    }

    /// Takes over where the pointer is now.
    pub fn follow_pointer(&mut self, content: &mut Content) -> Result<()> {
        let at = self.demo.map_or(self.pointer, |since| self.demo_pointer(since.elapsed()));
        let at = at.map(|at| self.centred(at));
        // Lifted off the bar, the files at hand go along to where the user lets go of them.
        let lifted = |grip: &Grip| {
            grip.key == ItemKey::Widget(Widget::Files) && grip.let_go(at, None, self.layout.scale) == LetGo::Off
        };
        if self.pressed.as_ref().is_some_and(lifted) {
            let files = content.files_at_hand();
            if !files.is_empty() {
                (self.pressed, self.pointer, content.held) = (None, None, None);
                content.drop_app(&ItemKey::Widget(Widget::Files), LetGo::Off);
                // SAFETY: Whoever carries the files has the pointer from now on.
                let _ = unsafe { ReleaseCapture() };
                carry(files);
                self.wake();
                return self.arrange(content);
            }
        }
        let grip = self
            .pressed
            .as_mut()
            .zip(at)
            .and_then(|(grip, at)| grip.moved(at, self.layout.scale).then_some((&grip.key, at.0, grip.whole)));
        let (drags, mut moved) = (grip.is_some(), false);
        let shows = match grip {
            Some((key @ (ItemKey::App(_) | ItemKey::Window(..)), x, false)) => content.drag_app(key, x),
            Some((key, x, _)) => {
                let (shows, moves) = content.drag_block(key, x);
                moved = moves;
                shows
            }
            None => content.scene.pointer(at.map(|(x, _)| x)) || (self.demo.is_some() && at.is_some()),
        };
        if shows {
            self.wake();
        }
        if moved {
            self.arrange(content)?;
        }
        if drags {
            content.panels.stop_waiting();
            if content.panels.open.is_some() {
                return self.close_panel(content, false);
            }
        }
        Ok(())
    }

    /// Sweeps from one end of the bar to the other and back every three seconds, for 20
    /// seconds, then is away for as long.
    fn demo_pointer(&self, time: Duration) -> Option<(f32, f32)> {
        let turn = (time.as_secs_f32() / 3.0).fract();
        let along = 1.0 - (2.0 * turn - 1.0).abs();
        (time.as_secs() % 40 < 20).then_some((along * self.layout.bar.width() as f32, 0.0))
    }

    /// Something moves from now on.
    pub fn wake(&mut self) {
        self.set_moving(true);
    }

    fn set_moving(&mut self, moving: bool) {
        if moving != replace(&mut self.moving, moving)
            && let Some(capture) = &self.capture
        {
            capture.hurry(moving);
        }
    }

    /// Has it look as if the pointer were on this item, or nowhere.
    pub fn point_at(&mut self, content: &Content, key: Option<&ItemKey>) {
        let middle = key.and_then(|key| content.scene.middle_of(key));
        let (off, _) = self.centred((0.0, 0.0));
        self.pointer = middle.map(|x| (x * self.layout.scale - off, HEIGHT / 2.0 * self.layout.scale));
        self.wake();
    }

    /// Whether the last frame no longer holds.
    pub fn wants_frame(&self) -> bool {
        self.moving || self.dirty
    }

    /// Whether nothing is held any more that only an open bubble needs.
    pub fn is_settled(&self) -> bool {
        self.region_due.is_none() && !self.shrinks && !self.trim_due
    }

    /// Moves everything on to now and draws it. `beat` is the time between two frames.
    pub fn frame(&mut self, content: &mut Content, beat: Duration) -> Result<Frame> {
        let now = Instant::now();
        let interval = self.last.map(|last| now - last);
        let dt = interval.unwrap_or(beat).as_secs_f32() * content.config.options[Slider::Speed];
        let (still, was_on) = (content.scene.calm, content.panels.bubble.is_on());
        // All of them, whatever the first one says.
        let scene = content.scene.step(dt);
        // The tray of the windows is the bar, grown. It keeps its pace on the way back.
        let switch = if content.panels.bubble.grown().is_some() { content.config.options[Slider::Switch] } else { 1.0 };
        content.panels.bubble.stand_on(content.scene.widest());
        let moving = scene
            | content.panels.step(dt, content.config.options[Slider::Panels] * switch, still)
            | content.badges.step(dt, still)
            | content.shelf.step(dt, still)
            | content.step_dye(dt, still)
            | content.fill_panel(&mut self.sprites, now + TEXTS);
        if was_on {
            content.want_start_icons();
        }
        if was_on && !content.panels.bubble.is_on() {
            self.panel.hide();
            content.rest_start(&mut self.sprites);
            self.trim_due = true;
        }
        self.set_moving(moving);
        self.last = moving.then_some(now);
        self.dirty = false;
        let drawn = self.draw(content)?;
        self.show_windows(content);
        self.show_samples(content, beat);
        if !moving {
            content.keep_texts(&mut self.sprites);
            self.sprites.tidy(content.shown());
        }
        Ok(Frame { interval, drawn })
    }

    /// Gives back what nothing needs any more. Each step takes longer than a frame, on a weak
    /// graphics card much longer, so this waits until nothing moves on the whole screen.
    pub fn tidy(&mut self, content: &Content) -> Result<()> {
        if self.panel.at.is_none() && self.view != self.layout.view {
            // The rest once that is drawn.
            return self.see(self.layout.view);
        }
        if let Some(region) = self.region_due {
            self.look_at(region, content)?;
        }
        if replace(&mut self.trim_due, false) {
            self.device.trim();
        }
        Ok(())
    }

    /// What the cards are called, as they show it. `None`: they do without.
    pub fn names(&mut self, names: &[Name], scale: f32) -> Option<Names> {
        let made = Names::new(&self.device, &mut self.sprites, names, scale);
        made.inspect_err(|e| log!("switch: the cards have no names: {e}")).ok()
    }

    /// Whether something plays on the open page while all else stands still.
    pub fn plays(&self) -> bool {
        self.samples.as_ref().is_some_and(Samples::moves)
    }

    /// Goes on with that alone; the glass stays as it is.
    pub fn play(&mut self, content: &Content, beat: Duration) -> Frame {
        let gpu_ms = self.show_samples(content, beat);
        Frame { interval: None, drawn: Drawn { gpu_ms, shown: None } }
    }

    fn show_samples(&mut self, content: &Content, beat: Duration) -> Option<f32> {
        let (layout, bubble, config) = (&self.layout, &content.panels.bubble, &content.config);
        let tiles = bubble.parts().filter_map(|shown| {
            let Face::Sample(show) = shown.part.face else { return None };
            let [rect, clip] = [shown.rect, shown.clip].map(|rect| layout.on_screen(rect.map(f32::round)));
            Some(Tile { show, rect, clip, alpha: shown.alpha, on: bubble.is_over(shown.part.id) })
        });
        let tiles: Vec<Tile> = tiles.collect();
        if tiles.is_empty() {
            self.samples = None;
            return None;
        }
        if self.samples.is_none() {
            // Not before the glass is where it belongs.
            let place = self.panel.at.filter(|_| bubble.is_open() && !bubble.is_moving())?;
            self.samples = Samples::new(&self.device, self.panel.hwnd, place)
                .inspect_err(|e| log!("settings: nothing can be played: {e}"))
                .ok();
        }
        let chosen = [Show::Turns(config.alt_tab), Show::All(config.win_tab)];
        let pace = (beat, config.options[Slider::Speed], config.options[Slider::Switch], content.scene.calm);
        let shown = self.samples.as_mut()?.show(&tiles, chosen, bubble.is_open(), content.dyes(), pace);
        // If the graphics card is gone the glass finds out as well.
        shown.inspect_err(|e| log!("settings: it could not be played: {e}")).ok().flatten()
    }

    fn draw(&mut self, content: &mut Content) -> Result<Drawn> {
        let (Layout { monitor, bar, scale, .. }, view) = (self.layout, self.view);
        let (x, y) = ((monitor.width() / 2 + monitor.l - view.l) as f32, (bar.t - view.t) as f32);
        let ([l, t, r, b], d) = (content.scene.bar(), content.scene.drop());
        let bubble = content.panels.bubble.shape();
        let (pieces, count) = content.scene.pieces(false);
        let mut cuts = [UNCUT; 4];
        for (cut, pair) in cuts.as_chunks_mut::<2>().0.iter_mut().zip(pieces[..count].windows(2)) {
            (cut[0], cut[1]) = (x + pair[0][1], x + pair[1][0]);
        }
        let (l, r) = if count > 1 { (pieces[0][0], pieces[count - 1][1]) } else { (l, r) };
        let place = |[l, t, r, b]: [f32; 4]| [x + l, y + t, x + r, y + b];
        let mut bar = place([l, t, r, b]);
        let mut bubble = bubble.map(|(rect, radius)| (place(rect), radius));
        let mut melt = MELT;
        let mut drop = ([x + d.l, y + t + d.t, x + d.r, y + t + d.b], d.alpha);
        if content.panels.bubble.grown().is_some()
            && let Some((tray, _)) = bubble
        {
            // The drop goes from window to window there.
            drop = content.panels.bubble.droplet().map_or((drop.0, 0.0), |(rect, alpha)| (place(rect), alpha));
            if count > 1 {
                // It flows over the other pieces, all of which end where it does.
                bubble = Some((tray, content.config.options[Slider::Radius] * scale));
                melt = 1.0;
            } else {
                bar = [bar[0].min(tray[0]), bar[1].min(tray[1]), bar[2].max(tray[2]), bar[3]];
                bubble = None;
            }
        }
        let params = GlassParams {
            bar,
            cuts,
            drop: drop.0,
            drop_alpha: drop.1,
            bubble,
            melt,
            scale,
            skin: content.config.options.skin,
            stain: content.dye.now(),
        };
        let quads = content.quads(x, y);
        let glass = [Some(bar), bubble.map(|(rect, _)| rect)].into_iter().flatten();
        let glass = glass.map(|[l, _, r, _]| (l - MARGIN * scale, r + MARGIN * scale));
        let seen = quads.iter().filter(|quad| quad.alpha > 0.0).map(|quad| {
            let ([l, _, r, _], [from, _, to, _]) = (quad.rect, quad.clip.unwrap_or(quad.rect));
            (l.max(from), r.min(to))
        });
        if self.layout.is_cut(view, glass.chain(seen)) {
            // The bar has grown, or something is dragged far: from now on all of it is drawn.
            self.see(Rect { l: monitor.l, r: monitor.r, ..view })?;
            return self.draw(content);
        }
        self.glass.draw(view, &params, &mut self.sprites, quads)
    }

    /// Has Windows draw the live pictures where the bubble leaves room for them.
    fn show_windows(&mut self, content: &Content) {
        let layout = &self.layout;
        let grown = content.panels.bubble.grown().is_some();
        self.panel.show(content.panels.bubble.parts().filter_map(|shown| {
            let Face::Window(window) = shown.part.face else { return None };
            let place = Place::whole(window, layout.on_screen(shown.rect.map(f32::round)));
            if grown {
                let cut = layout.on_screen(shown.clip.map(f32::round));
                return Some(Place { cut, alpha: shown.alpha, ..place });
            }
            // They can only be cut straight, and the glass is round, so they wait until it is
            // large enough.
            let ([l, t, r, b], c) = (shown.rect, shown.clip);
            let seen = (r.min(c[2]) - l.max(c[0])).max(0.0) * (b.min(c[3]) - t.max(c[1])).max(0.0);
            let share = seen / ((r - l) * (b - t)).max(1.0);
            let alpha = shown.alpha * ((share - 0.85) / 0.15).clamp(0.0, 1.0);
            Some(Place { alpha, ..place })
        }));
    }
}

fn size(r: Rect) -> (u32, u32) {
    (r.width() as u32, r.height() as u32)
}

fn primary() -> HMONITOR {
    // SAFETY: Always gives a monitor, thanks to the flag.
    unsafe { MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY) }
}

/// The input window and the one of the bubble always lie above the visual one.
fn windows() -> Result<(Windows, HWND)> {
    // SAFETY: Static class names, and window procedures that live as long as the program. A
    // class that exists already is simply used again.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let names = ["TaskbarDockGlass", "TaskbarDockInput", "TaskbarDockPanel"].map(own_name);
        let [seen, input, panel] = names.each_ref().map(|name| PCWSTR(name.as_ptr()));
        let class = WNDCLASSW { hInstance: instance, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(nothing), lpszClassName: seen, ..class });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(hears), lpszClassName: input, ..class });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(procedure), lpszClassName: panel, ..class });
        let make = |how, class, owner| {
            CreateWindowExW(how, class, w!("FluidTaskbar"), WS_POPUP, 0, 0, 0, 0, owner, None, Some(instance), None)
        };
        let both = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let visual = make(both | WS_EX_TRANSPARENT | WS_EX_LAYERED, seen, None)?;
        let mut windows = Windows(visual, HWND::default());
        SetLayeredWindowAttributes(visual, COLORREF(0), 255, LWA_ALPHA)?;
        windows.1 = make(both, input, Some(visual))?;
        // This one can have the keyboard.
        let panel = make(both & !WS_EX_NOACTIVATE, panel, Some(visual))?;
        let on = BOOL::from(true);
        for window in [visual, windows.1, panel] {
            // They stay while the user looks at a single window.
            DwmSetWindowAttribute(window, DWMWA_EXCLUDED_FROM_PEEK, (&raw const on).cast(), size_of::<BOOL>() as u32)?;
        }
        Ok((windows, panel))
    }
}

extern "system" fn nothing(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Passes on exactly what Windows sent.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

extern "system" fn hears(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let at = Some(point(lparam));
    let (button, down) = match msg {
        WM_MOUSEMOVE => {
            hear_leave(hwnd);
            tell(News::Pointer(at));
            return LRESULT(0);
        }
        WM_MOUSELEAVE => {
            tell(News::Pointer(None));
            return LRESULT(0);
        }
        // Something else took the pointer, such as Alt+Tab.
        WM_CAPTURECHANGED => {
            tell(News::Press(Press { button: Button::Left, down: false, at: None }));
            return LRESULT(0);
        }
        // Clicking the dock must not take the keyboard from the app in use.
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_LBUTTONDOWN | WM_LBUTTONUP => (Button::Left, msg == WM_LBUTTONDOWN),
        WM_MBUTTONDOWN | WM_MBUTTONUP => (Button::Middle, msg == WM_MBUTTONDOWN),
        WM_RBUTTONDOWN | WM_RBUTTONUP => (Button::Right, msg == WM_RBUTTONDOWN),
        WM_MOUSEWHEEL => {
            let notches = f32::from((wparam.0 >> 16) as i16) / 120.0;
            later(move |content| content.wheel(notches));
            return LRESULT(0);
        }
        // SAFETY: Passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };
    tell(News::Press(Press { button, down, at }));
    // The button is let go of wherever the pointer is then. Letting go of the pointer sends
    // `WM_CAPTURECHANGED` at once, so it comes last.
    // SAFETY: This thread's own live window.
    unsafe {
        if down {
            SetCapture(hwnd);
        } else {
            let _ = ReleaseCapture();
        }
    }
    LRESULT(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCREEN: Rect = Rect { l: 0, t: 0, r: 1920, b: 1080 };

    #[test]
    fn the_glass_sees_what_lies_around_the_bar_in_steps() {
        let layout = Layout::on(SCREEN, SCREEN, 1.0, &Options::default()).fitted(800.0);
        assert_eq!(layout.bar, Rect { l: 560, t: 1006, r: 1360, b: 1066 });
        assert_eq!((layout.view.t, layout.view.b, layout.window.t), (894, 1080, 24));
        let skin = Skin::default();
        let (drop, zoom) = (layout.behind(Hover::Drop, &skin), layout.behind(Hover::Zoom, &skin));
        assert!(drop.l % STEP == 0 && drop.l <= 560 && drop.r == 1920 - drop.l, "{drop:?}");
        assert!(zoom.l <= drop.l && zoom.b == 1080);
        // One more app needs no new picture most of the time.
        assert_eq!(layout.fitted(816.0).behind(Hover::Drop, &skin), drop);
    }

    #[test]
    fn no_shadow_is_cut_off() {
        // Above the taskbar, as while it is tried out.
        let area = Rect { b: 1032, ..SCREEN };
        let layout = Layout::on(SCREEN, area, 1.0, &Options::default());
        assert_eq!(layout.view.b - layout.bar.b, 40);
        let bubble = Rect { l: 600, t: 500, r: 900, b: 900 };
        let view = layout.with_shadow(bubble, layout.view);
        assert_eq!(view, Rect { t: 460, l: layout.bar.l.min(600) - 72, r: layout.bar.r.max(900) + 72, ..layout.view });
        assert_eq!(layout.with_shadow(Rect { t: 700, ..bubble }, view), view, "it is still drawn while it closes");
        assert_eq!(layout.with_shadow(Rect { t: 30, ..bubble }, view).t, layout.window.t);
        // Over to one at the edge: what was drawn still is, and nothing is cut there.
        let far = layout.with_shadow(Rect { l: 1600, r: 1908, ..bubble }, view);
        assert_eq!((far.l, far.r), (view.l, SCREEN.r));
        let cut = |view: Rect, l: f32, r: f32| layout.is_cut(view, [(l, r)].into_iter());
        let wide = view.width() as f32;
        assert!(!cut(view, 0.0, wide) && cut(view, -1.0, 9.0) && cut(view, 0.0, wide + 1.0));
        assert!(!cut(far, 0.0, 9999.0) && !cut(layout.view, -9.0, 9999.0), "that is not on the screen anyway");
    }

    #[test]
    fn the_bar_grows_no_larger_than_start_fits_above_it() {
        let mut options = Options::default();
        options.set(Slider::Size, 1.4);
        assert_eq!(Layout::on(SCREEN, SCREEN, 1.0, &options).scale, 1.4);
        let small = Rect { r: 1366, b: 768, ..SCREEN };
        let scale = Layout::on(small, small, 1.0, &options).scale;
        assert!(scale > 1.0 && scale < 1.4, "{scale}");
        assert_eq!(Layout::on(small, small, 1.5, &options).scale, 1.5);
    }
}
