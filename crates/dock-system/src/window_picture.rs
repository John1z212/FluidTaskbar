//! What a window looks like, also once it is minimised: Windows keeps its last picture and lends
//! it to other windows. The window itself is never asked, so it may hang.

use std::{mem::size_of, thread};

use dock_core::{WindowId, geometry::Rect};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        Graphics::{Dwm::DwmFlush, Gdi::*},
        Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow},
        System::LibraryLoader::GetModuleHandleW,
        UI::WindowsAndMessaging::*,
    },
    core::{Owned, Result, w},
};

use crate::thumbnails::{Place, Thumbnails};

/// Far left of every screen.
const NOWHERE: i32 = -30_000;
/// Larger ones than any screen are not worth it.
const LARGEST: f32 = 8192.0;

/// Rows from the top, 4 bytes for each pixel: blue, green, red, and one without meaning.
pub struct Picture<'a> {
    pub size: (u32, u32),
    pub bgra: &'a [u8],
}

/// Reads the visible part of a window, without its shadow, on a thread of its own: about 20 ms.
/// `done` gets it there, and nothing of it is kept.
pub fn read(id: WindowId, done: impl FnOnce(Option<Picture>) + Send + 'static) {
    // Without a thread `done` is dropped, and the window goes without an effect.
    let _ = thread::Builder::new().name("window picture".into()).spawn(move || with_picture(id, done));
}

/// Clearing away what it took is the slowest part of it all, so `done` does not wait for that.
fn with_picture<R>(id: WindowId, done: impl FnOnce(Option<Picture>) -> R) -> R {
    let Ok(host) = Host::new() else { return done(None) };
    let mut lent = Thumbnails::new(host.0);
    let size = lent.size(id).filter(|(w, h)| [w, h].iter().all(|side| (1.0..=LARGEST).contains(*side)));
    let drawn = size.and_then(|(w, h)| Drawing::of(id, &host, &mut lent, (w as i32, h as i32)).ok());
    // Windows lends no picture of protected films.
    let seen = |all: &&Drawing| all.bgra().as_chunks::<4>().0.iter().any(|pixel| pixel[..3] != [0; 3]);
    done(drawn.as_ref().filter(seen).map(|all| Picture { size: all.size, bgra: all.bgra() }))
}

/// A window of the dock's own that nobody sees. Windows draws the picture on it, and what is on an
/// own window can be read.
struct Host(HWND);

