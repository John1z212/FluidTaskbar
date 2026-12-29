//! Hears what programs tell the taskbar about their small icons, and passes all of it on to
//! the taskbar of Windows, which goes on as if nobody had listened. They look for a window
//! of its name and take the topmost, so this one has to lie above it.
//!
//! What they tell about their windows goes to a window of the taskbar that is named in a
//! property of that one. The numbers of these messages are not documented; they were found by
//! asking Windows for each of these things and looking what came. All of it is passed on, too.

use std::{
    cell::RefCell,
    ffi::c_void,
    iter::successors,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicIsize, Ordering::SeqCst},
        mpsc::channel,
    },
    thread::{self, JoinHandle},
};

use dock_core::{
    WindowId,
    taskband::{self, State, buttons},
    tray::{Click, Entry, Key, Tray},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{DataExchange::COPYDATASTRUCT, LibraryLoader::GetModuleHandleW},
        UI::{
            Shell::{SHLockShared, SHUnlockShared},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, w},
};

use crate::{
    icons::from_handle,
    log,
    music::{Cover, fingerprint},
    window_list::{is_shown, process_of},
};

const TASKBAR: PCWSTR = w!("Shell_TrayWnd");
/// Such a message is about an icon.
const ABOUT_ICON: usize = 1;
/// Explorer has this long to answer.
const WAITS: u32 = 2000;
/// So often it sees to it that it still lies on top: the taskbar comes up now and then.
const LOOKS: u32 = 2000;

/// The property, and what comes to the window it names.
const BAND: PCWSTR = w!("TaskbandHWND");
const PROGRESS: u32 = WM_USER + 64;
const STATE: u32 = WM_USER + 65;
const NEW_BUTTONS: u32 = WM_USER + 76;
const OTHER_BUTTONS: u32 = WM_USER + 77;
const MARK: u32 = WM_USER + 79;
/// How far something is counts up to this.
const WHOLE: f32 = 65534.0;

/// What a program told about one of its windows.
pub type Said = taskband::Said<Cover>;

struct Ears {
    tray: Arc<Mutex<Tray>>,
    on: Box<dyn Fn(&Tray)>,
    said: Box<dyn Fn(WindowId, Said)>,
}

thread_local! {
    static EARS: RefCell<Option<Ears>> = const { RefCell::new(None) };
}

/// The window that listens, 0 without one, and whether it is to stay below for now.
static OWN: AtomicIsize = AtomicIsize::new(0);
static ASIDE: AtomicBool = AtomicBool::new(false);

