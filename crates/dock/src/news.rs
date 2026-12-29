//! What the dock hears, from any thread, and when it has something to do by itself.

use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicIsize, Ordering::Relaxed},
    },
    time::Instant,
};

use dock_core::{WindowId, apps::AppKey, notes::Note};
use dock_system::{
    capture::CaptureEvent, drop::DropNews, icons::Icon, keys::KeySignal, notifications::Fresh, recent::JumpList,
    toasts::Heard, tray::Said, window_list::Signal,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP},
};

use crate::{content::Content, grip::Press, panels::PanelNews, start::StartNews};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnCard {
    Look,
    Click,
    /// The middle button.
    Close,
    /// So far, in 1/120 of a notch. More than 0 is away from the hand.
    Wheel(i16),
}

pub enum News {
    /// Where the pointer is on the bar.
    Pointer(Option<(f32, f32)>),
    Press(Press),
    Panel(PanelNews),
    Window(Signal),
    Captured(CaptureEvent),
    Key(KeySignal),
    /// An icon that was asked for by this number.
    Icon(u64, Option<Icon>),
    /// The files an app had open last.
    Recent(AppKey, JumpList),
    /// What a program told the taskbar about one of its windows.
    Said(WindowId, Said),
    Start(StartNews),
    /// Something a widget shows is new: this takes it over.
    Widgets(Box<dyn FnOnce(&mut Content) + Send>),
    /// The picture of a window for its way into its icon is there, or will not come.
    Picture,
    /// The pointer did this there, on the window with the cards of Alt+Tab or Win+Tab.
    Card(OnCard, (i32, i32)),
    /// Files are dragged over the bar, or over the bubble.
    Files {
        bar: bool,
        news: DropNews,
    },
    /// The notifications of Windows. `None` if it does not let the dock read them.
    Notes(Option<Vec<Note>>, Vec<Fresh>),
    /// Those that Windows would show on the screen now.
    Toasts(Heard),
    /// Apps were installed or removed.
    Apps,
    /// This app could not be started.
    Failed(AppKey),
    Locked(bool),
    ScreenOff(bool),
    /// The computer was plugged in or unplugged.
    Power,
    /// Fonts were installed or removed.
    Fonts,
    /// The clock was set, or stood still.
    Time,
    /// The monitors or the space on them changed.
    Layout,
    Wallpaper,
    /// Another bar at the edge of the screen changed.
    Space,
    /// Explorer started anew.
    Explorer,
    /// Windows is shutting down, and the taskbar was given back.
    Over,
    /// Somebody asks the dock to end.
    End,
}

impl News {
    /// What it is called in the log.
    pub fn name(&self) -> &'static str {
        match self {
            Self::Pointer(_) => "pointer",
            Self::Press(_) => "press",
            Self::Panel(_) => "panel",
            Self::Window(_) => "window",
            Self::Captured(_) => "capture",
            Self::Key(_) => "key",
            Self::Icon(..) => "icon",
            Self::Recent(..) => "recent files",
            Self::Said(..) => "said",
            Self::Start(_) => "start",
            Self::Widgets(_) => "widgets",
            Self::Picture => "picture",
            Self::Card(..) => "card",
            Self::Files { .. } => "files",
            Self::Notes(..) => "notes",
            Self::Toasts(_) => "toasts",
            Self::Apps => "apps",
            Self::Failed(_) => "failed",
            Self::Locked(_) => "locked",
            Self::ScreenOff(_) => "screen off",
            Self::Power => "power",
            Self::Fonts => "fonts",
            Self::Time => "time",
            Self::Layout => "layout",
            Self::Wallpaper => "wallpaper",
            Self::Space => "space",
            Self::Explorer => "explorer",
            Self::Over => "over",
            Self::End => "end",
        }
    }
}

static NEWS: Mutex<Vec<News>> = Mutex::new(Vec::new());
static HOST: AtomicIsize = AtomicIsize::new(0);
/// Only wakes the main loop.
const WAKE: u32 = WM_APP;

/// The window whose thread is to be woken from now on.
pub fn wake(host: HWND) {
    HOST.store(host.0 as isize, Relaxed);
}

