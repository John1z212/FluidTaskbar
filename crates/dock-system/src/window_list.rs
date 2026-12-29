//! The windows of all programs, and the news about them.

use std::{
    cell::{Cell, OnceCell},
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    sync::{
        LazyLock,
        atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed},
    },
    thread,
    time::Duration,
};

use dock_core::{WindowId, air::Seen, apps::Window, geometry::Rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWINDOWATTRIBUTE, DwmGetWindowAttribute},
            Gdi::{
                GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint,
                MonitorFromRect, MonitorFromWindow,
            },
        },
        Storage::EnhancedStorage::{
            PKEY_AppUserModel_ID, PKEY_AppUserModel_RelaunchCommand, PKEY_AppUserModel_RelaunchDisplayNameResource,
            PKEY_AppUserModel_RelaunchIconResource,
        },
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            LibraryLoader::{GetModuleHandleW, GetProcAddress},
        },
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            Input::KeyboardAndMouse::GetDoubleClickTime,
            Shell::{
                IVirtualDesktopManager,
                PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow},
                QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState, VirtualDesktopManager,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, PWSTR, Result, interface, s, w},
};

use crate::{
    log,
    programs::{Program, name_of, program, take},
    toasts::class_of,
};

// Not in the `windows` crate: the plain codes with the "high bit" set.
const HSHELL_RUDEAPPACTIVATED: u32 = HSHELL_WINDOWACTIVATED | 0x8000;
const HSHELL_FLASH: u32 = HSHELL_REDRAW | 0x8000;
// Not documented, but what the taskbar itself goes by. The message for other bars comes up
// to two seconds later.
const HSHELL_FULLSCREENENTER: u32 = 53;
const HSHELL_FULLSCREENEXIT: u32 = 54;

pub fn hwnd(id: WindowId) -> HWND {
    HWND(id as *mut c_void)
}

/// Whether a window gets a place on the taskbar, by the rules of Windows.
fn belongs_on_taskbar(style: u32, ex_style: u32, owned: bool) -> bool {
    let has = |flag: u32| ex_style & flag != 0;
    let plain = !owned && !has(WS_EX_TOOLWINDOW.0) && !has(WS_EX_NOACTIVATE.0);
    style & WS_CHILD.0 == 0 && (has(WS_EX_APPWINDOW.0) || plain)
}

fn styles(id: WindowId) -> (u32, u32) {
    // SAFETY: Plain questions.
    unsafe { (GetWindowLongPtrW(hwnd(id), GWL_STYLE) as u32, GetWindowLongPtrW(hwnd(id), GWL_EXSTYLE) as u32) }
}

/// What the window manager knows. Left as it is if the window is gone.
fn dwm<T>(id: WindowId, what: DWMWINDOWATTRIBUTE, mut answer: T) -> T {
    // SAFETY: `answer` has the size given.
    let _ = unsafe { DwmGetWindowAttribute(hwnd(id), what, (&raw mut answer).cast(), size_of::<T>() as u32) };
    answer
}

/// Whether anybody can see it: windows on other desktops, and apps Windows keeps ready, are
/// cloaked.
pub fn is_there(id: WindowId) -> bool {
    // SAFETY: Plain question.
    unsafe { IsWindowVisible(hwnd(id)) }.as_bool() && dwm(id, DWMWA_CLOAKED, 0u32) == 0
}

pub(crate) fn is_shown(id: WindowId) -> bool {
    belongs(id) && is_there(id)
}

fn belongs(id: WindowId) -> bool {
    let (style, ex_style) = styles(id);
    // SAFETY: Plain question.
    let owned = unsafe { GetWindow(hwnd(id), GW_OWNER) }.is_ok_and(|owner| !owner.is_invalid());
    belongs_on_taskbar(style, ex_style, owned)
}

pub fn process_of(id: WindowId) -> u32 {
    let mut pid = 0;
    // SAFETY: A valid output.
    unsafe { GetWindowThreadProcessId(hwnd(id), Some(&mut pid)) };
    pid
}