/// Lays a window just below `after`, or on top.
fn lie(window: HWND, after: HWND) {
    // SAFETY: Fails if a window is gone.
    let _ = unsafe { SetWindowPos(window, Some(after), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
}

/// Runs `ask` while the taskbar of Windows is the first one again. What a program asks of the
/// taskbar about its space on the screen comes back through memory shared with the owner of
/// the window; if that is the program itself, Explorer cannot read it.
pub(crate) fn aside<T>(ask: impl FnOnce() -> T) -> T {
    let own = HWND(OWN.load(SeqCst) as *mut c_void);
    let Some(real) = (!own.is_invalid()).then(|| below(own)).flatten() else { return ask() };
    ASIDE.store(true, SeqCst);
    // Just below the real one: at the bottom it would no longer be among the topmost, and
    // would need two steps to come back.
    lie(own, real);
    let answer = ask();
    lie(own, HWND_TOPMOST);
    ASIDE.store(false, SeqCst);
    answer
}

/// The taskbar below `last`, or the one that programs find.
fn next(last: Option<HWND>) -> Option<HWND> {
    // SAFETY: Plain lookup.
    unsafe { FindWindowExW(None, last, TASKBAR, None) }.ok()
}

fn below(own: HWND) -> Option<HWND> {
    below_in(own, next)
}

fn below_in<T: Copy + PartialEq>(own: T, next: impl Fn(Option<T>) -> Option<T>) -> Option<T> {
    // Whatever lies above hands down as well: what went back up would go round for ever.
    // Only while `own` steps aside there is none below it.
    next(Some(own)).or_else(|| next(None)).filter(|window| *window != own)
}

fn hear(data: &COPYDATASTRUCT) {
    if data.dwData != ABOUT_ICON || data.lpData.is_null() {
        return;
    }
    // SAFETY: Windows brings the data over for as long as this message lasts; `cbData` is its
    // length.
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize) };
    EARS.with(|ears| {
        // While one is told another cannot come: this thread asks nobody meanwhile.
        if let Ok(ears) = ears.try_borrow()
            && let Some(Ears { tray, on, .. }) = ears.as_ref()
        {
            let mut tray = tray.lock().unwrap_or_else(PoisonError::into_inner);
            if tray.hear(bytes).is_some() {
                on(&tray);
            }
        }
    });
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        // SAFETY: For this message `lparam` points to such a structure.
        WM_COPYDATA => hear(unsafe { &*(lparam.0 as *const COPYDATASTRUCT) }),
        WM_TIMER if !ASIDE.load(SeqCst) && next(None) != Some(hwnd) => lie(hwnd, HWND_TOPMOST),
        // SAFETY: Ends the loop of this thread.
        WM_DESTROY => unsafe {
            let _ = RemovePropW(hwnd, BAND);
            PostQuitMessage(0);
        },
        _ => {}
    }
    if is_command(msg, wparam.0) {
        // SAFETY: Passes on numbers. Not waited for: what it opens may stay for as long as it likes.
        let _ = unsafe { PostMessageW(explorers().or_else(|| below(hwnd)), msg, wparam, lparam) };
        return LRESULT(0);
    }
    if msg != WM_COPYDATA && msg < WM_USER {
        // SAFETY: Passes on exactly what Windows sent.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // What is asked of the taskbar goes on to it, and its answer goes back.
    let Some(real) = below(hwnd) else { return LRESULT(1) };
    let mut answer = 0;
    // SAFETY: Passes on exactly what came; a window that hangs is given up.
    unsafe { SendMessageTimeoutW(real, msg, wparam, lparam, SMTO_ABORTIFHUNG, WAITS, Some(&mut answer)) };
    LRESULT(answer as isize)
}

/// Whether the taskbar is told to do something: to open Run or Start, to lay out all windows or
/// to put them away. Windows itself does so for its own entries, as do scripts.
fn is_command(msg: u32, what: usize) -> bool {
    // The lowest four bits are for Windows itself.
    msg == WM_COMMAND || msg == WM_SYSCOMMAND && what as u32 & 0xFFF0 == SC_TASKLIST
}

/// The taskbar of Explorer itself. Whatever else lies above it may keep a command.
fn explorers() -> Option<HWND> {
    // SAFETY: A plain question.
    let shell = process_of(unsafe { GetShellWindow() }.0 as isize);
    // They may change places meanwhile, and it must not go round for ever.
    let mut all = successors(next(None), |window| next(Some(*window))).take(16);
    all.find(|window| shell != 0 && process_of(window.0 as isize) == shell)
}

/// Reads what a program told about a window.
fn said(msg: u32, window: usize, what: isize) -> Option<Said> {
    let picture = |icon: u32| {
        let pixels = from_handle(icon)?;
        Some(Cover { print: fingerprint(&pixels.bgra), pixels: Arc::new(pixels), tone: [0.0; 3], dye: [0.0; 3] })
    };
    Some(match msg {
        PROGRESS => Said::Along(what as f32 / WHOLE),
        STATE => Said::State(State::of(what as usize)),
        MARK => Said::Mark(picture(what as u32)),
        NEW_BUTTONS | OTHER_BUTTONS => {
            // SAFETY: The memory is at least one page, of which Windows keeps a few bytes at the
            // start, and stays until it is given back. Seven buttons fit into that.
            let read = unsafe {
                let shared = HANDLE(what as *mut c_void);
                let place = SHLockShared(shared, process_of(window as isize));
                if place.is_null() {
                    return None;
                }
                let read = buttons(std::slice::from_raw_parts(place.cast::<u8>(), 4000));
                let _ = SHUnlockShared(place);
                read
            };
            Said::Buttons(read.into_iter().map(|button| button.map(picture)).collect())
        }
        _ => return None,
    })
}

