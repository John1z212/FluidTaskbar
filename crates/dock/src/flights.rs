//! Windows that fly into their icons and out of them. `Air` decides, this does it.

use std::{
    collections::HashMap,
    sync::mpsc::{Receiver, TryRecvError, channel},
    thread,
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    air::{Air, Do, Seen},
    flight::{Flight, Style},
    geometry::Rect,
};
use dock_render::{Drawn, FLIGHT_MARGIN, FlightPainter, FlightPicture, FlightStage};
use dock_system::{
    actions::{animate, minimize, switch_to},
    gpu::Device,
    home::own_name,
    log,
    thumbnails::{Picture, Place, Thumbnails},
    window_list::{returns_to, seen_at, state_of},
    window_picture::{self, Return},
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{PCWSTR, Result, w},
};

use crate::{
    bar::Frame,
    news::{News, OnCard, tell},
};

/// The corners Windows gives a window that stands free, at 96 dpi.
const CORNER: f32 = 8.0;
/// A frame after a pause moves things on by this much at most.
const LONGEST: f32 = 1.0 / 30.0;
/// Windows that go this soon after another go together, as when the desktop is shown. A
/// busy Windows says so up to 150 ms apart.
const TOGETHER: Duration = Duration::from_millis(350);
/// A window looks different after this long.
const FRESH: Duration = Duration::from_millis(700);

/// What the flights need to know about the dock.
pub struct Ground<'a> {
    pub device: &'a Device,
    /// They pass below this window of the dock.
    pub under: HWND,
    pub monitor: Rect,
    pub scale: f32,
    pub style: Style,
    /// Where the icon of a window is. `true` if the window is on its way back.
    pub icon: &'a dyn Fn(WindowId, bool) -> Option<Rect>,
    /// The last beat of the screen a frame was waited for, and the time to the next.
    pub tick: Option<Instant>,
    pub beat: Duration,
    /// How fast everything moves; 1 is usual.
    pub speed: f32,
    /// How many times as fast as that they fly.
    pub fast: f32,
}

/// Pictures of windows on their way from the threads that read them. Reading one takes long enough
/// to be felt, so it begins while the button is still down.
struct Pictures<T> {
    /// The one that a click is about to ask for, and since when.
    early: Option<(WindowId, Instant, Receiver<T>)>,
    wanted: Vec<(WindowId, Receiver<T>)>,
}

impl<T> Default for Pictures<T> {
    fn default() -> Self {
        Self { early: None, wanted: Vec::new() }
    }
}

impl<T> Pictures<T> {
    fn prepare(&mut self, window: WindowId, now: Instant, read: impl FnOnce() -> Receiver<T>) {
        if self.early.as_ref().is_none_or(|(early, ..)| *early != window) {
            self.early = Some((window, now, read()));
        }
    }

    fn want(&mut self, window: WindowId, now: Instant, read: impl FnOnce() -> Receiver<T>) {
        self.forget(window);
        let early = self.early.take_if(|(early, ..)| *early == window);
        let news = early.filter(|(_, since, _)| now - *since < FRESH).map_or_else(read, |(.., news)| news);
        self.wanted.push((window, news));
    }

    fn forget(&mut self, window: WindowId) {
        self.wanted.retain(|(id, _)| *id != window);
    }

    /// What was wanted and is there by now. `None` if it could not be read.
    fn take(&mut self) -> Vec<(WindowId, Option<T>)> {
        let mut there = Vec::new();
        self.wanted.retain(|(window, news)| {
            let picture = news.try_recv();
            let waits = matches!(picture, Err(TryRecvError::Empty));
            there.extend((!waits).then(|| (*window, picture.ok())));
            waits
        });
        there
    }
}

/// A window of the dock over the way of another one, which lets every click through.
pub struct Pane(pub HWND);

