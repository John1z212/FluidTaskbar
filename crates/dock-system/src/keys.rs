//! Listens to the Windows key, to Alt+Tab and to Win+Tab, which it keeps from Windows while the dock
//! answers them.

use std::{
    cell::RefCell,
    io,
    sync::{
        atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering::Relaxed},
        mpsc,
    },
    thread,
};

use dock_core::{apps::Ask, switch::Turn};
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        SystemInformation::GetTickCount64,
        Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_HIGHEST},
    },
    UI::{
        Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

use crate::{
    actions::{OWN_KEY, input, press_windows, send},
    alt_tab::{AltTab, Answer, Going, Held, May},
    log,
    window_list::{has_screen_alone, windows_switches},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum KeySignal {
    /// Windows switched from or to the lock screen or a UAC prompt.
    Desktop,
    /// The Windows key was pressed on its own. `heard` says that the dock got this.
    Start,
    /// It was pressed with a digit, or one of the letters that are about the taskbar. Or Ctrl and
    /// Escape, which is Start as well.
    With(VIRTUAL_KEY, Ask),
    /// A key came up that may have changed what the keyboard writes.
    Tongue,
    /// While somebody walks along the dock: where to. `None` for any other key.
    Walk(Option<VIRTUAL_KEY>),
    /// Alt+Tab or Win+Tab, and the keys that follow. `heard_switch` says that the dock
    /// got the first of them.
    Switch(Turn),
}

struct Watch {
    on: Box<dyn Fn(KeySignal)>,
    win: WinKey,
    tab: AltTab,
}

thread_local! {
    static WATCH: RefCell<Option<Watch>> = const { RefCell::new(None) };
}

/// Whether keys may have come up where nobody here heard of it.
static MISSED: AtomicBool = AtomicBool::new(false);
/// Whether the dock answers the Windows key now.
static TAKEN: AtomicBool = AtomicBool::new(false);
/// Whether the arrows walk along the dock now.
static WALKS: AtomicBool = AtomicBool::new(false);
/// Whether somebody wants to know what the keyboard writes.
static FOLLOWS: AtomicBool = AtomicBool::new(false);
/// Whether the dock answers Alt+Tab now.
static SWITCHES: AtomicBool = AtomicBool::new(false);
/// The same for Win+Tab.
static SPREADS: AtomicBool = AtomicBool::new(false);
/// Whether somebody goes from window to window now, see `Going`.
static GOING: AtomicU8 = AtomicU8::new(Going::No as u8);
static WAITING: Waiting = Waiting(AtomicU64::new(0));
/// The same for Alt+Tab and Win+Tab.
static BEGUN: Waiting = Waiting(AtomicU64::new(0));
/// This long without an answer, and Windows opens its own Start or its own list of windows.
const ANSWER_MS: u32 = 400;
/// A key that means nothing. Seen between the two halves of a press, it keeps Windows from
/// opening its own Start.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Whether the dock answers the Windows key, or Windows does.
pub fn take(yes: bool) {
    TAKEN.store(yes, Relaxed);
}

/// Whether the arrows walk along the dock now, whatever window is in front.
pub fn walk(on: bool) {
    WALKS.store(on, Relaxed);
}

/// Whether the dock answers Alt+Tab and Win+Tab, or Windows does.
pub fn take_switch(turns: bool, all: bool) {
    SWITCHES.store(turns, Relaxed);
    SPREADS.store(all, Relaxed);
}

/// A program with more rights was in front, and the keys that came up there were not heard.
pub fn missed() {
    MISSED.store(true, Relaxed);
}

/// Forgets the keys that are down for the dock alone. Windows never heard of those, so it cannot be asked.
fn forget_kept() {
    WATCH.with_borrow_mut(|watch| {
        if let Some(Watch { tab, win, .. }) = watch {
            tab.forget();
            win.taken = None;
        }
    });
}

fn going() -> Going {
    [Going::No, Going::Turns, Going::All][usize::from(GOING.load(Relaxed)).min(2)]
}

/// Whether somebody goes from window to window now.
pub fn switches() -> bool {
    going() != Going::No
}

/// The dock got `Turn::Begin` or `Turn::Spread`. Returns whether it was in time: if not, Windows shows its own.
pub fn heard_switch() -> bool {
    BEGUN.answered()
}

/// Nobody goes from window to window any more, although Alt may still be down. The keys that say
/// so themselves need no answer: the next round may have begun already.
pub fn end_switch() {
    GOING.store(Going::No as u8, Relaxed);
}

/// Whether a mouse button is held down.
pub fn holds_button() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].into_iter().any(is_down)
}

