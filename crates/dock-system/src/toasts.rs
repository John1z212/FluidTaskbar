//! The notifications Windows shows, for the dock to show them in its own way. The window in
//! which Windows does it stays, only nobody sees it: so everything on it still works, and
//! whatever Windows keeps silent, or does not show over a film, does not come here either.
//!
//! Some apps draw notifications in a small window of their own. Those of the apps the user
//! chose are hidden the moment they come, and given back if they cannot be read. An app that
//! uses its window again finds it hidden still, so nothing of the next one flashes up.
//!
//! Nothing Windows remembers is changed. Only until the user signs out it leaves them on the
//! screen for longer, as the dock says when they go. `give_back` ends both.

use std::{
    cell::{Cell, RefCell},
    collections::{BTreeMap, HashMap},
    ffi::c_void,
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use dock_core::toasts::{Kind, Part, Press, Says, Toast, is_its_own, own, toasts};
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, IntersectRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, SAFEARRAY},
            Ole::SafeArrayDestroy,
            Threading::GetCurrentThreadId,
        },
        UI::{
            Accessibility::*,
            HiDpi::GetDpiForWindow,
            Shell::{QUNS_ACCEPTS_NOTIFICATIONS, SHQueryUserNotificationState},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, BSTR, Interface, Result, w},
};

use crate::{
    home::own_name,
    language::number,
    log,
    programs::{name_of, program},
    window_list::{is_there, process_of},
};

/// How long Windows leaves one there, in seconds. The dock puts it away long before.
const LONG: usize = 300;
/// How often the window is read until something is in it, for how long at most, and then.
const FIRST: Duration = Duration::from_millis(20);
const EMPTY: Duration = Duration::from_millis(2000);
const AGAIN: Duration = Duration::from_millis(150);
/// Zalo at times closes its window for the next message and opens it again at once. Until this
/// has passed nothing of the app counts as gone.
const REOPENS: Duration = Duration::from_millis(400);
/// An app that uses its window again may show it with the last message still in it. That one is
/// only told again if nothing else has come for so long since it could be read: some take their
/// time after a long rest.
const OLD_WORDS: Duration = Duration::from_millis(1500);
/// And for so long if not even its size has changed, which Zalo sets anew for each message.
const OLD_WINDOW: Duration = Duration::from_secs(5);
/// A hidden window of an app that cannot be read is given back after this.
const UNREAD: Duration = Duration::from_millis(1000);
/// While its program is busy that does not count, for so long. What has been read already stays.
const BUSY: Duration = Duration::from_secs(5);
/// Windows leaves them for a little longer than the user chose.
const LONGER: Duration = Duration::from_millis(1500);

/// A new window has this long to become what looks like a notification.
const GROWS: Duration = Duration::from_millis(600);
/// What goes by itself after a time like this may have been one.
const PASSES: std::ops::Range<Duration> = Duration::from_secs(2)..Duration::from_secs(60);
/// The mark on a window that is hidden from here, for `give_back`. One more if it had layers.
const UNSEEN: &str = "TaskbarDockUnseen";
/// An app that hangs is not waited for any longer.
const ANSWERS_MS: u32 = 300;

thread_local! {
    /// What happened to windows since the last look.
    static HEARD: RefCell<Vec<(Change, isize)>> = const { RefCell::new(Vec::new()) };
    /// The apps whose own ones the dock shows, and those it knows of.
    static APPS: RefCell<BTreeMap<String, bool>> = const { RefCell::new(BTreeMap::new()) };
    /// So many messages the apps have told themselves.
    static MESSAGES: Cell<u64> = const { Cell::new(0) };
}

#[derive(Clone, Copy, PartialEq)]
enum Change {
    /// The window of Windows with notifications is there.
    Windows,
    /// A window of a program is there.
    New,
    Gone,
}

fn hwnd(window: isize) -> HWND {
    HWND(window as *mut c_void)
}

pub(crate) fn class_of(window: HWND) -> String {
    let mut class = [0; 40];
    // SAFETY: A plain question; the buffer carries its length.
    let count = unsafe { GetClassNameW(window, &mut class) } as usize;
    String::from_utf16_lossy(&class[..count])
}

fn exe_of(window: HWND) -> String {
    program(process_of(window.0 as isize)).exe
}

/// Whether this is a window of the program that shows the notifications of Windows.
fn is_host(window: HWND) -> bool {
    class_of(window) == CORE && exe_of(window).to_lowercase().ends_with(r"\shellexperiencehost.exe")
}

const CORE: &str = "Windows.UI.Core.CoreWindow";
/// What the notifications stand in there.
const FRAME: &str = "ToastCenterScrollViewer";

/// Whether it is a window of its own that stays over the others.
fn is_above(window: HWND) -> bool {
    // SAFETY: Plain questions.
    unsafe {
        GetAncestor(window, GA_ROOT) == window && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
    }
}