extern "system" fn band(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg < WM_USER {
        // SAFETY: Passes on exactly what Windows sent.
        return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
    }
    // SAFETY: Only asks for the number of a name.
    let shell = unsafe { RegisterWindowMessageW(w!("SHELLHOOK")) };
    let (window, heard) = match wparam.0 as u32 {
        // Windows with a place on the taskbar and without come like news of the shell.
        HSHELL_WINDOWCREATED if msg == shell => (lparam.0, Some(Said::Listed(true))),
        HSHELL_WINDOWDESTROYED if msg == shell => (lparam.0, Some(Said::Listed(false))),
        _ => (wparam.0 as isize, said(msg, wparam.0, lparam.0)),
    };
    if let Some(heard) = heard {
        EARS.with(|ears| {
            if let Ok(ears) = ears.try_borrow()
                && let Some(ears) = ears.as_ref()
            {
                (ears.said)(window, heard);
            }
        });
    }
    let mut answer = 0;
    // SAFETY: Passes on exactly what came to the real one, as above.
    unsafe {
        let own = HWND(OWN.load(SeqCst) as *mut c_void);
        let real = below(own).map(|taskbar| GetPropW(taskbar, BAND)).filter(|real| !real.is_invalid());
        if let Some(real) = real.map(|real| HWND(real.0)).filter(|real| *real != hwnd) {
            SendMessageTimeoutW(real, msg, wparam, lparam, SMTO_ABORTIFHUNG, WAITS, Some(&mut answer));
        }
    }
    LRESULT(answer as isize)
}

/// Listens on a thread of its own, until dropped.
pub struct TrayWatch {
    window: isize,
    tray: Arc<Mutex<Tray>>,
    thread: Option<JoinHandle<()>>,
}

impl TrayWatch {
    /// `on` hears, on that thread, all there is after each change. Every program is asked to
    /// show its icon again: this one knows nothing of those that came before it. `said` hears
    /// what they tell about their windows.
    pub fn new(on: impl Fn(&Tray) + Send + 'static, said: impl Fn(WindowId, Said) + Send + 'static) -> Option<Self> {
        let (tell, told) = channel();
        let tray = Arc::<Mutex<Tray>>::default();
        let known = tray.clone();
        let run = move || {
            EARS.set(Some(Ears { tray: known, on: Box::new(on), said: Box::new(said) }));
            let window = window().inspect_err(|e| log!("tray: no window for it: {e}")).ok();
            let _ = tell.send(window.map(|window| window.0 as isize));
            let mut msg = MSG::default();
            // SAFETY: `msg` is valid for both.
            while window.is_some() && unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 > 0 {
                // SAFETY: As above.
                unsafe { DispatchMessageW(&msg) };
            }
            EARS.set(None);
        };
        let thread = thread::Builder::new().name("tray".into()).spawn(run).ok()?;
        let window = told.recv().ok().flatten()?;
        OWN.store(window, SeqCst);
        tell_all(true);
        Some(Self { window, tray, thread: Some(thread) })
    }

    /// All that can be seen now. Forgets programs that are gone: one that crashed cannot say
    /// goodbye.
    pub fn entries(&self) -> Vec<Entry> {
        let mut tray = self.tray.lock().unwrap_or_else(PoisonError::into_inner);
        // SAFETY: Plain question.
        tray.entries.retain(|entry| unsafe { IsWindow(Some(window_of(entry))) }.as_bool());
        tray.entries.iter().filter(|entry| !entry.hidden).cloned().collect()
    }

    /// All that was told of, seen or not.
    pub fn keys(&self) -> Vec<Key> {
        self.tray.lock().unwrap_or_else(PoisonError::into_inner).entries.iter().map(|entry| entry.key).collect()
    }

    /// Tells its program about a click where the pointer is: it opens its menu there.
    pub fn click(&self, entry: &Entry, click: Click) {
        let (window, mut at) = (window_of(entry), POINT::default());
        // SAFETY: Only sends numbers; a window that is gone refuses them.
        unsafe {
            let _ = GetCursorPos(&mut at);
            // Or its menu would stay open behind everything.
            let _ = AllowSetForegroundWindow(process_of(window.0 as isize));
            for (first, second) in entry.answers(click, (at.x, at.y)) {
                let _ = SendNotifyMessageW(window, entry.callback, WPARAM(first), LPARAM(second));
            }
        }
    }
}