impl Drop for Pane {
    fn drop(&mut self) {
        // SAFETY: Made by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// One window in the air.
struct Seat {
    // Both need the pane, so they go first.
    lent: Thumbnails,
    /// What will stand in for the window, until the first frame is there.
    cover: Option<Receiver<Picture>>,
    stage: FlightStage,
    pane: Pane,
    place: Rect,
    /// Where the window stands when it is open.
    home: Rect,
    icon: Rect,
    way: Option<(Flight, FlightPicture)>,
    /// While it comes back: whether it has drawn itself.
    back: Option<Return>,
}

#[derive(Default)]
pub struct Flights {
    air: Air,
    seats: HashMap<WindowId, Seat>,
    /// The last flight that is over, until there is time to clear it away. Only one at a time: each
    /// holds pictures of up to 30 MB.
    old: Option<Seat>,
    /// Made for the first flight.
    painter: Option<FlightPainter>,
    measures: bool,
    pictures: Pictures<FlightPicture>,
    /// Pictures on their way to the screen, and when they were drawn.
    drawn: Vec<(WindowId, Instant)>,
    /// Where windows were seen last.
    homes: HashMap<WindowId, Rect>,
    /// The windows in use lately, the last one first.
    used: Vec<WindowId>,
    /// Those that have just reached their icons.
    pub arrived: Vec<WindowId>,
    last: Option<Instant>,
    /// When a window last went without the dock.
    left: Option<Instant>,
}

impl Flights {
    /// `measures`: every frame is timed.
    pub fn new(measures: bool) -> Self {
        Self { measures, ..Self::default() }
    }

    /// Whether something is in the air.
    pub fn any(&self) -> bool {
        !self.air.is_empty()
    }

    /// Remembers where the window in use is.
    /// See `Air::coming`.
    pub fn coming(&self) -> Option<WindowId> {
        self.air.coming()
    }

    pub fn note(&mut self, front: WindowId) {
        if self.used.first() != Some(&front) {
            self.used.retain(|id| *id != front);
            self.used.insert(0, front);
            self.used.truncate(2);
        }
        if let Some(at) = seen_at(front) {
            self.homes.insert(front, at);
        }
    }

    /// Forgets windows that are closed.
    pub fn keep(&mut self, exists: impl Fn(WindowId) -> bool) {
        self.homes.retain(|id, _| exists(*id));
    }

    /// A button is held on the icon of `held`: a click would have this window fly. Its picture is
    /// ready by then.
    pub fn prepare(&mut self, ground: &Ground, held: Option<WindowId>, free: bool) {
        match held.filter(|_| free && !self.any()) {
            Some(window) => self.pictures.prepare(window, Instant::now(), || read(ground, window)),
            None => self.pictures.early = None,
        }
    }

    /// The user wants this window back, or minimised.
    pub fn ask(&mut self, ground: &Ground, (window, opening): (WindowId, bool), free: bool) {
        if !opening {
            self.note(window);
        }
        let all = self.air.ask(window, opening, free);
        self.perform(ground, all);
    }

    /// These were minimised, by the dock or not.
    pub fn left(&mut self, ground: &Ground, gone: &[WindowId], free: bool) {
        let alone = self.left.is_none_or(|left| left.elapsed() > TOGETHER);
        if !gone.iter().all(|id| self.air.waits(*id).is_some() || self.seats.contains_key(id)) {
            self.left = Some(Instant::now());
        }
        let all = self.air.left(gone, &self.used, free && alone);
        self.perform(ground, all);
    }

    /// Moves everything on to now and draws it, if it is time for a frame.
    pub fn turn(&mut self, ground: &Ground, frame: bool) -> Option<Frame> {
        for (window, picture) in self.pictures.take() {
            if picture.is_some_and(|picture| self.board(ground, window, picture)) {
                self.drawn.push((window, Instant::now()));
            } else {
                let all = self.air.read(window, false);
                self.perform(ground, all);
            }
        }
        for (window, seat) in &mut self.seats {
            if let Some(picture) = seat.cover.as_ref().and_then(|cover| cover.try_recv().ok()) {
                let (home, x, y) = (seat.home, seat.place.l, seat.place.t);
                let rect = Rect { l: home.l - x, t: home.t - y, r: home.r - x, b: home.b - y };
                seat.lent.put(picture, Place::whole(*window, rect));
                seat.cover = None;
            }
        }
        // The window itself goes once its picture is there, without anybody waiting for it.
        let there = |(_, at): &mut (WindowId, Instant)| ground.tick.is_some_and(|tick| tick > *at);
        for (window, _) in self.drawn.extract_if(.., there).collect::<Vec<_>>() {
            if let Some(seat) = self.seats.get_mut(&window) {
                // Windows need not show anything there any more.
                seat.cover = None;
                seat.lent.show(&[]);
            }
            let all = self.air.read(window, true);
            self.perform(ground, all);
        }
        if !frame || self.air.is_empty() {
            return None;
        }
        let now = Instant::now();
        let interval = self.last.replace(now).map(|last| now - last);
        let dt = interval.unwrap_or(ground.beat).as_secs_f32().min(LONGEST);
        let seats = &self.seats;
        let blank =
            |window| seats.get(&window).and_then(|seat| seat.back.as_ref()).is_some_and(|back| !back.is_drawn());
        let seen = |window| match state_of(window) {
            Seen::Open if blank(window) => Seen::Blank,
            seen => seen,
        };
        let all = self.air.step(dt, seen);
        self.perform(ground, all);
        let (mut gpu_ms, mut over) = (None, Vec::new());
        for (window, seat) in &mut self.seats {
            let (flies, alpha) = (self.air.flies(*window), self.air.alpha(*window));
            let (Some((flight, picture)), Some(painter)) = (&mut seat.way, &mut self.painter) else { continue };
            if !flies && alpha == 1.0 {
                continue;
            }
            if flies {
                flight.step_fast(dt * ground.speed, ground.fast);
            }
            match seat.stage.show(painter, flight, picture, (ground.scale, alpha)) {
                Ok(ms) => gpu_ms = ms.map(|ms| ms + gpu_ms.unwrap_or(0.0)).or(gpu_ms),
                Err(e) => log!("dock: an effect could not be drawn: {e}"),
            }
            over.extend((flies && flight.is_over()).then_some(*window));
        }
        for window in over {
            let all = self.air.over(window);
            self.perform(ground, all);
        }
        if self.air.is_empty() {
            self.last = None;
        }
        Some(Frame { interval, drawn: Drawn { gpu_ms, shown: None } })
    }

    /// Clears away what is left of flights that are over. Takes longer than a frame, so it waits
    /// until nothing moves.
    pub fn tidy(&mut self, device: &Device) {
        if self.air.is_empty() && self.old.take().is_some() {
            // The largest pictures the dock ever holds.
            device.trim();
        }
    }

    /// Everything stops here, and every window goes where it was going. The graphics device may be
    /// another one afterwards.
    pub fn stop(&mut self) {
        for all in self.air.stop() {
            if let Do::Plain { window, opening } = all {
                plain(window, opening);
            }
        }
        self.seats.clear();
        self.drawn.clear();
        (self.old, self.painter, self.last) = (None, None, None);
        self.pictures = Pictures::default();
    }

    fn perform(&mut self, ground: &Ground, all: Vec<Do>) {
        for what in all {
            match what {
                Do::Plain { window, opening } => plain(window, opening),
                Do::Read(window) => {
                    // Nothing moves yet, and two of them would be too much at once.
                    self.old = None;
                    self.pictures.want(window, Instant::now(), || read(ground, window));
                    self.make_painter(ground.device);
                    if let (Some(opening), Some(home)) = (self.air.waits(window), self.homes.get(&window).copied()) {
                        // Later it would hold up the first frames.
                        self.seat(ground, window, home, opening);
                    }
                }
                Do::Cover(window) => {
                    animate(window, false);
                    // Windows itself shows the window where it was, until there is something to draw.
                    if let Some(home) = self.homes.get(&window).copied()
                        && let Some(seat) = self.seat(ground, window, home, false)
                    {
                        let ((send, cover), pane) = (channel(), seat.pane.0.0 as WindowId);
                        seat.cover = Some(cover);
                        // Windows lets one wait for it, and the dock must not stand still.
                        thread::spawn(move || {
                            Picture::new(pane, window).map(|picture| send.send(picture));
                            tell(News::Picture);
                        });
                    }
                }
                // `board` has done it.
                Do::Start { .. } => {}
                Do::Minimise(window) => {
                    animate(window, false);
                    minimize(window);
                }
                Do::Turn(window) => {
                    if let Some(seat) = self.seats.get_mut(&window)
                        && let Some((flight, _)) = &mut seat.way
                    {
                        flight.turn();
                        seat.back = flight.is_opening().then(|| Return::of(window));
                    }
                }
                Do::Show(window) => {
                    animate(window, false);
                    switch_to(window);
                    if let Some(seat) = self.seats.get_mut(&window) {
                        seat.back.get_or_insert_with(|| Return::of(window)).begin();
                    }
                }
                Do::Arrive(window) => self.arrived.push(window),
                Do::Drop(window) => {
                    self.drawn.retain(|(id, _)| *id != window);
                    self.pictures.forget(window);
                    if let Some(seat) = self.seats.remove(&window) {
                        animate(window, true);
                        // Out of sight at once. Taking everything apart takes longer than a frame.
                        // SAFETY: This thread's own live window.
                        let _ = unsafe { ShowWindow(seat.pane.0, SW_HIDE) };
                        self.old = Some(seat);
                    }
                }
            }
        }
    }

    /// Takes 40 ms the first time.
    fn make_painter(&mut self, device: &Device) {
        if self.painter.is_none() {
            let made = FlightPainter::new(device).and_then(|mut painter| {
                if self.measures {
                    painter.measure()?;
                }
                Ok(painter)
            });
            self.painter = made.ok();
        }
    }

    /// Takes a picture on board and shows it where the way begins. False if that fails.
    fn board(&mut self, ground: &Ground, window: WindowId, mut picture: FlightPicture) -> bool {
        let Some(opening) = self.air.waits(window) else { return false };
        let known = self.homes.get(&window).copied();
        let same = |at: &Rect| (at.width(), at.height()) == picture.size;
        let home = if opening { known.filter(same).or_else(|| returns_to(window, picture.size)) } else { known };
        let Some(home) = home else { return false };
        self.homes.insert(window, home);
        self.seat(ground, window, home, opening);
        let (Some(seat), Some(painter)) = (self.seats.get_mut(&window), &mut self.painter) else { return false };
        // On another monitor it does not cross the gap between them.
        let far = !meets(home, ground.monitor);
        let style = if far { Style::Fade } else { ground.style };
        let free = home.l > ground.monitor.l && home.t > ground.monitor.t && home.b < ground.monitor.b;
        picture.corner = if far || free { CORNER * ground.scale } else { 0.0 };
        let flight = Flight::new(seat.home, seat.icon, style, opening);
        // It is on the screen after the next beat.
        let begun = seat.stage.show(painter, &flight, &picture, (ground.scale, 1.0)).is_ok();
        seat.way = Some((flight, picture));
        seat.back = opening.then(|| Return::of(window));
        begun
    }

    /// Makes room for one more window in the air. The one it has already stays: what stands in for
    /// the window until there is a picture is shown there.
    fn seat(&mut self, ground: &Ground, window: WindowId, home: Rect, opening: bool) -> Option<&mut Seat> {
        if self.seats.get(&window).is_none_or(|seat| seat.home != home) {
            self.seats.remove(&window);
            let icon = (ground.icon)(window, opening)?;
            let around = |r: Rect| r.grown((FLIGHT_MARGIN * ground.scale).ceil() as i32);
            let place = if meets(home, ground.monitor) {
                // One row less than the monitor: Windows takes a window that covers all of it for a
                // game.
                let Rect { l, t, r, b } = ground.monitor;
                around(home.union(icon)).within(Rect { l, t, r, b: b - 1 })
            } else {
                around(home)
            };
            let made = pane(place, ground.under).and_then(|pane| {
                let (lent, stage) = (Thumbnails::new(pane.0), FlightStage::new(ground.device, pane.0, place)?);
                Ok(Seat { lent, cover: None, stage, pane, place, home, icon, way: None, back: None })
            });
            let seat = made.inspect_err(|e| log!("dock: no room for an effect: {e}")).ok()?;
            self.seats.insert(window, seat);
        }
        self.seats.get_mut(&window)
    }
}

/// Begins to read the picture of `window`. Without one the other end is just gone.
fn read(ground: &Ground, window: WindowId) -> Receiver<FlightPicture> {
    let ((send, news), device) = (channel(), ground.device.clone());
    window_picture::read(window, move |picture| {
        if let Some(picture) = picture.and_then(|p| FlightPicture::new(&device, p.size, p.bgra).ok()) {
            let _ = send.send(picture);
        }
        drop(send);
        tell(News::Picture);
    });
    news
}

/// Without an effect of the dock's own.
pub fn plain(window: WindowId, opening: bool) {
    animate(window, true);
    if opening { switch_to(window) } else { minimize(window) }
}

/// Whether the middle of `window` is on `monitor`.
fn meets(window: Rect, monitor: Rect) -> bool {
    let (x, y) = ((window.l + window.r) / 2, (window.t + window.b) / 2);
    (monitor.l..monitor.r).contains(&x) && (monitor.t..monitor.b).contains(&y)
}

/// Lies at `place`, right below the window `under`.
pub fn pane(place: Rect, under: HWND) -> Result<Pane> {
    let pane = Pane::new()?;
    pane.put(place, under)?;
    Ok(pane)
}

impl Pane {
    /// Shows it at `place`, right below the window `under`.
    pub fn put(&self, place: Rect, under: HWND) -> Result<()> {
        let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW;
        // SAFETY: This thread's own live window. `under` only orders it.
        unsafe { SetWindowPos(self.0, Some(under), place.l, place.t, place.width(), place.height(), flags) }
    }

    /// Whether it hears clicks instead of letting them through.
    pub fn catch(&self, on: bool) {
        // SAFETY: As above.
        unsafe {
            let style = GetWindowLongPtrW(self.0, GWL_EXSTYLE);
            let through = WS_EX_TRANSPARENT.0 as isize;
            SetWindowLongPtrW(self.0, GWL_EXSTYLE, if on { style & !through } else { style | through });
        }
    }

    pub fn hide(&self) {
        // SAFETY: As above.
        let _ = unsafe { ShowWindow(self.0, SW_HIDE) };
    }

    /// Not shown yet. Takes some milliseconds.
    pub fn new() -> Result<Self> {
        // SAFETY: A class name that outlives the call and a window procedure that lives as long as the
        // program. A class that exists already is simply used again.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let class = own_name("TaskbarDockFlight");
            let name = PCWSTR(class.as_ptr());
            let known = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
                hInstance: instance,
                lpszClassName: name,
                ..Default::default()
            };
            RegisterClassW(&known);
            let quiet = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let through = quiet | WS_EX_TRANSPARENT | WS_EX_LAYERED;
            let pane = Pane(CreateWindowExW(
                through,
                name,
                w!("FluidTaskbar"),
                WS_POPUP,
                0,
                0,
                0,
                0,
                None,
                None,
                Some(instance),
                None,
            )?);
            SetLayeredWindowAttributes(pane.0, COLORREF(0), 255, LWA_ALPHA)?;
            Ok(pane)
        }
    }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_LBUTTONDOWN | WM_MBUTTONDOWN | WM_MOUSEMOVE => {
            let mut at = POINT { x: (lparam.0 & 0xffff) as i16 as i32, y: (lparam.0 >> 16 & 0xffff) as i16 as i32 };
            // SAFETY: A live window and a valid point.
            let _ = unsafe { ClientToScreen(hwnd, &mut at) };
            tell(News::Card(
                match msg {
                    WM_LBUTTONDOWN => OnCard::Click,
                    WM_MBUTTONDOWN => OnCard::Close,
                    _ => OnCard::Look,
                },
                (at.x, at.y),
            ));
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            // This one has the point on the screen already.
            let at = ((lparam.0 & 0xffff) as i16 as i32, (lparam.0 >> 16 & 0xffff) as i16 as i32);
            tell(News::Card(OnCard::Wheel((wparam.0 >> 16) as i16), at));
            LRESULT(0)
        }
        // The keyboard stays where it is.
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        // SAFETY: Passes on exactly what Windows sent.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn there(picture: u8) -> Receiver<u8> {
        let (send, news) = channel();
        send.send(picture).unwrap();
        news
    }

    fn never() -> Receiver<u8> {
        panic!("it was read once more")
    }

    #[test]
    fn a_click_uses_what_was_read_while_the_button_was_down() {
        let (mut pictures, now) = (Pictures::default(), Instant::now());
        pictures.prepare(1, now, || there(7));
        pictures.prepare(1, now, never);
        assert_eq!(pictures.take(), [], "nobody has asked for it yet");
        pictures.want(1, now + Duration::from_millis(90), never);
        pictures.early = None;
        assert_eq!(pictures.take(), [(1, Some(7))]);
        assert_eq!(pictures.take(), []);
        // After a long press it looks different, and another window does anyway.
        pictures.prepare(1, now, || there(7));
        pictures.want(1, now + Duration::from_secs(1), || there(8));
        pictures.prepare(1, now, || there(7));
        pictures.want(2, now, || there(9));
        assert_eq!(pictures.take(), [(1, Some(8)), (2, Some(9))]);
    }

    #[test]
    fn a_picture_that_cannot_be_read_is_told_and_one_nobody_needs_is_not() {
        let (mut pictures, now) = (Pictures::<u8>::default(), Instant::now());
        let (send, news) = channel();
        pictures.want(1, now, || news);
        assert_eq!(pictures.take(), [], "it is still being read");
        drop(send);
        assert_eq!(pictures.take(), [(1, None)]);
        pictures.want(1, now, || there(7));
        pictures.forget(1);
        assert_eq!(pictures.take(), []);
    }
}