/// Whether a place on a screen is one for a notification: small, and in a corner on the right.
/// `chosen`: of an app that the user chose. Zalo makes its window a little wider with every
/// message, until it reaches far beyond the screen, so there only its left edge counts.
fn is_place(at: RECT, screen: RECT, scale: i32, chosen: bool) -> bool {
    let (wide, tall) = (at.right - at.left, at.bottom - at.top);
    let near = |a: i32, b: i32, most: i32| (a - b).abs() <= most * scale / 96;
    let across = if chosen {
        at.left >= (screen.left + screen.right) / 2
            && at.left < screen.right
            && at.right >= screen.right - 40 * scale / 96
    } else {
        wide <= 560 * scale / 96 && near(at.right, screen.right, 40)
    };
    across
        && wide >= 200 * scale / 96
        && (50 * scale / 96..=320 * scale / 96).contains(&tall)
        && (near(at.bottom, screen.bottom, 110) || near(at.top, screen.top, 60))
}

/// Whether a window looks like a notification: over the others, in its place, and not what
/// the user works in. Whether it shows is not asked.
fn is_like_one(window: HWND, chosen: bool) -> bool {
    let (mut at, mut about) =
        (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
    // SAFETY: Plain questions with valid outputs.
    unsafe {
        is_above(window)
            && GetWindowRect(window, &mut at).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about).as_bool()
            && GetForegroundWindow() != window
            && is_place(at, about.rcMonitor, GetDpiForWindow(window).max(96) as i32, chosen)
    }
}

fn is_seen(window: HWND) -> bool {
    // SAFETY: A plain question.
    unsafe { IsWindowVisible(window) }.as_bool()
}

fn file_of(exe: &str) -> String {
    exe.rsplit('\\').next().unwrap_or_default().to_lowercase()
}

/// Whether the dock shows the notifications that the program of this window draws.
fn is_chosen(window: HWND) -> bool {
    APPS.with_borrow(|apps| apps.values().any(|on| *on) && apps.get(&file_of(&exe_of(window))) == Some(&true))
}

fn is_known(file: &str) -> bool {
    APPS.with_borrow(|apps| apps.contains_key(file))
}

/// Whether it looks like a notification that the dock shows instead.
fn is_ours(window: HWND) -> bool {
    is_above(window) && is_chosen(window) && is_like_one(window, true)
}

/// Whether its program is there to hear of a new style. Windows would wait for it without end.
fn answers(window: HWND) -> bool {
    let how = SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT;
    // SAFETY: A message without any meaning; the time is limited.
    unsafe { SendMessageTimeoutW(window, WM_NULL, WPARAM(0), LPARAM(0), how, ANSWERS_MS, None) }.0 != 0
}

/// Has nobody see a window, nor click on it, or gives it back. Returns whether that worked.
fn hide(window: HWND, on: bool) -> bool {
    let name = own_name(UNSEEN);
    let (layered, through) = (WS_EX_LAYERED.0 as i32, WS_EX_TRANSPARENT.0 as i32);
    // SAFETY: Plain calls; they fail if the window is gone. The mark is a number.
    unsafe {
        let (style, mark) = (GetWindowLongW(window, GWL_EXSTYLE), GetPropW(window, &name).0 as isize);
        let unseen = || {
            let (mut alpha, mut how) = (255, LAYERED_WINDOW_ATTRIBUTES_FLAGS::default());
            let known = GetLayeredWindowAttributes(window, None, Some(&mut alpha), Some(&mut how));
            known.is_ok() && how.contains(LWA_ALPHA) && alpha == 0 && style & through != 0
        };
        // An app may have set its window up anew.
        if on && (mark == 0 || !unseen()) {
            if !answers(window) {
                return false;
            }
            let had = if mark == 0 { style & layered != 0 } else { mark != 1 };
            SetWindowLongW(window, GWL_EXSTYLE, style | layered | through);
            if SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA).is_err() {
                // It draws its layers itself.
                SetWindowLongW(window, GWL_EXSTYLE, style);
                return false;
            }
            return SetPropW(window, &name, Some(HANDLE((1 + isize::from(had)) as *mut c_void))).is_ok();
        }
        if !on && mark != 0 {
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            if !answers(window) {
                // It can be seen again. The mark stays, and with it the rest is made good later.
                return false;
            }
            let kept = if mark == 1 { !(layered | through) } else { !through };
            SetWindowLongW(window, GWL_EXSTYLE, style & kept);
            let _ = RemovePropW(window, &name);
        }
    }
    true
}

/// How long the user wants to see a notification.
pub fn usual_time() -> Duration {
    let chosen = number(w!(r"Control Panel\Accessibility"), w!("MessageDuration")).unwrap_or(5);
    Duration::from_secs(u64::from(chosen.clamp(5, 300))) + LONGER
}