/// Whether Alt is held down.
pub fn holds_alt() -> bool {
    is_down(VK_MENU)
}

/// Whether `KeySignal::Tongue` is wanted.
pub fn follow_tongue(on: bool) {
    FOLLOWS.store(on, Relaxed);
}

/// The dock got the news. Without this Windows opens its Start after all.
pub fn heard() {
    WAITING.answered();
}

fn ticks() -> u64 {
    // SAFETY: Only reads a clock.
    unsafe { GetTickCount64() }
}

/// Watches until dropped.
pub struct KeyWatch(u32);

impl Drop for KeyWatch {
    fn drop(&mut self) {
        // SAFETY: Posting to a thread that has ended only fails.
        let _ = unsafe { PostThreadMessageW(self.0, WM_QUIT, WPARAM(0), LPARAM(0)) };
    }
}

/// `on` runs on a thread of its own, which does nothing else: every key the user presses
/// passes through it.
pub fn watch(on: impl Fn(KeySignal) + Send + 'static) -> io::Result<KeyWatch> {
    let (tell, told) = mpsc::channel();
    thread::Builder::new().name("keys".into()).spawn(move || {
        WATCH.set(Some(Watch { on: Box::new(on), win: WinKey::default(), tab: AltTab::default() }));
        // SAFETY: The hooks are removed by the thread that set them, and their procedures live
        // as long as the program.
        unsafe {
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST);
            let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(key), None, 0);
            let keys = keys.inspect_err(|e| log!("keys: they cannot be watched: {e}"));
            let (event, how) = (EVENT_SYSTEM_DESKTOPSWITCH, WINEVENT_OUTOFCONTEXT);
            let switches = SetWinEventHook(event, event, None, Some(switched), 0, 0, how);
            let _ = tell.send(GetCurrentThreadId());
            let mut msg = MSG::default();
            while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
                DispatchMessageW(&msg);
            }
            let _ = keys.map(|hook| UnhookWindowsHookEx(hook));
            let _ = UnhookWinEvent(switches);
        }
    })?;
    told.recv().map(KeyWatch).map_err(io::Error::other)
}

fn tell(signal: KeySignal) {
    WATCH.with_borrow(|watch| watch.iter().for_each(|watch| (watch.on)(signal)));
}

fn is_down(key: VIRTUAL_KEY) -> bool {
    // SAFETY: Only reads the state of a key.
    unsafe { GetAsyncKeyState(i32::from(key.0)) < 0 }
}

unsafe extern "system" fn key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: For this code `lparam` points to such a structure.
        let about = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        let (key, down) = (VIRTUAL_KEY(about.vkCode as u16), !about.flags.contains(LLKHF_UP));
        if !down && FOLLOWS.load(Relaxed) && turns_tongue(key) {
            tell(KeySignal::Tongue);
        }
        if about.dwExtraInfo != OWN_KEY && keep(key, down) {
            return LRESULT(1);
        }
    }
    // SAFETY: Passes on exactly what came.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

/// Whether a mouse button was pressed since the last time this was asked.
fn clicked() -> bool {
    // SAFETY: Only reads the state of the keys. All three have to be asked.
    let pressed = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(i32::from(key.0)) } & 1 != 0;
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].map(pressed).contains(&true)
}