impl Drop for TrayWatch {
    fn drop(&mut self) {
        OWN.store(0, SeqCst);
        // SAFETY: Fails if the window is gone.
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut c_void)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        self.thread.take().map(JoinHandle::join);
        // They know this window by its number; now they look for the real one.
        tell_all(false);
    }
}

fn window() -> windows::core::Result<HWND> {
    let look = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
    // SAFETY: The class stays; the window lives until the loop of this thread ends.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class =
            WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: TASKBAR, ..Default::default() };
        RegisterClassW(&class);
        let window = CreateWindowExW(look, TASKBAR, None, WS_POPUP, 0, 0, 0, 0, None, None, Some(module), None)?;
        // Programs with fewer rights than the dock may tell of their icons as well.
        let _ = ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None);
        let class = WNDCLASSW { lpfnWndProc: Some(band), lpszClassName: w!("TaskbarDockBand"), ..class };
        RegisterClassW(&class);
        // Owned, so that it goes with the other.
        let band = CreateWindowExW(
            look,
            class.lpszClassName,
            None,
            WS_POPUP,
            0,
            0,
            0,
            0,
            Some(window),
            None,
            Some(module),
            None,
        )?;
        SetPropW(window, BAND, Some(HANDLE(band.0)))?;
        SetTimer(Some(window), 1, LOOKS, None);
        Ok(window)
    }
}

/// Tells all programs that their windows have a button on the taskbar now, and if it is `new`
/// that they are to show their icons again, as when Explorer begins.
fn tell_all(new: bool) {
    // The dock itself would think that Explorer began anew.
    extern "system" fn tell(window: HWND, message: LPARAM) -> BOOL {
        let id = window.0 as isize;
        // SAFETY: Tells a window plain messages, and does not wait for it.
        unsafe {
            if message.0 != 0 && process_of(id) != std::process::id() {
                let _ = SendNotifyMessageW(window, message.0 as u32, WPARAM(0), LPARAM(0));
            }
            if is_shown(id) {
                let _ = SendNotifyMessageW(
                    window,
                    RegisterWindowMessageW(w!("TaskbarButtonCreated")),
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
        true.into()
    }
    // SAFETY: `tell` takes a number and nothing else.
    let _ = unsafe {
        let icons = if new { RegisterWindowMessageW(w!("TaskbarCreated")) } else { 0 };
        EnumWindows(Some(tell), LPARAM(icons as isize))
    };
}

/// The window of its program.
fn window_of(entry: &Entry) -> HWND {
    HWND(entry.window as usize as *mut c_void)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_command_goes_to_explorer_and_nothing_else_of_windows_does() {
        // Run, and the desktop.
        assert!(is_command(WM_COMMAND, 401) && is_command(WM_COMMAND, 419));
        assert!(is_command(WM_SYSCOMMAND, SC_TASKLIST as usize) && is_command(WM_SYSCOMMAND, SC_TASKLIST as usize | 3));
        for (msg, what) in [(WM_SYSCOMMAND, SC_CLOSE as usize), (WM_CLOSE, 0), (WM_TIMER, 1), (WM_COPYDATA, 0)] {
            assert!(!is_command(msg, what), "{msg:#x}");
        }
    }

    #[test]
    fn what_is_heard_goes_down_and_never_back_up() {
        // Another program does the same as the dock: 1 lies over 2, and 3 is the taskbar.
        let all = [1, 2, 3];
        let next = |last: Option<i32>| match last {
            None => all.first().copied(),
            Some(last) => all.iter().skip_while(|n| **n != last).nth(1).copied(),
        };
        assert_eq!([below_in(1, next), below_in(2, next)], [Some(2), Some(3)]);
        // While it steps aside it lies below the taskbar.
        assert_eq!(below_in(3, next), Some(1));
        assert_eq!(below_in(1, |last| last.is_none().then_some(1)), None);
    }
}