fn stay(seconds: usize) {
    // SAFETY: This one takes a number in place of a pointer. Without the flags nothing is
    // written down.
    let done =
        unsafe { SystemParametersInfoW(SPI_SETMESSAGEDURATION, 0, Some(seconds as *mut c_void), Default::default()) };
    if let Err(e) = done {
        log!("toasts: Windows keeps its own time: {e}");
    }
}

/// The windows of Windows' own kind, which only come when they are asked for by their class.
fn cores() -> Vec<HWND> {
    let next = |last: Option<HWND>| {
        // SAFETY: Goes through the windows on the desktop; the class is a static text.
        unsafe { FindWindowExW(None, last, w!("Windows.UI.Core.CoreWindow"), None) }.ok()
    };
    std::iter::successors(next(None), |last| next(Some(*last))).collect()
}

unsafe extern "system" fn give_one_back(window: HWND, _: LPARAM) -> BOOL {
    hide(window, false);
    true.into()
}

/// Hides what the chosen apps have ready for their next one, and gives back those of others.
/// `ready` points to a `Vec<HWND>`, for those that are ready.
unsafe extern "system" fn prepare(window: HWND, ready: LPARAM) -> BOOL {
    if !is_seen(window) {
        let ours = is_ours(window);
        hide(window, ours);
        if ours {
            // SAFETY: The caller waits here and has nothing else use it.
            unsafe { &mut *(ready.0 as *mut Vec<HWND>) }.push(window);
        }
    } else if !is_chosen(window) {
        hide(window, false);
    }
    true.into()
}

/// Has Windows and the apps show their notifications as they always do. Does nothing if they
/// do so already.
pub fn give_back() {
    // SAFETY: Goes through the windows on the desktop.
    unsafe {
        let _ = EnumWindows(Some(give_one_back), LPARAM(0));
    }
    cores().into_iter().for_each(|window| _ = hide(window, false));
    let mut now = 0_u32;
    // SAFETY: Writes one number to a valid place.
    let known =
        unsafe { SystemParametersInfoW(SPI_GETMESSAGEDURATION, 0, Some((&raw mut now).cast()), Default::default()) };
    if known.is_ok() && now as usize == LONG {
        stay((usual_time() - LONGER).as_secs() as usize);
    }
}

/// What is told from here.
pub enum Heard {
    /// All that are there now.
    Now(Vec<Toast>),
    /// An app that draws its own, by the name of its file, which nobody has chosen yet.
    Own(String),
    /// The window of Windows stands there empty and takes no new one, or does so again. That
    /// is so when its service begins anew while one is on the screen, for as long as `LONG`.
    Stuck(bool),
}

enum Ask {
    Press(u64, Press),
    /// Those whose own ones the dock shows, and those it knows of.
    Apps(BTreeMap<String, bool>),
}

/// Listens on a thread of its own, until dropped.
pub struct Toasts {
    thread: u32,
    asks: Sender<Ask>,
    work: Option<JoinHandle<()>>,
}

impl Toasts {
    /// From now on only the dock shows them, as `on` hears of them.
    pub fn new(on: impl Fn(Heard) + Send + 'static) -> Option<Self> {
        let ((asks, asked), (ready, begins)) = (channel(), channel());
        let work = thread::Builder::new().name("toasts".into()).spawn(move || {
            // SAFETY: Both concern only this thread, for its whole life; to ask for a message
            // makes the queue that others post to.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = PeekMessageW(&mut MSG::default(), None, 0, 0, PM_NOREMOVE);
                let _ = ready.send(GetCurrentThreadId());
            }
            stay(LONG);
            if let Err(e) = listen(&asked, &on) {
                log!("toasts: Windows shows them itself: {e}");
            }
            on(Heard::Now(Vec::new()));
            give_back();
        });
        let work = work.inspect_err(|e| log!("toasts: no thread: {e}")).ok()?;
        Some(Self { thread: begins.recv().ok()?, asks, work: Some(work) })
    }

    pub fn press(&self, key: u64, what: Press) {
        self.ask(Ask::Press(key, what));
    }

    pub fn set_apps(&self, apps: BTreeMap<String, bool>) {
        self.ask(Ask::Apps(apps));
    }

    fn ask(&self, what: Ask) {
        if self.asks.send(what).is_ok() {
            self.post(WM_APP);
        }
    }

    fn post(&self, message: u32) {
        // SAFETY: Posting to a thread that is gone only fails.
        let _ = unsafe { PostThreadMessageW(self.thread, message, WPARAM(0), LPARAM(0)) };
    }
}

impl Drop for Toasts {
    fn drop(&mut self) {
        self.post(WM_QUIT);
        self.work.take().map(JoinHandle::join);
    }
}