/// Follows Alt+Tab. Returns whether this key is for the dock and not for Windows.
fn keep_tab(key: VIRTUAL_KEY, down: bool) -> bool {
    let held = || Held {
        shift: is_down(VK_SHIFT),
        ctrl: is_down(VK_CONTROL),
        alt: is_down(VK_MENU),
        windows: is_down(VK_LWIN) || is_down(VK_RWIN),
    };
    let (mut may, going) = (May { turns: SWITCHES.load(Relaxed), all: SPREADS.load(Relaxed) }, going());
    let answer = WATCH.with_borrow_mut(|watch| {
        let Some(Watch { tab, win, .. }) = watch else { return Answer::Pass(None) };
        // What is typed goes through here: nothing is asked that is not needed.
        let held = if going != Going::No || key == VK_TAB { held() } else { Held::default() };
        if key == VK_TAB && down && going == Going::No && (held.alt || held.windows) {
            let alone = has_screen_alone();
            may.turns &= !alone;
            // The same keys again put away the list of Windows.
            may.all &= !alone && !(tab.windows_all && windows_switches());
        }
        let answer = tab.seen(key, down, is_modifier(key) || is_windows(key), held, may, going);
        // The Windows key was pressed for this, and not for Start.
        win.alone &= matches!(answer, Answer::Pass(_));
        answer
    });
    let (turn, new) = match answer {
        Answer::Pass(turn) => (turn, false),
        Answer::Keep(turn, new) => (turn, new),
    };
    if new {
        // Otherwise Alt, Windows, or Alt and Shift would have been pressed on their own: that opens
        // a menu or Start, or changes the language.
        send(&[input(NOTHING, true), input(NOTHING, false)]);
    }
    match turn {
        Some(Turn::Begin { .. } | Turn::Spread) => {
            let what = if turn == Some(Turn::Spread) { Going::All } else { Going::Turns };
            GOING.store(what as u8, Relaxed);
            BEGUN.told(ticks());
            // SAFETY: A timer of this thread, which has a message loop.
            unsafe { SetTimer(None, 0, ANSWER_MS, Some(switch_due)) };
        }
        Some(Turn::Choose | Turn::Cancel) => end_switch(),
        _ => {}
    }
    if let Some(turn) = turn {
        tell(KeySignal::Switch(turn));
    }
    matches!(answer, Answer::Keep(..))
}

unsafe extern "system" fn switch_due(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: Ends the timer that called.
    let _ = unsafe { KillTimer(None, timer) };
    if !BEGUN.is_over(ticks()) {
        return;
    }
    log!("keys: the dock did not answer, Windows goes from window to window");
    let all = going() == Going::All;
    end_switch();
    let tab = [input(VK_TAB, true), input(VK_TAB, false)];
    if is_down(if all { VK_LWIN } else { VK_MENU }) {
        send(&tab);
    } else if all {
        press_windows(Some(VK_TAB));
    } else {
        let [down, up] = tab;
        send(&[input(VK_LMENU, true), down, up, input(VK_LMENU, false)]);
    }
}

/// Follows all keys. Returns whether this key is for the dock and not for Windows.
fn keep(key: VIRTUAL_KEY, down: bool) -> bool {
    if MISSED.swap(false, Relaxed) {
        forget_kept();
    }
    if keep_tab(key, down) {
        return true;
    }
    if WALKS.load(Relaxed) && !is_modifier(key) && !is_windows(key) {
        // Shift and F10 are the key for menus where there is none.
        let key = if key == VK_F10 && is_down(VK_SHIFT) { VK_APPS } else { key };
        const STEPS: [VIRTUAL_KEY; 10] =
            [VK_LEFT, VK_RIGHT, VK_HOME, VK_END, VK_TAB, VK_UP, VK_RETURN, VK_SPACE, VK_APPS, VK_ESCAPE];
        // A click means that the user went on elsewhere.
        let step = Some(key).filter(|key| STEPS.contains(key) && !clicked());
        // With Windows held it may be the T that goes on.
        if step.is_some() || !is_down(VK_LWIN) && !is_down(VK_RWIN) {
            if down {
                tell(KeySignal::Walk(step));
            }
            return step.is_some();
        }
    }
    let click = is_windows(key) && clicked();
    let (heard, held) = WATCH.with_borrow_mut(|watch| {
        let Some(Watch { win, .. }) = watch else { return (Heard::Nothing, false) };
        win.alone &= !click || down;
        win.mind(is_down);
        (win.seen(key, down), down && win.taken == Some(key))
    });
    if !TAKEN.load(Relaxed) {
        return false;
    }
    match heard {
        Heard::Nothing => return held,
        Heard::Alone => {
            WAITING.told(ticks());
            // SAFETY: A timer of this thread, which has a message loop.
            unsafe { SetTimer(None, 0, ANSWER_MS, Some(answer_due)) };
            // Lets go of the key without Windows taking that for a press of its own.
            send(&[input(NOTHING, true), input(NOTHING, false), input(key, false)]);
            // Only now: the answer may be to press it again.
            tell(KeySignal::Start);
        }
        Heard::With(key, ask) => {
            tell(KeySignal::With(key, ask));
            send(&[input(NOTHING, true), input(NOTHING, false)]);
        }
    }
    true
}

