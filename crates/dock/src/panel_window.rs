//! The bubble's own window: it lies unseen over the bubble, takes the pointer and the keys, and
//! holds the live pictures of other windows.

use std::mem::{replace, size_of};

use dock_core::geometry::Rect;
use dock_system::{
    keys,
    thumbnails::{Place, Thumbnails},
    window_list::lay_on_top,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        UI::{Controls::WM_MOUSELEAVE, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::Result,
};

use crate::{
    news::{News, tell},
    panels::PanelNews,
};

pub struct PanelWindow {
    pub hwnd: HWND,
    /// Where it is, while it is there.
    pub at: Option<Rect>,
    pub pictures: Thumbnails,
    /// Whether the pointer is on it.
    pub hovered: bool,
    /// A click leaves the window in use what it is.
    quiet: bool,
}

impl PanelWindow {
    pub fn new(hwnd: HWND) -> Self {
        Self { hwnd, at: None, pictures: Thumbnails::new(hwnd), hovered: false, quiet: false }
    }

    pub fn has_keys(&self) -> bool {
        // SAFETY: Only asks which window is in use.
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    /// `keys`: it takes the keyboard. `first`: it lies above all others.
    pub fn place(&mut self, at: Rect, keys: bool, first: bool) -> Result<()> {
        // SAFETY: This thread's own live window. The user just clicked on the dock, so it may
        // come to the front.
        unsafe {
            let quiet = keys::switches() && !keys;
            if replace(&mut self.quiet, quiet) != quiet {
                let how = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE) & !(WS_EX_NOACTIVATE.0 as isize);
                let how = if quiet { how | WS_EX_NOACTIVATE.0 as isize } else { how };
                SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, how);
            }
            if self.at.replace(at) != Some(at) {
                lay_on_top(self.hwnd, at, first)?;
            }
            if keys && first && !self.has_keys() {
                let _ = SetForegroundWindow(self.hwnd);
            }
        }
        Ok(())
    }

    pub fn hide(&mut self) {
        self.pictures.show(&[]);
        self.hovered = false;
        if self.at.take().is_some() {
            // SAFETY: This thread's own live window.
            let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
        }
    }

    /// Shows live pictures at these places on the screen.
    pub fn show(&mut self, places: impl Iterator<Item = Place>) {
        let Some(Rect { l, t, .. }) = self.at else { return };
        let here = |Rect { l: x, t: y, r, b }: Rect| Rect { l: x - l, t: y - t, r: r - l, b: b - t };
        let places: Vec<Place> =
            places.map(|place| Place { rect: here(place.rect), cut: here(place.cut), ..place }).collect();
        self.pictures.show(&places);
    }
}

/// Asks for a message when the pointer leaves the window.
pub fn hear_leave(hwnd: HWND) {
    let size = size_of::<TRACKMOUSEEVENT>() as u32;
    let mut track = TRACKMOUSEEVENT { cbSize: size, dwFlags: TME_LEAVE, hwndTrack: hwnd, dwHoverTime: 0 };
    // SAFETY: `track` is valid and carries its size.
    let _ = unsafe { TrackMouseEvent(&mut track) };
}

pub fn point(lparam: LPARAM) -> (f32, f32) {
    (f32::from(lparam.0 as i16), f32::from((lparam.0 >> 16) as i16))
}

fn told(news: PanelNews) -> LRESULT {
    tell(News::Panel(news));
    LRESULT(0)
}

pub extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let at = point(lparam);
    if matches!(msg, WM_MOUSEMOVE | WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP) {
        // A finger or a pen does not move there first, and has to be heard leaving as well.
        hear_leave(hwnd);
        told(PanelNews::Pointer(Some(at)));
    }
    if msg == WM_MOUSEACTIVATE && keys::switches() {
        // The window in use stays that until another one is chosen.
        return LRESULT(MA_NOACTIVATE as isize);
    }
    told(match msg {
        WM_MOUSEMOVE => return LRESULT(0),
        WM_MOUSELEAVE => PanelNews::Pointer(None),
        WM_LBUTTONDOWN => {
            // What is dragged is let go of wherever the pointer is then.
            // SAFETY: This thread's own live window.
            unsafe { SetCapture(hwnd) };
            PanelNews::Button { down: true, right: false }
        }
        WM_LBUTTONUP => {
            told(PanelNews::Button { down: false, right: false });
            let mut size = RECT::default();
            // SAFETY: This thread's own live window, and a valid output.
            unsafe {
                let _ = GetClientRect(hwnd, &mut size);
                let _ = ReleaseCapture();
            }
            let inside = (0..size.right).contains(&(at.0 as i32)) && (0..size.bottom).contains(&(at.1 as i32));
            PanelNews::Pointer(inside.then_some(at))
        }
        // Taking the pointer again also says this, with the window itself as its new owner.
        WM_CAPTURECHANGED if lparam.0 != hwnd.0 as isize => PanelNews::LetGo,
        WM_RBUTTONDOWN | WM_RBUTTONUP => PanelNews::Button { down: msg == WM_RBUTTONDOWN, right: true },
        WM_MOUSEWHEEL => PanelNews::Wheel(f32::from((wparam.0 >> 16) as i16) / 120.0),
        WM_KEYDOWN => {
            // SAFETY: Only reads the state of the keys at this message.
            let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(i32::from(key.0)) } < 0;
            PanelNews::Key { key: VIRTUAL_KEY(wparam.0 as u16), ctrl: held(VK_CONTROL), shift: held(VK_SHIFT) }
        }
        WM_CHAR => PanelNews::Letter { unit: wparam.0 as u16, again: lparam.0 & 1 << 30 != 0 },
        // Shift and F10, or the key for it. The right button never comes to this.
        WM_CONTEXTMENU => PanelNews::Key { key: VK_APPS, ctrl: false, shift: false },
        WM_ACTIVATE if wparam.0 as u16 == 0 => PanelNews::Away,
        // SAFETY: Passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    })
}