/// The window of a program that hangs, if `id` is what Windows shows and moves in its place. The
/// taskbar asks this too; it is not documented, so a Windows without it only knows `id`.
fn behind(id: WindowId) -> WindowId {
    type Behind = unsafe extern "system" fn(HWND) -> HWND;
    static ASK: LazyLock<Option<Behind>> = LazyLock::new(|| {
        // SAFETY: The function has had this name and these arguments since Windows Vista.
        unsafe {
            let ask = GetProcAddress(GetModuleHandleW(w!("user32.dll")).ok()?, s!("HungWindowFromGhostWindow"))?;
            Some(std::mem::transmute::<unsafe extern "system" fn() -> isize, Behind>(ask))
        }
    });
    if class_of(hwnd(id)) != "Ghost" {
        return id;
    }
    // SAFETY: A plain question, which gives nothing for any other window.
    ASK.map(|ask| unsafe { ask(hwnd(id)) }.0 as WindowId).filter(|real| *real != 0).unwrap_or(id)
}

/// Each window with the one it stands for, without those that Windows has put another one in
/// place of. Both can be seen, as far as Windows tells.
fn once_each(
    shown: impl Iterator<Item = WindowId>,
    behind: impl Fn(WindowId) -> WindowId,
) -> Vec<(WindowId, WindowId)> {
    let mut all: Vec<_> = shown.map(|id| (id, behind(id))).collect();
    let replaced: Vec<_> = all.iter().filter(|(id, real)| id != real).map(|(_, real)| *real).collect();
    all.retain(|(id, _)| !replaced.contains(id));
    all
}

/// The program that a window belongs to. Apps of the Store stand in a frame of Windows.
pub fn owner_of(id: WindowId) -> u32 {
    let id = behind(id);
    let frame = process_of(id);
    // SAFETY: Plain lookup.
    let inside = unsafe { FindWindowExW(Some(hwnd(id)), None, w!("Windows.UI.Core.CoreWindow"), None) };
    inside.map(|inside| process_of(inside.0 as WindowId)).ok().filter(|pid| *pid != 0).unwrap_or(frame)
}

/// All windows there are, from the top to the bottom.
fn all() -> Vec<WindowId> {
    unsafe extern "system" fn each(hwnd: HWND, all: LPARAM) -> BOOL {
        // SAFETY: The address of the list below, which outlives the call.
        unsafe { (*(all.0 as *mut Vec<WindowId>)).push(hwnd.0 as WindowId) };
        true.into()
    }
    let mut all = Vec::with_capacity(256);
    // SAFETY: As above.
    let _ = unsafe { EnumWindows(Some(each), LPARAM(&raw mut all as isize)) };
    all
}

/// These windows from the top to the bottom, without those that are gone.
pub fn from_the_top(windows: &[WindowId]) -> Vec<WindowId> {
    all().into_iter().filter(|window| windows.contains(window)).collect()
}

/// The one of these windows that lies above the others.
pub fn topmost(windows: &[WindowId]) -> Option<WindowId> {
    all().into_iter().find(|window| windows.contains(window))
}

/// What a window of the dock goes below when it lies above all others: `HWND_TOPMOST`, or the
/// picture that another program than `own` draws around the pointer, or instead of it. The dock
/// would hide that one until its program looks after it again.
fn below_what(own: u32) -> HWND {
    let mut pointer = POINT::default();
    // SAFETY: A valid output.
    if unsafe { GetCursorPos(&mut pointer) }.is_err() {
        return HWND_TOPMOST;
    }
    let mut below = HWND_TOPMOST;
    // A list, for going from one to the next ends too early when one of them goes meanwhile.
    for id in all() {
        let has = |what: WINDOW_EX_STYLE| styles(id).1 & what.0 == what.0;
        if process_of(id) == own || !is_there(id) {
            continue;
        }
        let mut r = RECT::default();
        // SAFETY: A valid output, left empty if the window is gone.
        let _ = unsafe { GetWindowRect(hwnd(id), &mut r) };
        let around = (r.left..r.right).contains(&pointer.x) && (r.top..r.bottom).contains(&pointer.y);
        if !around || !has(WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT) {
            break;
        }
        below = hwnd(id);
    }
    below
}