unsafe extern "system" fn happened(
    _: HWINEVENTHOOK,
    event: u32,
    window: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != OBJID_WINDOW.0 || child != 0 {
        return;
    }
    let change = match event {
        EVENT_OBJECT_UNCLOAKED if is_host(window) => {
            // It takes Windows a tenth of a second from here to move something into it.
            hide(window, true);
            Change::Windows
        }
        EVENT_OBJECT_SHOW if is_above(window) => {
            // At once, before Windows draws the next picture. What it says is read later.
            hide(window, is_ours(window) && !is_busy());
            Change::New
        }
        EVENT_OBJECT_CLOAKED | EVENT_OBJECT_HIDE | EVENT_OBJECT_DESTROY => Change::Gone,
        _ => return,
    };
    HEARD.with_borrow_mut(|all| all.push((change, window.0 as isize)));
}

struct Hook(HWINEVENTHOOK);

impl Drop for Hook {
    fn drop(&mut self) {
        // SAFETY: Set by this thread and given back once.
        let _ = unsafe { UnhookWinEvent(self.0) };
    }
}

/// Whether this is what stands there, read while the window goes: the name still there, the
/// message gone.
fn is_half(stands: Option<&Toast>, found: Option<&Toast>) -> bool {
    stands
        .zip(found)
        .is_some_and(|(stands, found)| found.text.is_empty() && !stands.text.is_empty() && found.title == stands.title)
}

/// Whether a window that opens again has no new message yet. The name above may be new already,
/// so only the message counts.
fn is_old(old: &str, text: &str) -> bool {
    text.is_empty() || text == old
}

/// Whether a window that shows its last message again may still get another one. `size`: as it
/// was then and is now. `read`: how long it can be read already.
fn may_change((then, now): (Size, Size), read: Duration) -> bool {
    read < if then == now { OLD_WINDOW } else { OLD_WORDS }
}

/// What was told as the same words once more may have been the old ones after all. If others come
/// so soon after them they take their place, and never stand beside them.
const DOUBT: Duration = Duration::from_secs(10);
/// The name and the words may change one after the other. Only what stands there for so long is told.
const SETTLES: Duration = Duration::from_millis(60);

type Size = (i32, i32);

/// `(0, 0)` for one that is gone.
fn size_of_window(window: isize) -> Size {
    let mut at = RECT::default();
    // SAFETY: Writes to a valid place.
    let _ = unsafe { GetWindowRect(hwnd(window), &mut at) };
    (at.right - at.left, at.bottom - at.top)
}

/// A window with notifications in it.
struct Open {
    window: isize,
    came: Instant,
    /// Since when it can be read.
    read: Option<Instant>,
    /// Since when there is nothing to read.
    since: Instant,
    /// The program that draws it itself, and what the user calls that.
    own: Option<(String, String)>,
    says: Option<Says>,
    toasts: Vec<Toast>,
    parts: Vec<IUIAutomationElement>,
    /// The last message in it from the time before, and its size then, until there is another.
    old: Option<(String, Size)>,
    /// The number of the message in it.
    number: u64,
    /// When the last message was told once more, as nothing else came.
    doubt: Option<Instant>,
    /// What was read last and is not told yet, and since when it is there.
    settles: Option<(u64, Instant)>,
    /// Whether Windows shows it itself now, over what fills the screen.
    over: bool,
    /// Whether it is the frame for the notifications of Windows, with none in it.
    bare: bool,
}

impl Open {
    fn new(window: isize, own: Option<(String, String)>, old: Option<(String, Size)>) -> Self {
        let (now, toasts, parts) = (Instant::now(), Vec::new(), Vec::new());
        let (number, doubt, settles) = (0, None, None);
        Self {
            window,
            came: now,
            read: None,
            since: now,
            own,
            says: None,
            toasts,
            parts,
            old,
            number,
            doubt,
            settles,
            over: false,
            bare: false,
        }
    }