impl Host {
    fn new() -> Result<Self> {
        let class = w!("TaskbarDockPicture");
        // SAFETY: Static class name and a window procedure that lives as long as the program. A
        // class that exists already is simply used again.
        unsafe {
            let instance = GetModuleHandleW(None)?.into();
            let about = WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                lpszClassName: class,
                ..Default::default()
            };
            RegisterClassW(&about);
            let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT;
            CreateWindowExW(style, class, w!(""), WS_POPUP, NOWHERE, 0, 1, 1, None, None, Some(instance), None)
                .map(Self)
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // SAFETY: Made by this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// A bitmap whose pixels are memory of this program: a picture of the whole screen is 8 MB, so what
/// Windows drew is used where it is.
struct Drawing {
    _bitmap: Owned<HBITMAP>,
    bits: *const u8,
    size: (u32, u32),
}

impl Drawing {
    /// Has the picture drawn on `host`, pixel for pixel, and that drawn here.
    fn of(id: WindowId, host: &Host, lent: &mut Thumbnails, (w, h): (i32, i32)) -> Result<Self> {
        #[allow(non_snake_case)]
        let bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            // Negative: rows from the top.
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let (about, mut bits) = (BITMAPINFO { bmiHeader, ..Default::default() }, std::ptr::null_mut());
        // SAFETY: A live window of this thread, valid input and output. The bitmap is taken out of
        // the device context again before that goes.
        unsafe {
            let bitmap = Owned::new(CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut bits, None, 0)?);
            SetWindowPos(host.0, None, NOWHERE, 0, w, h, SWP_NOACTIVATE | SWP_NOZORDER)?;
            lent.show(&[Place { window: id, rect: Rect { l: 0, t: 0, r: w, b: h }, alpha: 1.0 }]);
            let _ = ShowWindow(host.0, SW_SHOWNOACTIVATE);
            DwmFlush()?;
            let dc = CreateCompatibleDC(None);
            let before = SelectObject(dc, (*bitmap).into());
            let done = PrintWindow(host.0, dc, PRINT_WINDOW_FLAGS(PW_RENDERFULLCONTENT)).ok();
            let _ = GdiFlush();
            SelectObject(dc, before);
            let _ = DeleteDC(dc);
            done?;
            Ok(Self { _bitmap: bitmap, bits: bits.cast(), size: (w as u32, h as u32) })
        }
    }

    fn bgra(&self) -> &[u8] {
        // SAFETY: That many bytes belong to the bitmap as long as it lives, and nothing draws on it
        // any more.
        unsafe { std::slice::from_raw_parts(self.bits, self.size.0 as usize * self.size.1 as usize * 4) }
    }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: Passes on exactly what Windows sent.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use windows::{Win32::Foundation::COLORREF, core::PCWSTR};

    use super::*;
    use crate::window_list::{count_in_points, exists, returns_to, seen_at, state_of};
    use dock_core::air::Seen;

    fn pump(ms: u64) {
        let (mut msg, end) = (MSG::default(), Instant::now() + Duration::from_millis(ms));
        while Instant::now() < end {
            // SAFETY: Valid message, own thread.
            unsafe {
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    /// A window of one colour that never takes the keyboard.
    fn coloured(colour: u32, (w, h): (i32, i32)) -> HWND {
        count_in_points();
        // SAFETY: A class and a window of this thread.
        unsafe {
            let name: Vec<u16> = format!("DockPictureTest{colour:x}\0").encode_utf16().collect();
            let class = PCWSTR(name.as_ptr());
            let instance = GetModuleHandleW(None).unwrap().into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(procedure),
                hInstance: instance,
                hbrBackground: CreateSolidBrush(COLORREF(colour)),
                lpszClassName: class,
                ..Default::default()
            });
            let quiet = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
            let style = WS_OVERLAPPEDWINDOW;
            let new = CreateWindowExW(quiet, class, w!("t"), style, 20, 20, w, h, None, None, Some(instance), None);
            let new = new.unwrap();
            let _ = ShowWindow(new, SW_SHOWNOACTIVATE);
            pump(150);
            new
        }
    }

    #[test]
    fn a_minimised_window_still_has_its_picture_and_its_place() {
        let hwnd = coloured(0x3264c8, (300, 220));
        let id = hwnd.0 as isize;
        let seen = seen_at(id).unwrap();
        assert_eq!(state_of(id), Seen::Open);
        // SAFETY: This thread's own window.
        let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        pump(300);
        assert_eq!((state_of(id), seen_at(id)), (Seen::Minimised, None));
        let (size, middle) = with_picture(id, |picture| {
            let picture = picture.unwrap();
            let (w, h) = picture.size;
            let at = ((h / 2 * w + w / 2) * 4) as usize;
            ((w as i32, h as i32), picture.bgra[at..at + 3].to_vec())
        });
        assert_eq!(middle, [0x32, 0x64, 0xc8]);
        assert_eq!(size, (seen.width(), seen.height()));
        assert_eq!(returns_to(id, size), Some(seen));
        // SAFETY: This thread's own window.
        unsafe { DestroyWindow(hwnd).unwrap() };
        assert!(with_picture(id, |picture| picture.is_none()));
        assert!(state_of(id) == Seen::Gone && !exists(id) && returns_to(id, size).is_none());
    }

    #[test]
    fn a_picture_without_anything_on_it_is_none() {
        let hwnd = coloured(0, (300, 220));
        // Its frame is not black, so only what is all black counts.
        let id = hwnd.0 as isize;
        assert!(with_picture(id, |picture| picture.is_some()));
        // SAFETY: This thread's own window. Without a frame nothing but black is left.
        unsafe {
            SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            SetWindowPos(hwnd, None, 20, 20, 300, 220, SWP_FRAMECHANGED | SWP_NOACTIVATE | SWP_NOZORDER).unwrap();
        }
        pump(150);
        assert!(with_picture(id, |picture| picture.is_none()));
        // SAFETY: This thread's own window.
        unsafe { DestroyWindow(hwnd).unwrap() };
    }
}