/// The number of that window.
pub fn host() -> isize {
    HOST.load(Relaxed)
}

pub fn tell(news: News) {
    let mut all = NEWS.lock().unwrap_or_else(PoisonError::into_inner);
    all.push(news);
    // The others are taken with the first one.
    if all.len() == 1 {
        let host = HWND(HOST.load(Relaxed) as *mut _);
        // SAFETY: Posting to a window that is gone only fails.
        let _ = unsafe { PostMessageW(Some(host), WAKE, WPARAM(0), LPARAM(0)) };
    }
}

/// Puts all news into `empty`, the oldest first. To be called after every wait.
pub fn take(empty: &mut Vec<News>) {
    std::mem::swap(empty, &mut *NEWS.lock().unwrap_or_else(PoisonError::into_inner));
}

/// What has its time.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Due {
    /// See that the taskbar is still hidden and the guard alive.
    Check,
    /// `--seconds` have passed.
    End,
    /// One second of `--stats`.
    Second,
    /// The bar must have a picture by now.
    Picture,
    Clock,
    /// Some windows say only a moment after they appear which app they belong to.
    ReadAgain,
    /// Windows may have other titles now.
    Rename,
    /// An app that was started counts as not started.
    Started,
    /// See whether windows lie over the dock, and where the pointer is.
    Look,
    /// The pointer has rested long enough, or the caret is to blink.
    Panel,
    /// Read which apps there are.
    Apps,
    /// Write everything anew, as there are other fonts.
    Fonts,
    /// Read what the widgets show, or let a clock on them go on.
    Beat,
    /// A banner has been there long enough.
    Banner,
    /// Nobody has walked on along the dock for a while.
    Walk,
    /// Alt and Tab are held long enough for the tray, or see whether they still are.
    Tray,
    /// The time of a clock or a reminder is up.
    Ring,
    /// The taskbar of Windows has been shown for long enough.
    Peek,
    /// See whether there is a newer version.
    Update,
    /// Write down how the dock is.
    State,
    /// Make the bar again.
    Build,
}

#[derive(Debug, Default)]
pub struct Dues([Option<Instant>; Due::Build as usize + 1]);

impl Dues {
    pub fn set(&mut self, what: Due, at: Option<Instant>) {
        self.0[what as usize] = at;
    }

    /// Has it come at this time, unless it comes sooner anyway.
    pub fn hurry(&mut self, what: Due, at: Option<Instant>) {
        let known = self.0[what as usize];
        self.set(what, at.map(|at| known.map_or(at, |known| known.min(at))));
    }

    /// Whether its time has come. Then it is not due any more.
    pub fn take(&mut self, what: Due, now: Instant) -> bool {
        self.0[what as usize].take_if(|at| *at <= now).is_some()
    }

    pub fn next(&self) -> Option<Instant> {
        self.0.iter().flatten().min().copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn what_is_due_comes_once_and_in_time() {
        let (mut dues, now) = (Dues::default(), Instant::now());
        let later = |ms| now + Duration::from_millis(ms);
        dues.set(Due::Clock, Some(later(50)));
        dues.set(Due::Build, Some(later(20)));
        assert_eq!(dues.next(), Some(later(20)));
        assert!(!dues.take(Due::Build, later(19)));
        assert!(dues.take(Due::Build, later(20)) && !dues.take(Due::Build, later(20)));
        dues.set(Due::Clock, None);
        assert!(dues.next().is_none() && !dues.take(Due::Clock, later(99)));
    }

    #[test]
    fn news_stays_in_order_whoever_tells_it() {
        std::thread::spawn(|| tell(News::Locked(true))).join().unwrap();
        tell(News::Locked(false));
        // Other tests run at the same time, and what they start tells things, too.
        let ours = || {
            let mut all = Vec::new();
            take(&mut all);
            all.retain(|news| matches!(news, News::Locked(_)));
            all
        };
        assert!(matches!(ours()[..], [News::Locked(true), News::Locked(false)]));
        assert!(ours().is_empty());
    }
}