/// Shows a window of the dock, one that is always on top, above all others there and in this
/// size, but leaves the keyboard where it is. Without `first` it keeps its place among them.
pub fn lay_on_top(window: HWND, at: Rect, first: bool) -> Result<()> {
    let flags = SWP_NOACTIVATE | SWP_SHOWWINDOW | if first { Default::default() } else { SWP_NOZORDER };
    // SAFETY: `window` belongs to the caller, the other one only orders it.
    let put = |below| unsafe { SetWindowPos(window, Some(below), at.l, at.t, at.width(), at.height(), flags) };
    // The other one may have gone in the meantime.
    put(if first { below_what(std::process::id()) } else { HWND_TOPMOST }).or_else(|_| put(HWND_TOPMOST))
}

/// Windows has no documented way to ask which app a window without an id belongs to; its own
/// taskbar asks this, unchanged since Windows 8. Only the one call that is needed has its
/// real form.
#[interface("de25675a-72de-44b4-9373-05170450c140")]
unsafe trait IApplicationResolver: IUnknown {
    unsafe fn get_app_id_for_shortcut(&self) -> HRESULT;
    unsafe fn get_app_id_for_shortcut_object(&self) -> HRESULT;
    unsafe fn get_app_id_for_window(
        &self,
        hwnd: HWND,
        id: *mut PWSTR,
        pinning_prevented: *mut BOOL,
        explicit: *mut BOOL,
        shortcut_valid: *mut BOOL,
    ) -> HRESULT;
}

const APPLICATION_RESOLVER: GUID = GUID::from_u128(0x660b90c8_73a9_4b58_8cae_355b7f55341b);

fn resolver() -> Option<IApplicationResolver> {
    // SAFETY: A plain call; the interface is asked for by its number.
    unsafe { CoCreateInstance(&APPLICATION_RESOLVER, None, CLSCTX_INPROC_SERVER) }.ok()
}

/// The app the taskbar of Windows would put this window with. A program can say so for itself
/// without its windows showing it.
fn known_as(resolver: &IApplicationResolver, id: WindowId) -> Option<String> {
    let (mut app, mut a, mut b, mut c) = (PWSTR::null(), BOOL(0), BOOL(0), BOOL(0));
    // SAFETY: Valid outputs; the text is ours to free.
    let app = unsafe {
        let told = resolver.get_app_id_for_window(hwnd(id), &mut app, &mut a, &mut b, &mut c);
        let app = take(app);
        told.is_ok().then_some(app)
    };
    app.filter(|app| !app.is_empty())
}

/// Reads the list of windows. Remembers what does not change, as that is most of the work.
#[derive(Default)]
pub struct WindowReader {
    programs: HashMap<u32, Program>,
    names: HashMap<String, String>,
    /// What Windows said about the windows without an id. Asking takes up to 7 ms.
    known_as: HashMap<(WindowId, u32), Option<String>>,
    desktops: OnceCell<Option<IVirtualDesktopManager>>,
    resolver: OnceCell<Option<IApplicationResolver>>,
}

impl WindowReader {
    /// Every window that belongs on the taskbar, also those on other virtual desktops if
    /// `everywhere`. The calling thread needs COM. Never waits for another program.
    pub fn list(&mut self, everywhere: bool) -> Vec<Window> {
        let shown = |id: &WindowId| is_shown(*id) || everywhere && belongs(*id) && self.is_elsewhere(*id);
        let shown = once_each(all().into_iter().filter(shown), behind);
        let shown = shown.into_iter().map(|(id, real)| (id, (real, process_of(real))));
        let shown: Vec<_> = shown.filter(|(_, (_, pid))| *pid != std::process::id()).collect();
        let windows = shown.iter().map(|(id, (real, pid))| self.read(*id, *real, *pid)).collect();
        // The numbers of processes and windows are used again.
        self.programs.retain(|pid, _| shown.iter().any(|(_, (_, known))| known == pid));
        self.known_as.retain(|key, _| shown.iter().any(|(_, known)| known == key));
        windows
    }