unsafe extern "system" fn answer_due(_: HWND, _: u32, timer: usize, _: u32) {
    // SAFETY: Ends the timer that called.
    let _ = unsafe { KillTimer(None, timer) };
    if WAITING.is_over(ticks()) {
        log!("keys: the dock did not answer, Windows opens its own Start");
        press_windows(None);
    }
}

unsafe extern "system" fn switched(_: HWINEVENTHOOK, _: u32, _: HWND, _: i32, _: i32, _: u32, _: u32) {
    forget_kept();
    tell(KeySignal::Desktop);
}

/// When the dock was told about a press that it has not answered yet, in milliseconds. 0 if it
/// has answered all of them.
struct Waiting(AtomicU64);

impl Waiting {
    fn told(&self, now: u64) {
        let _ = self.0.compare_exchange(0, now, Relaxed, Relaxed);
    }

    /// Returns whether one was waiting.
    fn answered(&self) -> bool {
        self.0.swap(0, Relaxed) != 0
    }

    /// Whether the oldest press has waited for too long. A younger one has a timer of its own,
    /// which may ring up to one tick of the clock early.
    fn is_over(&self, now: u64) -> bool {
        let since = self.0.load(Relaxed);
        let over = since != 0 && now.saturating_sub(since) + 20 >= u64::from(ANSWER_MS);
        // The answer may come this very moment.
        over && self.answered()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    Nothing,
    /// The key came up and nothing else was pressed meanwhile.
    Alone,
    /// Windows and this key, or Ctrl and Escape.
    With(VIRTUAL_KEY, Ask),
}

#[derive(Debug, Default)]
struct WinKey {
    down: Option<VIRTUAL_KEY>,
    /// Nothing else was pressed since, no mouse button either.
    alone: bool,
    /// Shift, Ctrl and Alt that are down now.
    others: u16,
    /// This one was heard and is still down.
    taken: Option<VIRTUAL_KEY>,
}

/// Shift, Ctrl and Alt, three of each.
const MODIFIERS: [VIRTUAL_KEY; 9] =
    [VK_LSHIFT, VK_RSHIFT, VK_SHIFT, VK_LCONTROL, VK_RCONTROL, VK_CONTROL, VK_LMENU, VK_RMENU, VK_MENU];

fn is_modifier(key: VIRTUAL_KEY) -> bool {
    MODIFIERS.contains(&key)
}

/// The keys that Windows and its input methods turn with: Windows and Space, Alt and Shift, Shift
/// alone, and those that only the keyboards of Japan and Korea have.
fn turns_tongue(key: VIRTUAL_KEY) -> bool {
    is_modifier(key) || is_windows(key) || key == VK_CAPITAL || matches!(key.0, 0x15..=0x1A | 0x1C..=0x1F | 0xF0..=0xF6)
}

fn is_windows(key: VIRTUAL_KEY) -> bool {
    key == VK_LWIN || key == VK_RWIN
}

impl WinKey {
    /// Forgets the held keys that came up unheard, on the lock screen or over a program with more
    /// rights: every letter typed after that would be one pressed with Windows. Windows itself
    /// knows better, and has not counted the key that comes now yet.
    fn mind(&mut self, is_down: impl Fn(VIRTUAL_KEY) -> bool) {
        self.down = self.down.filter(|key| is_down(*key));
        for (bit, key) in MODIFIERS.into_iter().enumerate() {
            if self.others & 1 << bit != 0 && !is_down(key) {
                self.others &= !(1 << bit);
            }
        }
    }