    /// Reads it anew. Returns whether it is worth another look.
    fn read(&mut self, reader: &Reader) -> bool {
        let begun = Instant::now();
        // Zalo does not answer while its big window opens or goes. To ask it all the same would
        // hold up this thread.
        let answers = self.own.is_none() || answers(hwnd(self.window));
        // While it goes there may be nothing to read any more.
        let read = if answers { reader.read(hwnd(self.window)).unwrap_or_default() } else { Vec::new() };
        let waits = self.own.is_some()
            && read.is_empty()
            && (!answers || begun.elapsed().as_millis() > ANSWERS_MS.into())
            && (!self.toasts.is_empty() || self.came.elapsed() < BUSY);
        if waits {
            self.since = Instant::now();
            return true;
        }
        let parts: Vec<Part> = read.iter().map(|(part, _)| part.clone()).collect();
        if self.own.as_ref().is_some_and(|(exe, _)| is_its_own(&parts, exe)) {
            // That one is for the app itself, and it must not wait.
            hide(hwnd(self.window), false);
        }
        let mut found = match &self.own {
            None => toasts(&parts),
            Some((exe, app)) => own(&parts, exe, app).into_iter().collect(),
        };
        let half = self.own.is_some() && is_half(self.toasts.first(), found.first());
        let old = self.old.as_ref().filter(|(old, _)| found.first().is_some_and(|toast| is_old(old, &toast.text)));
        let old = old.is_some_and(|(_, size)| {
            // Not since it came: an app that wakes up slowly shows the old one only then.
            may_change((*size, size_of_window(self.window)), self.read.get_or_insert_with(Instant::now).elapsed())
        });
        if half || old {
            self.since = Instant::now();
            return true;
        }
        if let Some(toast) = found.first().filter(|_| self.own.is_some()) {
            if self.is_unsettled(toast.key) {
                self.since = Instant::now();
                return true;
            }
            self.doubt =
                self.old.take().filter(|(old, _)| is_old(old, &toast.text)).map(|_| Instant::now()).or(self.doubt);
        }
        if self.own.is_none() && found.iter().any(|toast| toast.urgent) {
            // The dock is not there over a film, so Windows shows an alarm or a call then.
            self.over = is_busy();
            hide(hwnd(self.window), !self.over);
        } else {
            self.over = false;
        }
        self.bare = self.own.is_none() && found.is_empty() && parts.iter().any(|part| part.id == FRAME);
        if self.own.is_some() {
            found.iter_mut().for_each(|toast| toast.key = self.key(toast.key));
        }
        if found.is_empty() && self.toasts.is_empty() {
            // Something else of the same program, or nothing that can be read.
            if self.own.is_some() && self.since.elapsed() >= UNREAD {
                hide(hwnd(self.window), false);
            }
            return self.since.elapsed() < EMPTY;
        }
        if found.is_empty() {
            // The next one comes into the same window half a second later.
            self.since = Instant::now();
        }
        if self.own.is_some() && !found.is_empty() && !hide(hwnd(self.window), true) {
            return false;
        }
        self.parts = read.into_iter().map(|(_, element)| element).collect();
        self.toasts = found;
        true
    }

    /// Whether this came only now, and may still change.
    fn is_unsettled(&mut self, said: u64) -> bool {
        if self.says.as_ref().is_some_and(|says| says.is(said)) {
            self.settles = None;
            return false;
        }
        let (_, since) = *self.settles.insert(match self.settles {
            Some(known) if known.0 == said => known,
            _ => (said, Instant::now()),
        });
        let unsettled = since.elapsed() < SETTLES;
        self.settles = self.settles.filter(|_| unsettled);
        unsettled
    }

    /// A key of its own for each message of an app, whatever it says.
    fn key(&mut self, said: u64) -> u64 {
        let (now, size) = (Instant::now(), size_of_window(self.window));
        let same = self.says.as_ref().is_some_and(|says| says.is(said));
        let new = match &mut self.says {
            Some(says) => says.is_new(said, size, now),
            none => {
                *none = Some(Says::new(said, size, now));
                true
            }
        };
        // The first one leaves the doubt to the next, and the same words are always one more.
        if self.number == 0 || new && (same || self.doubt.take().is_none_or(|since| since.elapsed() >= DOUBT)) {
            MESSAGES.set(MESSAGES.get() + 1);
            self.number = MESSAGES.get();
        }
        self.number
    }

    fn press(&self, toast: &Toast, what: Press) -> Result<()> {
        let invoke = |part: usize| {
            // SAFETY: Calls to live objects; whatever is gone gives an error.
            unsafe { self.parts[part].GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)?.Invoke() }
        };
        match what {
            Press::Body if self.own.is_some() => click(hwnd(self.window), &self.parts[toast.whole]),
            Press::Body => invoke(toast.whole),
            // One of an app goes when the app wants it to.
            Press::Away => toast.cross.map_or(Ok(()), invoke),
            Press::Button(n, typed) => {
                let Some(button) = toast.buttons.get(n) else { return Ok(()) };
                if let (Some(typed), Some((field, _))) = (typed, &toast.field) {
                    // SAFETY: As above.
                    unsafe {
                        let value =
                            self.parts[*field].GetCurrentPatternAs::<IUIAutomationValuePattern>(UIA_ValuePatternId)?;
                        value.SetValue(&BSTR::from(typed))?;
                    }
                    // The button can only be pressed once Windows has seen the text.
                    let end = Instant::now() + Duration::from_millis(500);
                    while invoke(button.part).is_err() {
                        if Instant::now() >= end {
                            return invoke(button.part);
                        }
                        thread::sleep(FIRST);
                    }
                    return Ok(());
                }
                invoke(button.part)
            }
        }
    }
}