    /// Whether it stands on another virtual desktop. Apps that Windows only keeps ready cannot
    /// be seen either, but stand on none.
    fn is_elsewhere(&self, id: WindowId) -> bool {
        // SAFETY: Plain calls; the last fails for windows of this kind.
        unsafe {
            let desktops = || CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_INPROC_SERVER).ok();
            IsWindowVisible(hwnd(id)).as_bool()
                && self.desktops.get_or_init(desktops).as_ref().is_some_and(|desktops| {
                    desktops.IsWindowOnCurrentVirtualDesktop(hwnd(id)).is_ok_and(|here| !here.as_bool())
                        && desktops.GetWindowDesktopId(hwnd(id)).is_ok_and(|desktop| desktop != GUID::zeroed())
                })
        }
    }

    /// `real`: see `behind`.
    fn read(&mut self, id: WindowId, real: WindowId, pid: u32) -> Window {
        let program = self.programs.entry(pid).or_insert_with(|| program(pid));
        // SAFETY: Plain calls; a window that is gone only makes them fail.
        let about = unsafe { SHGetPropertyStoreForWindow::<IPropertyStore>(hwnd(real)) }.ok();
        let told = |what| {
            // SAFETY: As above.
            let value = unsafe { about.as_ref()?.GetValue(what) }.ok()?.to_string();
            Some(value).filter(|value| !value.is_empty())
        };
        let own = told(&PKEY_AppUserModel_ID);
        // The rest counts only for a window that is an app of its own.
        let more = |what| own.as_ref().and_then(|_| told(what));
        // Without the marks nobody could tell where the program ends.
        let again = more(&PKEY_AppUserModel_RelaunchCommand).filter(|command| command.starts_with('"'));
        let icon = more(&PKEY_AppUserModel_RelaunchIconResource);
        // Some name a text in a file instead.
        let called = more(&PKEY_AppUserModel_RelaunchDisplayNameResource).filter(|name| !name.starts_with('@'));
        let app_id = own.or_else(|| program.app_id.clone());
        let ask = || self.resolver.get_or_init(resolver).as_ref().and_then(|resolver| known_as(resolver, real));
        let known_as = match app_id {
            Some(_) => None,
            None => self.known_as.entry((real, pid)).or_insert_with(ask).clone(),
        };
        let named = app_id.as_ref().unwrap_or(&program.exe).clone();
        let name = self.names.entry(named).or_insert_with(|| name_of(app_id.as_deref(), &program.exe)).clone();
        let name = called.unwrap_or(name);
        Window { id, app_id, known_as, exe: program.exe.clone(), name, title: title(id), again, icon }
    }
}

/// The window's title right now. Windows keeps it, so a program that hangs does not matter.
pub fn title(id: WindowId) -> String {
    let mut text = [0; 512];
    // SAFETY: The buffer carries its size.
    let len = unsafe { GetWindowTextW(hwnd(id), &mut text) };
    String::from_utf16_lossy(&text[..len.max(0) as usize])
}

/// The window in use, or the one a dialog in use belongs to. `None` if it is the dock's own.
pub fn front() -> Option<WindowId> {
    // SAFETY: Plain question.
    main_window(unsafe { GetForegroundWindow() }.0 as WindowId)
}

/// The program that has the keyboard, whatever its window is; 0 for none.
pub fn front_process() -> u32 {
    // SAFETY: Plain question.
    process_of(unsafe { GetForegroundWindow() }.0 as WindowId)
}

/// Two clicks within this time are one double click.
pub fn double_click() -> Duration {
    // SAFETY: Plain question.
    Duration::from_millis(unsafe { GetDoubleClickTime() }.into())
}

fn main_window(id: WindowId) -> Option<WindowId> {
    if process_of(id) == std::process::id() {
        return None;
    }
    // SAFETY: Plain question.
    let owner = unsafe { GetAncestor(hwnd(id), GA_ROOTOWNER) };
    Some(if owner.is_invalid() || is_shown(id) { id } else { owner.0 as WindowId })
}

pub fn exists(id: WindowId) -> bool {
    // SAFETY: Plain question.
    unsafe { IsWindow(Some(hwnd(id))) }.as_bool()
}

/// Whether an app covers the main screen with this window, without a frame.
pub fn fills_screen(id: WindowId) -> bool {
    // A maximised window has its frame just outside the screen.
    has_screen(id) && !is_framed(id)
}

fn is_framed(id: WindowId) -> bool {
    styles(id).0 & WS_CAPTION.0 == WS_CAPTION.0
}