    fn seen(&mut self, key: VIRTUAL_KEY, down: bool) -> Heard {
        if let Some(bit) = MODIFIERS.iter().position(|other| *other == key) {
            self.others = self.others & !(1 << bit) | u16::from(down) << bit;
        }
        match (is_windows(key), down) {
            (true, true) if self.down != Some(key) => {
                (self.down, self.alone) = (Some(key), self.down.is_none() && self.others == 0);
            }
            (true, false) if self.down == Some(key) => {
                self.down = None;
                return if self.alone { Heard::Alone } else { Heard::Nothing };
            }
            (true, _) => {}
            (false, true) => {
                self.alone = false;
                let [shift, ctrl, alt] = [0, 3, 6].map(|from| self.others >> from & 0b111 != 0);
                let ask = Ask::held(shift, ctrl, alt);
                let ours = match key {
                    VIRTUAL_KEY(0x30..=0x39) => true,
                    VK_T => matches!(ask, Ask::Plain | Ask::New),
                    VK_A | VK_B | VK_N | VK_Q | VK_S | VK_X => ask == Ask::Plain,
                    VK_D => ask == Ask::Menu,
                    VK_ESCAPE => return self.escape(ask),
                    _ => false,
                };
                // Held down it comes again and again.
                if ours && self.down.is_some() && self.taken.replace(key) != Some(key) {
                    return Heard::With(key, ask);
                }
            }
            (false, false) => self.taken = self.taken.filter(|held| *held != key),
        }
        Heard::Nothing
    }