/// Clicks on a part of a window that nobody sees.
fn click(window: HWND, part: &IUIAutomationElement) -> Result<()> {
    // SAFETY: Plain calls; messages to a window that is gone fail.
    unsafe {
        // A long text may go on far below the window.
        let (all, mut frame, mut at) = (part.CurrentBoundingRectangle()?, RECT::default(), RECT::default());
        GetWindowRect(window, &mut frame)?;
        if !IntersectRect(&mut at, &all, &frame).as_bool() {
            at = frame;
        }
        let mut at = POINT { x: (at.left + at.right) / 2, y: (at.top + at.bottom) / 2 };
        let mut on = at;
        let _ = ScreenToClient(window, &mut on);
        let child = ChildWindowFromPointEx(window, on, CWP_SKIPINVISIBLE | CWP_SKIPDISABLED);
        let to = if child.is_invalid() { window } else { child };
        let _ = ScreenToClient(to, &mut at);
        let place = LPARAM((at.y << 16 | at.x & 0xffff) as isize);
        PostMessageW(Some(to), WM_MOUSEMOVE, WPARAM(0), place)?;
        PostMessageW(Some(to), WM_LBUTTONDOWN, WPARAM(1), place)?;
        PostMessageW(Some(to), WM_LBUTTONUP, WPARAM(0), place)
    }
}

/// Whether the user looks at something that no notification should cover.
pub(crate) fn is_busy() -> bool {
    // SAFETY: A plain question.
    unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state != QUNS_ACCEPTS_NOTIFICATIONS)
}

