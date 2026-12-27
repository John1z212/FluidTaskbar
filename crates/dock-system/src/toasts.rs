//! The notifications Windows shows, for the dock to show them in its own way. The window in
//! which Windows does it stays, only nobody sees it: so everything on it still works, and
//! whatever Windows keeps silent, or does not show over a film, does not come here either.
//!
//! Some apps draw notifications in a small window of their own. Those of the apps the user
//! chose are read and hidden in the same way, but only once they could be read.
//!
//! Nothing Windows remembers is changed. Only until the user signs out it leaves them on the
//! screen for longer, as the dock says when they go. `give_back` ends both.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    ffi::c_void,
    sync::mpsc::{Receiver, Sender, channel},
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

use dock_core::toasts::{Kind, Part, Press, Toast, own, toasts};
use windows::{
    Win32::{
        Foundation::{COLORREF, HANDLE, HWND, LPARAM, POINT, RECT, WPARAM},
        Graphics::Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow, ScreenToClient},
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
    core::{BOOL, BSTR, Interface, PCWSTR, Result, w},
};

use crate::{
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
const AGAIN: Duration = Duration::from_millis(300);
/// Windows leaves them for a little longer than the user chose.
const LONGER: Duration = Duration::from_millis(1500);

/// A new window has this long to become what looks like a notification.
const GROWS: Duration = Duration::from_millis(600);
/// What goes by itself after a time like this may have been one.
const PASSES: std::ops::Range<Duration> = Duration::from_secs(2)..Duration::from_secs(60);
/// The mark on a window that is hidden from here, for `give_back`. One more if it had layers.
const UNSEEN: PCWSTR = w!("TaskbarDockUnseen");

thread_local! {
    /// What happened to windows since the last look.
    static HEARD: RefCell<Vec<(Change, isize)>> = const { RefCell::new(Vec::new()) };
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

fn class_of(window: HWND) -> String {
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

/// Whether it is a window of its own that stays over the others.
fn is_above(window: HWND) -> bool {
    // SAFETY: Plain questions.
    unsafe {
        GetAncestor(window, GA_ROOT) == window && GetWindowLongW(window, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0
    }
}

/// Whether a window looks like a notification: small, over the others, in a corner on the
/// right, and not what the user works in.
fn is_like_one(window: HWND) -> bool {
    let (mut at, mut about) =
        (RECT::default(), MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() });
    // SAFETY: Plain questions with valid outputs.
    unsafe {
        let style = WINDOW_EX_STYLE(GetWindowLongW(window, GWL_EXSTYLE) as u32);
        let asked = GetWindowRect(window, &mut at).is_ok()
            && GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut about).as_bool();
        if !asked
            || !style.contains(WS_EX_TOPMOST)
            || !IsWindowVisible(window).as_bool()
            || GetForegroundWindow() == window
        {
            return false;
        }
        let (wide, tall, screen) = (at.right - at.left, at.bottom - at.top, about.rcMonitor);
        let scale = GetDpiForWindow(window).max(96) as i32;
        let near = |a: i32, b: i32, most: i32| (a - b).abs() <= most * scale / 96;
        (200 * scale / 96..=560 * scale / 96).contains(&wide)
            && (50 * scale / 96..=320 * scale / 96).contains(&tall)
            && near(at.right, screen.right, 40)
            && (near(at.bottom, screen.bottom, 110) || near(at.top, screen.top, 60))
    }
}

/// Has nobody see a window, nor click on it, or gives it back. Returns whether that worked.
fn hide(window: HWND, on: bool) -> bool {
    let (layered, through) = (WS_EX_LAYERED.0 as i32, WS_EX_TRANSPARENT.0 as i32);
    // SAFETY: Plain calls; they fail if the window is gone. The mark is a number.
    unsafe {
        let (style, mark) = (GetWindowLongW(window, GWL_EXSTYLE), GetPropW(window, UNSEEN).0 as isize);
        if on && mark == 0 {
            let had = style & layered != 0;
            SetWindowLongW(window, GWL_EXSTYLE, style | layered | through);
            if SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA).is_err() {
                // It draws its layers itself.
                SetWindowLongW(window, GWL_EXSTYLE, style);
                return false;
            }
            return SetPropW(window, UNSEEN, Some(HANDLE((1 + isize::from(had)) as *mut c_void))).is_ok();
        }
        if !on && mark != 0 {
            let _ = SetLayeredWindowAttributes(window, COLORREF(0), 255, LWA_ALPHA);
            let kept = if mark == 1 { !(layered | through) } else { !through };
            SetWindowLongW(window, GWL_EXSTYLE, style & kept);
            let _ = RemovePropW(window, UNSEEN);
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
        EVENT_OBJECT_SHOW if is_above(window) => Change::New,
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

/// A window with notifications in it.
struct Open {
    window: isize,
    since: Instant,
    /// The program that draws it itself, and what the user calls that.
    own: Option<(String, String)>,
    toasts: Vec<Toast>,
    parts: Vec<IUIAutomationElement>,
}

impl Open {
    /// Reads it anew. Returns whether it is worth another look.
    fn read(&mut self, reader: &Reader) -> bool {
        // While it goes there may be nothing to read any more.
        let read = reader.read(hwnd(self.window)).unwrap_or_default();
        let parts: Vec<Part> = read.iter().map(|(part, _)| part.clone()).collect();
        let found = match &self.own {
            None => toasts(&parts),
            Some((exe, app)) => own(&parts, exe, app).into_iter().collect(),
        };
        if found.is_empty() && self.toasts.is_empty() {
            // Something else of the same program, or nothing that can be read.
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
        let at = part.CurrentBoundingRectangle()?;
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
fn is_busy() -> bool {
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
    let mut apps = BTreeMap::new();
    // New windows, and those that may be of an app which the user does not know of yet.
    let mut new: Vec<(isize, Instant)> = Vec::new();
    let mut passing: Vec<(isize, Instant, String)> = Vec::new();
    loop {
        let heard = HEARD.with_borrow(|all| !all.is_empty());
        let wait = if heard || !new.is_empty() || open.iter().any(|open| open.toasts.is_empty()) {
            FIRST.as_millis() as u32
        } else if !open.is_empty() {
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
                Ask::Apps(all) => apps = all,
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
            match change {
                Change::Windows => {
                    let since = Instant::now();
                    open.push(Open { window, since, own: None, toasts: Vec::new(), parts: Vec::new() });
                }
                Change::New => new.push((window, Instant::now())),
                Change::Gone => {
                    hide(hwnd(window), false);
                    new.retain(|(known, _)| *known != window);
                    if let Some(at) = passing.iter().position(|(known, ..)| *known == window) {
                        let (_, since, name) = passing.swap_remove(at);
                        if PASSES.contains(&since.elapsed()) && !apps.contains_key(&name) {
                            on(Heard::Own(name));
                        }
                    }
                }
            }
        }
        new.retain(|&(window, since)| {
            if !is_like_one(hwnd(window)) {
                return since.elapsed() < GROWS;
            }
            let (exe, class) = (exe_of(hwnd(window)), class_of(hwnd(window)));
            let name = exe.rsplit('\\').next().unwrap_or_default().to_lowercase();
            // Windows' own programs draw much that is small and in a corner.
            let is_app = !name.is_empty() && class != CORE && class != "tooltips_class32" && class != "#32768";
            if !is_app || exe.to_lowercase().starts_with(r"c:\windows\") || is_busy() {
                return false;
            }
            if apps.get(&name) == Some(&true) {
                let own = Some((exe.clone(), name_of(None, &exe)));
                open.push(Open { window, since: Instant::now(), own, toasts: Vec::new(), parts: Vec::new() });
            } else if !apps.contains_key(&name) {
                passing.retain(|(known, ..)| *known != window);
                passing.push((window, since, name));
            }
            false
        });
        open.retain_mut(|open| {
            let stays = open.read(&reader);
            if !stays {
                hide(hwnd(open.window), false);
            }
            stays
        });
        let now: Vec<Toast> = open.iter().flat_map(|open| open.toasts.iter().cloned()).collect();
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
    fn windows_has_all_that_the_reader_needs() {
        let (tell, told) = std::sync::mpsc::channel();
        crate::com::aside("reader", move || tell.send(Reader::new().map(drop)).unwrap());
        told.recv().unwrap().unwrap();
    }
}