    /// Ctrl and Escape open Start like the Windows key, and nothing else may be held.
    fn escape(&mut self, ask: Ask) -> Heard {
        if ask == Ask::Next && self.down.is_none() && self.taken.replace(VK_ESCAPE) != Some(VK_ESCAPE) {
            return Heard::With(VK_ESCAPE, ask);
        }
        Heard::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_press_does_not_pay_for_an_old_one() {
        let waiting = Waiting(AtomicU64::new(0));
        waiting.told(1000);
        waiting.answered();
        // The timer of the first press rings right after a second one.
        waiting.told(1395);
        assert!(!waiting.is_over(1400));
        assert!(waiting.is_over(1795), "nobody answered the second one");
        assert!(!waiting.is_over(1795), "and it is answered once");
        // Many presses, no answer: the first one counts.
        waiting.told(2000);
        waiting.told(2300);
        assert!(waiting.is_over(2390));
    }

    #[test]
    fn a_key_that_came_up_unheard_is_not_held() {
        let mut win = WinKey::default();
        // Windows and L: it comes up on the lock screen.
        win.seen(VK_LWIN, true);
        win.seen(VK_L, true);
        win.seen(VK_LSHIFT, true);
        win.mind(|key| key == VK_LWIN);
        assert_eq!(win.seen(VK_A, true), Heard::With(VK_A, Ask::Plain), "Windows is still down, Shift is not");
        win.mind(|_| false);
        assert_eq!(win.seen(VK_S, true), Heard::Nothing, "only a letter");
        win.mind(|_| false);
        win.seen(VK_LWIN, true);
        win.mind(|key| key == VK_LWIN);
        assert_eq!(win.seen(VK_LWIN, false), Heard::Alone, "and the next press counts");
    }

    #[test]
    fn what_is_typed_does_not_count_as_a_turn() {
        for key in [VK_LSHIFT, VK_LMENU, VK_RWIN, VK_CAPITAL, VK_KANJI, VK_HANGUL, VK_CONVERT, VK_NONCONVERT] {
            assert!(turns_tongue(key), "{key:?}");
        }
        for key in [VK_A, VK_0, VK_SPACE, VK_RETURN, VK_ESCAPE, VK_BACK, VK_LEFT, VK_OEM_1] {
            assert!(!turns_tongue(key), "{key:?}");
        }
    }

    fn all(keys: &[(VIRTUAL_KEY, bool)]) -> Vec<Heard> {
        let mut state = WinKey::default();
        keys.iter().map(|(key, down)| state.seen(*key, *down)).filter(|heard| *heard != Heard::Nothing).collect()
    }

    #[test]
    fn only_a_press_on_its_own_opens_start() {
        for key in [VK_LWIN, VK_RWIN] {
            assert_eq!(all(&[(key, true), (key, false)]), [Heard::Alone]);
            // Held, it comes again and again.
            assert_eq!(all(&[(key, true), (key, true), (key, true), (key, false)]), [Heard::Alone]);
            // Came up without having gone down, as after the lock screen.
            assert_eq!(all(&[(key, false)]), []);
        }
        for keys in [
            [(VK_LWIN, true), (VK_E, true), (VK_E, false), (VK_LWIN, false)],
            [(VK_LWIN, true), (VK_E, true), (VK_LWIN, false), (VK_E, false)],
            [(VK_LSHIFT, true), (VK_LWIN, true), (VK_LWIN, false), (VK_LSHIFT, false)],
            [(VK_LWIN, true), (VK_RWIN, true), (VK_RWIN, false), (VK_LWIN, false)],
        ] {
            assert_eq!(all(&keys), [], "{keys:?}");
        }
        // Shift was let go of: it counts again.
        let keys = [(VK_LSHIFT, true), (VK_LSHIFT, false), (VK_LWIN, true), (VK_LWIN, false)];
        assert_eq!(all(&keys), [Heard::Alone]);
    }

    #[test]
    fn digits_count_every_time_and_tell_what_is_held() {
        let keys = [(VK_LWIN, true), (VK_1, true), (VK_1, true), (VK_1, false), (VK_1, true), (VK_9, true)];
        assert_eq!(all(&keys), [VK_1, VK_1, VK_9].map(|key| Heard::With(key, Ask::Plain)));
        assert_eq!(all(&[(VK_LWIN, true), (VK_0, true), (VK_LWIN, false)]), [Heard::With(VK_0, Ask::Plain)]);
        for (held, ask) in [(VK_LSHIFT, Ask::New), (VK_RCONTROL, Ask::Next), (VK_LMENU, Ask::Menu)] {
            assert_eq!(all(&[(VK_LWIN, true), (held, true), (VK_1, true)]), [Heard::With(VK_1, ask)]);
        }
        // The other letters are for Windows, and these with more keys are as well.
        assert_eq!(all(&[(VK_LWIN, true), (VK_B, true), (VK_B, false), (VK_E, true)]), [Heard::With(VK_B, Ask::Plain)]);
        assert_eq!(all(&[(VK_LWIN, true), (VK_LCONTROL, true), (VK_LSHIFT, true), (VK_B, true)]), []);
        assert_eq!(all(&[(VK_1, true)]), []);
        for key in [VK_A, VK_N, VK_Q, VK_S, VK_X] {
            assert_eq!(all(&[(VK_LWIN, true), (key, true)]), [Heard::With(key, Ask::Plain)]);
            // The same with Shift is something else, like a picture of the screen.
            assert_eq!(all(&[(VK_LWIN, true), (VK_LSHIFT, true), (key, true)]), []);
        }
        assert_eq!(all(&[(VK_LWIN, true), (VK_D, true)]), [], "the desktop is for Windows");
        assert_eq!(all(&[(VK_LWIN, true), (VK_LMENU, true), (VK_D, true)]), [Heard::With(VK_D, Ask::Menu)]);
        let start = Heard::With(VK_ESCAPE, Ask::Next);
        assert_eq!(all(&[(VK_LCONTROL, true), (VK_ESCAPE, true), (VK_ESCAPE, true), (VK_ESCAPE, false)]), [start]);
        assert_eq!(all(&[(VK_ESCAPE, true)]), []);
        assert_eq!(all(&[(VK_LCONTROL, true), (VK_LSHIFT, true), (VK_ESCAPE, true)]), [], "the Task Manager");
        assert_eq!(all(&[(VK_LWIN, true), (VK_LCONTROL, true), (VK_ESCAPE, true)]), []);
    }
}