fn listen(asked: &Receiver<Ask>, on: &dyn Fn(Heard)) -> Result<()> {
    let reader = Reader::new()?;
    let hook = |from, to| {
        let how = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
        // SAFETY: The function lives as long as the program; the hook is given back at the end.
        Hook(unsafe { SetWinEventHook(from, to, None, Some(happened), 0, 0, how) })
    };
    // One may be there already.
    for window in cores().into_iter().filter(|window| is_there(window.0 as isize) && is_host(*window)) {
        hide(window, true);
        HEARD.with_borrow_mut(|all| all.push((Change::Windows, window.0 as isize)));
    }
    let _hooks = [hook(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED), hook(EVENT_OBJECT_DESTROY, EVENT_OBJECT_HIDE)];
    let (mut open, mut told): (Vec<Open>, Vec<Toast>) = (Vec::new(), Vec::new());
    // Since when an app shows nothing any more of what it has told.
    let mut closed: Option<Instant> = None;
    // The last message in each window of an app: it may be there still when that opens again.
    let mut said: HashMap<isize, (String, Size)> = HashMap::new();
    // The window of Windows that takes no new ones.
    let mut stuck: Option<isize> = None;
    // New windows, and those that may be of an app which the user does not know of yet.
    let mut new: Vec<(isize, Instant)> = Vec::new();
    let mut passing: Vec<(isize, Instant, String)> = Vec::new();
    loop {
        let heard = HEARD.with_borrow(|all| !all.is_empty());
        let wait =
            if heard || !new.is_empty() || open.iter().any(|open| open.toasts.is_empty() || open.settles.is_some()) {
                FIRST.as_millis() as u32
            } else if !open.is_empty() || closed.is_some() {
                AGAIN.as_millis() as u32
            } else {
                u32::MAX
            };
        let mut msg = MSG::default();
        // SAFETY: Waits and takes this thread's own messages; the hook is called meanwhile.
        unsafe {
            MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT);
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                DispatchMessageW(&msg);
            }
        }
        for ask in asked.try_iter() {
            match ask {
                Ask::Apps(all) => {
                    APPS.set(all);
                    open.retain(|open| open.own.is_none() || is_chosen(hwnd(open.window)));
                    let mut ready: Vec<HWND> = Vec::new();
                    // SAFETY: Goes through the windows on the desktop, and is done with `ready` then.
                    unsafe {
                        let _ = EnumWindows(Some(prepare), LPARAM(&raw mut ready as isize));
                    }
                    for window in ready.into_iter().filter(|window| answers(*window)) {
                        let parts = reader.read(window).unwrap_or_default().into_iter().map(|(part, _)| part);
                        if let Some(last) = own(&parts.collect::<Vec<_>>(), "", &name_of(None, &exe_of(window))) {
                            said.insert(window.0 as isize, (last.text, size_of_window(window.0 as isize)));
                        }
                    }
                }
                Ask::Press(key, what) => {
                    let both = |open: &Open| open.toasts.iter().find(|toast| toast.key == key).cloned();
                    if let Some((open, toast)) = open.iter().find_map(|open| Some((open, both(open)?)))
                        && let Err(e) = open.press(&toast, what)
                    {
                        log!("toasts: a button could not be pressed: {e}");
                    }
                }
            }
        }
        for (change, window) in HEARD.take() {
            open.retain(|open| open.window != window);
            if stuck.take_if(|stuck| *stuck == window).is_some() {
                on(Heard::Stuck(false));
            }
            match change {
                Change::Windows => {
                    open.push(Open::new(window, None, None));
                }
                Change::New => new.push((window, Instant::now())),
                Change::Gone => {
                    // One of a chosen app stays as it is, for the next one in it.
                    if !is_chosen(hwnd(window)) {
                        hide(hwnd(window), false);
                    }
                    // SAFETY: A plain question.
                    if !unsafe { IsWindow(Some(hwnd(window))) }.as_bool() {
                        said.remove(&window);
                    }
                    new.retain(|(known, _)| *known != window);
                    if let Some(at) = passing.iter().position(|(known, ..)| *known == window) {
                        let (_, since, name) = passing.swap_remove(at);
                        if PASSES.contains(&since.elapsed()) && !is_known(&name) {
                            on(Heard::Own(name));
                        }
                    }
                }
            }
        }
        new.retain(|&(window, since)| {
            let (at, chosen) = (hwnd(window), is_chosen(hwnd(window)));
            if !is_seen(at) || !is_like_one(at, chosen) {
                let waits = since.elapsed() < GROWS;
                if !waits && is_seen(at) {
                    hide(at, false);
                }
                return waits;
            }
            let (exe, class) = (exe_of(at), class_of(at));
            let name = file_of(&exe);
            // Windows' own programs draw much that is small and in a corner.
            let is_app = !name.is_empty() && class != CORE && class != "tooltips_class32" && class != "#32768";
            if !is_app || exe.to_lowercase().starts_with(r"c:\windows\") || is_busy() {
                hide(at, false);
                return false;
            }
            if chosen {
                hide(at, true);
                let own = Some((exe.clone(), name_of(None, &exe)));
                open.push(Open::new(window, own, said.get(&window).cloned()));
            } else if !is_known(&name) {
                passing.retain(|(known, ..)| *known != window);
                passing.push((window, since, name));
            }
            false
        });
        open.retain_mut(|open| {
            let stays = open.read(&reader);
            if !stays {
                hide(hwnd(open.window), false);
                if open.bare && is_there(open.window) {
                    stuck = Some(open.window);
                    on(Heard::Stuck(true));
                }
            }
            if let (Some(_), Some(toast)) = (&open.own, open.toasts.first())
                && !toast.text.is_empty()
            {
                said.insert(open.window, (toast.text.clone(), size_of_window(open.window)));
            }
            stays
        });
        let mut now: Vec<Toast> =
            open.iter().filter(|open| !open.over).flat_map(|open| open.toasts.iter().cloned()).collect();
        let is_closed = |toast: &&Toast| !toast.exe.is_empty() && now.iter().all(|now| now.exe != toast.exe);
        let left: Vec<Toast> = told.iter().filter(is_closed).cloned().collect();
        let waits = open.iter().any(|open| open.old.is_some());
        if left.is_empty() || !waits && closed.is_some_and(|since| since.elapsed() >= REOPENS) {
            closed = None;
        } else {
            closed.get_or_insert_with(Instant::now);
            now.extend(left);
        }
        if now != told {
            on(Heard::Now(now.clone()));
            told = now;
        }
    }
}

struct Reader {
    automation: IUIAutomation,
    all: IUIAutomationCondition,
    /// What to bring along with each part, or every answer would be a question of its own.
    along: IUIAutomationCacheRequest,
}

impl Reader {
    fn new() -> Result<Self> {
        // SAFETY: Plain calls to new objects.
        unsafe {
            let automation: IUIAutomation = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            // An app that hangs must not hold up the end of the dock for half a minute.
            let patience: IUIAutomation2 = automation.cast()?;
            patience.SetConnectionTimeout(1000)?;
            patience.SetTransactionTimeout(1000)?;
            let along = automation.CreateCacheRequest()?;
            for what in
                [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_AutomationIdPropertyId, UIA_IsEnabledPropertyId]
            {
                along.AddProperty(what)?;
            }
            Ok(Self { all: automation.CreateTrueCondition()?, along, automation })
        }
    }