/// Whether a window of which Windows said so still covers the main screen. Some keep their frame.
pub fn has_screen(id: WindowId) -> bool {
    let mut rect = RECT::default();
    // SAFETY: A valid output and plain questions.
    let (known, w, h) = unsafe {
        (GetWindowRect(hwnd(id), &mut rect).is_ok(), GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN))
    };
    let covers = rect.left <= 0 && rect.top <= 0 && rect.right >= w && rect.bottom >= h;
    // SAFETY: A plain question.
    known && covers && is_shown(id) && !(is_framed(id) && unsafe { IsZoomed(hwnd(id)) }.as_bool())
}

/// The window that has the whole screen, and the one of a game that has it for itself: the graphics
/// card draws that one, and nothing can be seen above it. 0: none.
static WHOLE: AtomicIsize = AtomicIsize::new(0);
static ALONE: AtomicIsize = AtomicIsize::new(0);
/// Tells a thread that looks after an earlier one to end.
static ROUND: AtomicU32 = AtomicU32::new(0);

/// Sees every second whether this window, which has the whole screen, has it for itself. A thread
/// does it, as Windows now and then takes 0.4 s to answer: a key that waits as long goes to Windows.
pub fn mind_whole(window: Option<WindowId>) {
    let id = window.unwrap_or(0);
    if WHOLE.swap(id, Relaxed) == id {
        return;
    }
    let round = ROUND.fetch_add(1, Relaxed) + 1;
    ALONE.store(0, Relaxed);
    if id == 0 {
        return;
    }
    let look = move || {
        while ROUND.load(Relaxed) == round {
            // SAFETY: A plain question.
            let alone =
                unsafe { SHQueryUserNotificationState() }.is_ok_and(|state| state == QUNS_RUNNING_D3D_FULL_SCREEN);
            if ROUND.load(Relaxed) == round {
                ALONE.store(if alone { id } else { 0 }, Relaxed);
            }
            thread::sleep(Duration::from_secs(1));
        }
    };
    if let Err(e) = thread::Builder::new().name("whole screen".into()).spawn(look) {
        log!("windows: nobody sees whether a game has the screen for itself: {e}");
    }
}

/// Whether the window in front is a game that has the screen for itself. Asks nobody.
pub fn has_screen_alone() -> bool {
    let alone = ALONE.load(Relaxed);
    // SAFETY: A plain question.
    alone != 0 && unsafe { GetForegroundWindow() }.0 as isize == alone
}

/// Whether Windows shows its own list of windows, for Alt+Tab or Win+Tab.
pub fn windows_switches() -> bool {
    let mut class = [0; 40];
    // SAFETY: A plain question; the buffer carries its length.
    let count = unsafe { GetClassNameW(GetForegroundWindow(), &mut class) } as usize;
    // The second is that of Windows 10.
    ["XamlExplorerHostIslandWindow", "MultitaskingViewFrame"].contains(&&*String::from_utf16_lossy(&class[..count]))
}

/// Where a window is seen, without its invisible frame. `None` while it is minimised or
/// Windows keeps it out of sight.
pub fn seen_at(id: WindowId) -> Option<Rect> {
    // SAFETY: Plain question.
    if !is_there(id) || unsafe { IsIconic(hwnd(id)) }.as_bool() {
        return None;
    }
    let r = dwm(id, DWMWA_EXTENDED_FRAME_BOUNDS, RECT::default());
    (r.right > r.left).then_some(Rect { l: r.left, t: r.top, r: r.right, b: r.bottom })
}

pub fn state_of(id: WindowId) -> Seen {
    // SAFETY: Plain questions.
    unsafe {
        if !exists(id) {
            Seen::Gone
        } else if IsIconic(hwnd(id)).as_bool() || !IsWindowVisible(hwnd(id)).as_bool() {
            Seen::Minimised
        } else {
            Seen::Open
        }
    }
}

