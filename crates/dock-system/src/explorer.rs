//! The taskbars of Windows, and the space it keeps free for bars.
//!
//! `ShowWindow(SW_HIDE)` does not last on Windows 11, as Explorer shows its taskbar again.
//! So it is set to auto-hide, which frees its space, and made invisible and open to clicks,
//! as Muelle does (MIT, see THIRD_PARTY.md).

use std::{cell::Cell, mem::size_of};

use dock_core::geometry::Rect;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

use crate::{gpu::native, taskbar::Shell, tray::aside};

const GHOST: isize = (WS_EX_LAYERED.0 | WS_EX_TRANSPARENT.0) as isize;

/// Every talk with Windows about bars goes through here.
fn ask(what: u32, about: &mut APPBARDATA) -> usize {
    about.cbSize = size_of::<APPBARDATA>() as u32;
    // SAFETY: The structure carries its size.
    aside(|| unsafe { SHAppBarMessage(what, about) })
}

/// The taskbars of all monitors.
pub struct Bars;

impl Shell for Bars {
    fn autohide(&self) -> Option<bool> {
        (!bars().is_empty()).then(|| state(&mut main_bar()) & ABS_AUTOHIDE != 0)
    }

    fn set_autohide(&self, on: bool) -> bool {
        let mut bar = main_bar();
        let state = state(&mut bar) & !ABS_AUTOHIDE | if on { ABS_AUTOHIDE } else { 0 };
        bar.lParam = LPARAM(state as isize);
        ask(ABM_SETSTATE, &mut bar);
        // It always claims success.
        self.autohide() == Some(on)
    }

    fn set_ghost(&self, on: bool) -> bool {
        let bars = bars();
        // Every bar gets its turn, also after one that failed.
        let done = bars.iter().filter(|bar| ghost(**bar, on)).count();
        !bars.is_empty() && done == bars.len()
    }

    fn ghosted(&self) -> bool {
        let bars = bars();
        !bars.is_empty() && bars.into_iter().all(is_ghost)
    }
}

/// Whether Explorer has made its taskbar and shows it, or this dock has hidden it.
pub fn has_taskbar() -> bool {
    // SAFETY: Only looks.
    bars().into_iter().any(|bar| is_ghost(bar) || unsafe { IsWindowVisible(bar) }.as_bool())
}

/// Other programs can own a window of the same class, so only those of the program that
/// shows the desktop count.
fn bars() -> Vec<HWND> {
    let owner = |hwnd| {
        let mut pid = 0;
        // SAFETY: A valid output.
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
        pid
    };
    // SAFETY: Only looks.
    let explorer = owner(unsafe { GetShellWindow() });
    let of_class = |class| {
        let mut last = None;
        std::iter::from_fn(move || {
            // SAFETY: Only looks, by a static name.
            last = unsafe { FindWindowExW(None, last, class, None) }.ok();
            last
        })
    };
    let all = [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")].into_iter().flat_map(of_class);
    all.filter(|bar| explorer != 0 && owner(*bar) == explorer).collect()
}

fn main_bar() -> APPBARDATA {
    // SAFETY: Only looks, by a static name.
    APPBARDATA { hWnd: unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default(), ..Default::default() }
}

fn state(bar: &mut APPBARDATA) -> u32 {
    ask(ABM_GETSTATE, bar) as u32
}

fn ghost(bar: HWND, on: bool) -> bool {
    // SAFETY: If the window is gone by now the calls fail, and the check at the end says so.
    unsafe {
        let style = GetWindowLongPtrW(bar, GWL_EXSTYLE);
        if on {
            SetWindowLongPtrW(bar, GWL_EXSTYLE, style | GHOST);
            let _ = SetLayeredWindowAttributes(bar, COLORREF(0), 0, LWA_ALPHA);
            return is_ghost(bar);
        }
        if style & GHOST != 0 {
            let _ = SetLayeredWindowAttributes(bar, COLORREF(0), 255, LWA_ALPHA);
            SetWindowLongPtrW(bar, GWL_EXSTYLE, style & !GHOST);
            // Without a change of its frame it keeps the old look.
            let still = SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = SetWindowPos(bar, None, 0, 0, 0, 0, still | SWP_FRAMECHANGED | SWP_ASYNCWINDOWPOS);
        }
        IsWindow(Some(bar)).as_bool() && GetWindowLongPtrW(bar, GWL_EXSTYLE) & GHOST == 0
    }
}

fn is_ghost(bar: HWND) -> bool {
    let (mut alpha, mut flags) = (255, Default::default());
    // SAFETY: Valid outputs; a window that is gone fails.
    unsafe {
        GetWindowLongPtrW(bar, GWL_EXSTYLE) & GHOST == GHOST
            && GetLayeredWindowAttributes(bar, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && alpha == 0
            && flags.contains(LWA_ALPHA)
    }
}

/// While it lives, maximised windows end above the space it asked for. Windows takes the
/// space back by itself if the dock dies.
pub struct FreeSpace {
    hwnd: HWND,
    message: u32,
    kept: Cell<Option<(Rect, i32)>>,
}

impl FreeSpace {
    /// `hwnd` gets `message` with `ABN_POSCHANGED` when another bar or the screen changed:
    /// `settle` then.
    pub fn new(hwnd: HWND, message: u32) -> Self {
        let space = Self { hwnd, message, kept: Cell::new(None) };
        space.renew();
        space
    }

    fn data(&self) -> APPBARDATA {
        APPBARDATA { hWnd: self.hwnd, uCallbackMessage: self.message, uEdge: ABE_BOTTOM, ..Default::default() }
    }

    /// Also when Explorer, which keeps the list, started anew.
    pub fn renew(&self) {
        ask(ABM_NEW, &mut self.data());
        self.settle();
    }

    /// Keeps `height` pixels free at the bottom of `monitor`; 0 for none.
    pub fn keep(&self, monitor: Rect, height: i32) {
        if self.kept.replace(Some((monitor, height))) != Some((monitor, height)) {
            self.settle();
        }
    }

    pub fn settle(&self) {
        let Some((monitor, height)) = self.kept.get() else { return };
        let rc = native(Rect { t: monitor.b - height, ..monitor });
        let mut data = APPBARDATA { rc, ..self.data() };
        ask(ABM_QUERYPOS, &mut data);
        // The hidden taskbar must not push the space up.
        data.rc = rc;
        ask(ABM_SETPOS, &mut data);
    }
}

impl Drop for FreeSpace {
    fn drop(&mut self) {
        ask(ABM_REMOVE, &mut self.data());
    }
}