    /// All parts of a window, in their order.
    fn read(&self, window: HWND) -> Result<Vec<(Part, IUIAutomationElement)>> {
        // SAFETY: Plain calls to live objects.
        unsafe {
            let found = self.automation.ElementFromHandle(window)?;
            let found = found.FindAllBuildCache(TreeScope_Descendants, &self.all, &self.along)?;
            let one = |n| {
                let element = found.GetElement(n)?;
                let id = element.CachedAutomationId()?.to_string();
                let kind = match element.CachedControlType()? {
                    kind if kind == UIA_TextControlTypeId => Kind::Text,
                    kind if [UIA_ButtonControlTypeId, UIA_HyperlinkControlTypeId].contains(&kind) => Kind::Button,
                    kind if kind == UIA_EditControlTypeId => Kind::Field,
                    kind if kind == UIA_ComboBoxControlTypeId => Kind::Choice,
                    _ => Kind::Other,
                };
                let key = if id.ends_with("ToastView") { key_of(element.GetRuntimeId()?) } else { 0 };
                let on = element.CachedIsEnabled()?.as_bool();
                Ok((Part { kind, id, name: element.CachedName()?.to_string(), on, key }, element))
            };
            (0..found.Length()?).map(one).collect()
        }
    }
}

/// One number for the row of numbers by which a part is known, which is given back.
fn key_of(numbers: *mut SAFEARRAY) -> u64 {
    // SAFETY: A row of 32 bit numbers from Windows, ours to give back.
    unsafe {
        let Some(row) = numbers.as_ref() else { return 0 };
        let all = std::slice::from_raw_parts(row.pvData.cast::<u32>(), row.rgsabound[0].cElements as usize);
        let key =
            all.iter().fold(0xcbf2_9ce4_8422_2325, |key: u64, n| (key ^ u64::from(*n)).wrapping_mul(0x100_0000_01b3));
        let _ = SafeArrayDestroy(numbers);
        key
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_read_while_it_goes_has_no_new_message() {
        let toast = |title: &str, text: &str| Toast { title: title.into(), text: text.into(), ..Default::default() };
        let (whole, half) = (toast("Mai", "one"), toast("Mai", ""));
        assert!(is_half(Some(&whole), Some(&half)));
        assert!(!is_half(Some(&whole), Some(&toast("Mai", "two"))) && !is_half(Some(&whole), Some(&toast("An", ""))));
        assert!(!is_half(None, Some(&half)) && !is_half(Some(&whole), None) && !is_half(Some(&half), Some(&half)));
        assert!(is_old("one", "one") && is_old("one", "") && !is_old("one", "two"));
    }

    #[test]
    fn an_app_that_wakes_up_slowly_has_time_for_its_new_message() {
        let (same, grown) = (((622, 149), (622, 149)), ((622, 149), (624, 149)));
        let at = Duration::from_millis;
        // Nothing was done to the window yet: what is in it is the old one.
        assert!(may_change(same, at(4000)) && !may_change(same, at(5000)));
        // The size came first, the words follow. If they do not, somebody wrote the same again.
        assert!(may_change(grown, at(1400)) && !may_change(grown, at(1500)));
    }

    #[test]
    fn a_message_soon_after_the_last_one_was_told_again_takes_its_place() {
        let mut open = Open::new(0, None, None);
        open.doubt = Some(Instant::now());
        let old = open.key(1);
        assert_eq!((open.key(1), open.key(2)), (old, old));
        // What follows is news of its own.
        assert!(open.key(3) != old);
        // The same words once more are no correction, even while in doubt.
        let mut open = Open::new(0, None, None);
        (open.doubt, open.number) = (Some(Instant::now()), 1);
        open.says = Instant::now().checked_sub(Duration::from_secs(1)).map(|then| Says::new(1, (5, 5), then));
        let first = open.key(1);
        thread::sleep(Duration::from_millis(320));
        assert!(open.key(1) != first);
        // Without a doubt every message is.
        let mut open = Open::new(0, None, None);
        assert!(open.key(1) != open.key(2));
    }

    #[test]
    fn a_window_that_grows_beyond_the_screen_is_still_a_notification_of_a_chosen_app() {
        let screen = RECT { left: 0, top: 0, right: 3200, bottom: 2000 };
        let is = |left, top, wide, tall, chosen| {
            let at = RECT { left, top, right: left + wide, bottom: top + tall };
            is_place(at, screen, 192, chosen)
        };
        // Zalo's, as measured: it begins in the corner and grows with every message.
        assert!(is(2576, 1848, 640, 154, false) && is(2576, 1848, 640, 154, true));
        assert!([762, 804, 3000].iter().all(|wide| is(2576, 1848, *wide, 154, true)));
        assert!(!is(2576, 1848, 804, 154, false));
        // Its other windows: across the screen, in the middle, or as tall as a list.
        assert!(!is(-11, 77, 3223, 1934, true) && !is(716, 408, 1783, 1410, true) && !is(2576, 700, 640, 154, true));
        assert!(!is(2576, 1200, 640, 800, true) && !is(1300, 1848, 640, 154, true));
    }

    #[test]
    fn windows_has_all_that_the_reader_needs() {
        let (tell, told) = std::sync::mpsc::channel();
        crate::com::aside("reader", move || tell.send(Reader::new().map(drop)).unwrap());
        told.recv().unwrap().unwrap();
    }
}