/// Where a minimised window will be seen once it is back, if it looks `w` wide and `h` high.
pub fn returns_to(id: WindowId, (w, h): (i32, i32)) -> Option<Rect> {
    let mut place = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: Plain questions; both outputs carry their size.
    unsafe {
        GetWindowPlacement(hwnd(id), &mut place).ok()?;
        let monitor = MonitorFromRect(&place.rcNormalPosition, MONITOR_DEFAULTTONEAREST);
        GetMonitorInfoW(monitor, &mut screen).ok().ok()?;
    }
    let (work, all, r) = (screen.rcWork, screen.rcMonitor, place.rcNormalPosition);
    if place.flags.contains(WPF_RESTORETOMAXIMIZED) {
        // Its frame hangs over the edges, but the picture is only what is seen, and at times a
        // little of the frame below the screen.
        return Some(Rect { l: work.left, t: work.top, r: work.left + w, b: (work.top + h).min(all.bottom) });
    }
    // Measured from the corner of the free space, except for tool windows.
    let tool = styles(id).1 & WS_EX_TOOLWINDOW.0 != 0;
    let (x, y) = if tool { (0, 0) } else { (work.left - all.left, work.top - all.top) };
    let l = r.left + x + (r.right - r.left - w) / 2;
    Some(Rect { l, t: r.top + y, r: l + w, b: r.top + y + h })
}

/// Whether it is a helper and no app: what Windows shows over everything while a picture of
/// the screen is taken, and Task View. The dock stays for those.
fn is_tool(id: WindowId) -> bool {
    let (_, ex_style) = styles(id);
    ex_style & WS_EX_TOOLWINDOW.0 != 0 && ex_style & WS_EX_APPWINDOW.0 == 0
}

fn on_main_screen(id: WindowId) -> bool {
    // SAFETY: Plain questions.
    unsafe {
        MonitorFromWindow(hwnd(id), MONITOR_DEFAULTTONEAREST)
            == MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Signal {
    /// Windows came or went.
    Changed,
    /// This one is in use now; 0 stands for none.
    Front(WindowId),
    /// This one wants to be looked at.
    Attention(WindowId),
    /// This one may have another title.
    Renamed(WindowId),
    /// This one has the main screen to itself from now on, or no longer.
    FullScreen(WindowId, bool),
    /// The one in use moved, or some window came back from the dock.
    Moved,
    /// This one was minimised, by whatever means.
    Minimised(WindowId),
}

thread_local! {
    static HEARS: Cell<Option<fn(Signal)>> = const { Cell::new(None) };
}

/// Watches the windows until dropped.
pub struct WindowWatch {
    host: HWND,
    /// What the shell sends to `host`; `heard` tells what it says.
    pub message: u32,
    hooks: [HWINEVENTHOOK; 2],
    /// Of the thread whose window is in use.
    moves: Cell<(u32, HWINEVENTHOOK)>,
}

/// `hears` gets the news on this thread, which owns `host` and runs a message loop.
pub fn watch(host: HWND, hears: fn(Signal)) -> Result<WindowWatch> {
    HEARS.set(Some(hears));
    // SAFETY: A static name and a live window.
    let message = unsafe {
        RegisterShellHookWindow(host).ok()?;
        RegisterWindowMessageW(w!("SHELLHOOK"))
    };
    let hooks =
        [(EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED), (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND)]
            .map(|(from, to)| hook(from, to, 0, 0));
    Ok(WindowWatch { host, message, hooks, moves: Cell::default() })
}

fn hook(from: u32, to: u32, pid: u32, thread: u32) -> HWINEVENTHOOK {
    let flags = WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS;
    // SAFETY: The callback lives as long as the program.
    unsafe { SetWinEventHook(from, to, None, Some(happened), pid, thread, flags) }
}

impl WindowWatch {
    /// Hears from now on when this window moves. Only its thread is listened to: every blinking
    /// caret and every step of the pointer sends the same kind of news.
    pub fn follow(&self, front: Option<WindowId>) {
        let mut pid = 0;
        // SAFETY: A valid output; there is no thread 0.
        let thread = front.map_or(0, |id| unsafe { GetWindowThreadProcessId(hwnd(id), Some(&mut pid)) });
        let (now, old) = self.moves.get();
        if thread != now {
            // SAFETY: A hook of this thread; one that is none only fails.
            let _ = unsafe { UnhookWinEvent(old) };
            let moved = EVENT_OBJECT_LOCATIONCHANGE;
            self.moves.set((thread, if thread == 0 { Default::default() } else { hook(moved, moved, pid, thread) }));
        }
    }
}

impl Drop for WindowWatch {
    fn drop(&mut self) {
        // SAFETY: Set by this thread; fails if the window is gone already.
        unsafe {
            for hook in self.hooks.into_iter().chain([self.moves.get().1]) {
                let _ = UnhookWinEvent(hook);
            }
            let _ = DeregisterShellHookWindow(self.host);
        }
    }
}

unsafe extern "system" fn happened(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 || child != 0 || hwnd.is_invalid() {
        return;
    }
    let signal = match event {
        EVENT_OBJECT_CLOAKED | EVENT_OBJECT_UNCLOAKED => Signal::Changed,
        EVENT_SYSTEM_MINIMIZESTART => Signal::Minimised(hwnd.0 as WindowId),
        _ => Signal::Moved,
    };
    HEARS.get().inspect(|hears| hears(signal));
}

/// Passes on what a `WindowWatch::message` says.
pub fn heard(what: usize, id: WindowId) {
    let signal = match what as u32 {
        HSHELL_WINDOWCREATED | HSHELL_WINDOWDESTROYED | HSHELL_WINDOWREPLACED => Some(Signal::Changed),
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED if id == 0 => Some(Signal::Front(0)),
        HSHELL_WINDOWACTIVATED | HSHELL_RUDEAPPACTIVATED => main_window(id).map(Signal::Front),
        HSHELL_REDRAW => main_window(id).map(Signal::Renamed),
        HSHELL_FLASH => main_window(id).map(Signal::Attention),
        HSHELL_FULLSCREENENTER if !on_main_screen(id) || is_tool(id) => None,
        HSHELL_FULLSCREENENTER => main_window(id).map(|id| Signal::FullScreen(id, true)),
        HSHELL_FULLSCREENEXIT => main_window(id).map(|id| Signal::FullScreen(id, false)),
        _ => None,
    };
    if let (Some(hears), Some(signal)) = (HEARS.get(), signal) {
        hears(signal);
    }
}

/// Has this thread of a test count in points of the screen, as the dock does, however large Windows
/// shows everything.
#[cfg(test)]
pub fn count_in_points() {
    use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext};
    // SAFETY: Concerns only this thread.
    unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// For the tests that lay windows above all others: they would lie above each other's.
#[cfg(test)]
pub static ON_TOP: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use windows::Win32::{
        System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
        UI::Shell::SetCurrentProcessExplicitAppUserModelID,
    };

    #[test]
    fn who_belongs_on_the_taskbar() {
        let on = |ex_style: u32, owned| belongs_on_taskbar(0, ex_style, owned);
        assert!(on(0, false) && !on(0, true) && on(WS_EX_APPWINDOW.0, true));
        assert!(!on(WS_EX_TOOLWINDOW.0, false) && !on(WS_EX_NOACTIVATE.0, false));
        assert!(on(WS_EX_APPWINDOW.0 | WS_EX_NOACTIVATE.0, false));
        assert!(!belongs_on_taskbar(WS_CHILD.0, 0, false));
    }

    /// A window of this test that shows nothing and takes nothing, at the bottom of all.
    fn window() -> HWND {
        count_in_points();
        let (ex, style) = (WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT, WS_OVERLAPPEDWINDOW);
        // SAFETY: Static names; a layered window without a picture stays invisible.
        unsafe { CreateWindowExW(ex, w!("STATIC"), w!(""), style, 20, 20, 300, 220, None, None, None, None) }.unwrap()
    }

    #[test]
    fn the_dock_stays_below_a_pointer_that_another_program_draws() {
        let _top = ON_TOP.lock();
        count_in_points();
        // Always on top from the first, as those of the dock: Windows does not always make one so later.
        let ex = WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST;
        // SAFETY: Static names; a layered window without a picture stays invisible.
        let window =
            || unsafe { CreateWindowExW(ex, w!("STATIC"), w!(""), WS_POPUP, 0, 0, 9, 9, None, None, None, None) };
        let (drawn, dock) = (window().unwrap(), window().unwrap());
        let ids = [drawn, dock].map(|hwnd| hwnd.0 as WindowId);
        let mut at = POINT::default();
        // SAFETY: A valid output.
        unsafe { GetCursorPos(&mut at) }.unwrap();
        let place = Rect { l: at.x - 100, t: at.y - 100, r: at.x + 100, b: at.y + 100 };
        lay_on_top(dock, place, true).unwrap();
        lay_on_top(drawn, place, true).unwrap();
        assert_eq!(from_the_top(&ids), ids);
        // Seen as those of another program.
        let below = below_what(0);
        assert_ne!(below, HWND_TOPMOST);
        // SAFETY: These are windows of this test.
        unsafe {
            SetWindowPos(dock, Some(below), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE).unwrap();
            assert_eq!(from_the_top(&ids), ids);
            assert!(styles(ids[1]).1 & WS_EX_TOPMOST.0 != 0, "and above all ordinary windows");
            // A bar elsewhere is no pointer.
            SetWindowPos(drawn, Some(HWND_TOPMOST), at.x + 200, at.y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE).unwrap();
            assert_eq!(below_what(0), HWND_TOPMOST);
            // One that is gone does not count, and its own are no reason to go lower.
            DestroyWindow(drawn).unwrap();
            lay_on_top(dock, place, true).unwrap();
            assert_ne!(below_what(std::process::id()), dock);
            DestroyWindow(dock).unwrap();
        }
    }

    #[test]
    fn a_window_is_seen_until_it_is_minimised_and_every_step_is_told() {
        thread_local! { static TOLD: RefCell<Vec<Signal>> = const { RefCell::new(Vec::new()) }; }
        let hwnd = window();
        let id = hwnd.0 as WindowId;
        assert_eq!(seen_at(id), None);
        // SAFETY: This test's own window.
        let show = |how| unsafe {
            let _ = ShowWindow(hwnd, how);
        };
        show(SW_SHOWNOACTIVATE);
        let r = seen_at(id).unwrap();
        // Less the frame that is not seen, which grows with the scale.
        assert!((20..=45).contains(&r.l) && (250..=300).contains(&r.width()), "{r:?}");
        show(SW_SHOWMINNOACTIVE);
        assert_eq!(seen_at(id), None);
        HEARS.set(Some(|signal| TOLD.with_borrow_mut(|told| told.push(signal))));
        // SAFETY: Only looks at the numbers.
        let on = |ex| unsafe { happened(Default::default(), ex, hwnd, OBJID_WINDOW.0, 0, 0, 0) };
        [EVENT_OBJECT_UNCLOAKED, EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND].into_iter().for_each(on);
        // The caret of a text field, and a window that is the dock's own.
        // SAFETY: Only looks at the numbers.
        unsafe { happened(Default::default(), EVENT_OBJECT_LOCATIONCHANGE, hwnd, OBJID_CARET.0, 0, 0, 0) };
        heard(HSHELL_WINDOWACTIVATED as usize, id);
        heard(HSHELL_WINDOWACTIVATED as usize, 0);
        assert_eq!(TOLD.take(), [Signal::Changed, Signal::Minimised(id), Signal::Moved, Signal::Front(0)]);
        // SAFETY: As above.
        unsafe { DestroyWindow(hwnd) }.unwrap();
        assert!(seen_at(id).is_none() && !exists(id));
    }

    #[test]
    fn a_program_that_named_itself_is_known_by_its_silent_window() {
        // SAFETY: Only this test's thread, and a static name.
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            SetCurrentProcessExplicitAppUserModelID(w!("Dock.Test.Known")).unwrap();
        }
        let hwnd = window();
        let found = resolver().and_then(|resolver| known_as(&resolver, hwnd.0 as WindowId));
        // SAFETY: The window is ours.
        let _ = unsafe { DestroyWindow(hwnd) };
        assert_eq!(found.as_deref(), Some("Dock.Test.Known"));
    }

    #[test]
    fn a_program_that_hangs_has_one_window() {
        // 7 stands in for 3.
        let shown = once_each([7, 2, 3, 4].into_iter(), |id| if id == 7 { 3 } else { id });
        assert_eq!(shown, [(7, 3), (2, 2), (4, 4)]);
        let hwnd = window();
        assert_eq!(behind(hwnd.0 as WindowId), hwnd.0 as WindowId);
        // SAFETY: The window is ours.
        let _ = unsafe { DestroyWindow(hwnd) };
    }

    #[test]
    fn the_list_is_read_quickly_again() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let mut reader = WindowReader::default();
        let first = reader.list(false);
        let start = std::time::Instant::now();
        let again = reader.list(false);
        println!("{} windows, again in {:?}", first.len(), start.elapsed());
        assert!(again.iter().all(|window| !window.exe.is_empty() && !window.name.is_empty()));
    }
}
