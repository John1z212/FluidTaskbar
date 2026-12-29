//! The screen without the dock, while others may see the dock. A window hidden from captures is
//! hidden from everybody; the magnifier of Windows leaves windows out of its own picture only.

use std::{
    cell::RefCell,
    env::current_exe,
    ffi::c_void,
    io::{Read, Write, stdin, stdout},
    process::{Child, Command, Stdio},
    slice::from_raw_parts,
    thread,
    time::{Duration, Instant},
};

use dock_core::geometry::Rect;
use windows::{
    Win32::{
        Foundation::{E_FAIL, E_INVALIDARG, HWND, LPARAM, RECT, WPARAM},
        Graphics::Gdi::HRGN,
        System::Threading::GetCurrentThreadId,
        UI::{HiDpi::*, Magnification::*, WindowsAndMessaging::*},
    },
    core::{BOOL, PCWSTR, Result, w},
};

/// The first argument of the program when it is to be the helper.
pub const HELPER: &str = "--below";
/// The helper is asked for a picture; where follows in the two parameters.
const LOOK: u32 = WM_APP;

/// Asks a helper for pictures, a program of its own: the magnifier takes 90 MB of memory and gives
/// them back only with its process. The helper ends with this, and with the dock.
pub struct Below {
    helper: Child,
    without: Vec<isize>,
    pixels: Vec<u8>,
    need: Need,
}

/// How large the helper has become, and when that was needed last.
struct Need {
    most: usize,
    last: Instant,
}

impl Need {
    /// Whether a new helper would do with half of what this one looks at, and has for a while: a
    /// large lens costs up to four times as much as the one of the bar alone.
    fn is_over(&mut self, size: usize, now: Instant) -> bool {
        self.most = self.most.max(size);
        if size * 2 > self.most {
            self.last = now;
        }
        now - self.last > SHRINKS
    }
}

const SHRINKS: Duration = Duration::from_secs(60);

impl Below {
    /// `without`: the windows that are left out.
    pub fn new(without: &[isize]) -> Result<Self> {
        let helper = Command::new(current_exe()?)
            .arg(HELPER)
            .args(without.iter().map(isize::to_string))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()?;
        let need = Need { most: 0, last: Instant::now() };
        Ok(Self { helper, without: without.to_vec(), pixels: Vec::new(), need })
    }

    /// What `region` looks like now, half as wide and half as high: rows of BGRA, four bytes a pixel,
    /// without gaps. The glass needs no more, and a panel is up to 10 MB otherwise, for every frame of
    /// a film behind it.
    pub fn look(&mut self, region: Rect) -> Result<&[u8]> {
        if self.need.is_over(bytes(region), Instant::now()) {
            *self = Self::new(&self.without)?;
        }
        let (Some(ask), Some(answer)) = (&mut self.helper.stdin, &mut self.helper.stdout) else {
            return Err(E_FAIL.into());
        };
        let place = [region.l, region.t, region.r, region.b].map(i32::to_le_bytes);
        ask.write_all(place.as_flattened())?;
        self.pixels.resize(bytes(region), 0);
        answer.read_exact(&mut self.pixels)?;
        Ok(&self.pixels)
    }
}

impl Drop for Below {
    fn drop(&mut self) {
        let _ = self.helper.kill();
        let _ = self.helper.wait();
    }
}

fn bytes(region: Rect) -> usize {
    (region.width() / 2) as usize * (region.height() / 2) as usize * 4
}

/// Mixes four pixels into one, as a graphics card does, and puts them at the end of `to`.
fn halve(upper: &[u8], lower: &[u8], to: &mut Vec<u8>) {
    // Two of the four parts of a pixel at a time, each with room for the sum.
    const PARTS: u32 = 0x00ff_00ff;
    let begin = to.len();
    to.resize(begin + upper.len() / 8 * 4, 0);
    let pairs = upper.as_chunks::<8>().0.iter().zip(lower.as_chunks::<8>().0);
    for (out, (upper, lower)) in to[begin..].as_chunks_mut::<4>().0.iter_mut().zip(pairs) {
        let both = |[a, b, c, d, e, f, g, h]: [u8; 8]| [[a, b, c, d], [e, f, g, h]].map(u32::from_le_bytes);
        let ([a, b], [c, d]) = (both(*upper), both(*lower));
        let mean = |shift: u32| {
            let sum = [a, b, c, d].iter().fold(0x0002_0002, |sum, pixel| sum + (pixel >> shift & PARTS));
            sum >> 2 & PARTS
        };
        *out = (mean(0) | mean(8) << 8).to_le_bytes();
    }
}

/// The whole life of the helper, given what follows `HELPER`: the windows to leave out. A picture
/// for every place it reads.
pub fn serve(args: impl Iterator<Item = String>) -> Result<()> {
    let windows = args.map(|arg| arg.parse().map(|window: isize| HWND(window as *mut _)));
    let without: Vec<HWND> = windows.collect::<std::result::Result<_, _>>().map_err(|_| E_INVALIDARG)?;
    if without.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    // SAFETY: Called before the first window.
    let thread = unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        GetCurrentThreadId()
    };
    let mut lens = Lens::new(&without)?;
    // Waits elsewhere, so that the windows here always answer Windows.
    thread::spawn(move || {
        let (mut from, mut to) = ([0; 8], [0; 8]);
        while stdin().read_exact(&mut from).and_then(|()| stdin().read_exact(&mut to)).is_ok() {
            let (from, to) = (WPARAM(usize::from_le_bytes(from)), LPARAM(isize::from_le_bytes(to)));
            // SAFETY: That thread has windows and therefore a queue.
            let _ = unsafe { PostThreadMessageW(thread, LOOK, from, to) };
        }
        // SAFETY: As above.
        let _ = unsafe { PostThreadMessageW(thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
    });
    let mut message = MSG::default();
    // SAFETY: Plain message loop.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.hwnd.is_invalid() && message.message == LOOK {
            let half = |both: usize| (both as i32, (both >> 32) as i32);
            let ((l, t), (r, b)) = (half(message.wParam.0), half(message.lParam.0 as usize));
            lens.look(Rect { l, t, r, b }, |pixels| stdout().write_all(pixels).and_then(|()| stdout().flush()))??;
        } else {
            // SAFETY: As it came.
            unsafe { DispatchMessageW(&message) };
        }
    }
    Ok(())
}

#[derive(Default)]
struct Picture {
    /// Of the lens that looks.
    size: (i32, i32),
    /// What is wanted of it, from its corner.
    asked: (i32, i32),
    /// The rows of that, halved, without gaps.
    pixels: Vec<u8>,
}

thread_local! {
    static PICTURE: RefCell<Picture> = RefCell::default();
}

fn window(class: PCWSTR, style: WINDOW_STYLE, (wide, tall): (i32, i32), parent: Option<HWND>) -> Result<HWND> {
    // SAFETY: The class is a static text; the parent is this thread's own.
    unsafe { CreateWindowExW(WS_EX_TOOLWINDOW, class, w!(""), style, 0, 0, wide, tall, parent, None, None, None) }
}

/// Belongs to the thread that made it. Nobody ever sees its two windows.
struct Lens {
    host: HWND,
    without: Vec<HWND>,
    /// It only grows, as each new one takes a little memory for good. One in use cannot change its
    /// size: Windows then writes past the end of its own memory.
    lens: HWND,
    size: (i32, i32),
}

/// So much larger it becomes at least, or every new icon would need another one.
const STEP: (i32, i32) = (320, 128);

impl Lens {
    fn new(without: &[HWND]) -> Result<Self> {
        // SAFETY: Plain calls; both classes exist, the second one since `MagInitialize`.
        unsafe {
            MagInitialize().ok()?;
            let host = window(w!("Static"), WS_POPUP, (0, 0), None)?;
            Ok(Self { host, without: without.to_vec(), lens: HWND::default(), size: (0, 0) })
        }
    }

    /// Has a lens at least as large as `asked`.
    fn grow(&mut self, asked: (i32, i32)) -> Result<()> {
        if asked.0 <= self.size.0 && asked.1 <= self.size.1 {
            return Ok(());
        }
        let up = |has: i32, n: i32, step: i32| has.max((n + step - 1) / step * step);
        let size = (up(self.size.0, asked.0, STEP.0), up(self.size.1, asked.1, STEP.1));
        // SAFETY: This thread's own windows; the first may be none, which only fails. Once a lens
        // has made a picture, Windows does not mind the list any more.
        unsafe {
            let _ = DestroyWindow(self.lens);
            self.size = (0, 0);
            self.lens = window(WC_MAGNIFIERW, WS_CHILD | WS_VISIBLE, size, Some(self.host))?;
            let count = self.without.len() as i32;
            MagSetWindowFilterList(self.lens, MW_FILTERMODE_EXCLUDE, count, self.without.as_mut_ptr()).ok()?;
            MagSetImageScalingCallback(self.lens, Some(take)).ok()?;
        }
        self.size = size;
        Ok(())
    }

    /// Shows `on` the picture as it is now, halved.
    fn look<T>(&mut self, region: Rect, on: impl FnOnce(&[u8]) -> T) -> Result<T> {
        if region.width() < 2 || region.height() < 2 {
            return Err(E_INVALIDARG.into());
        }
        let asked = (region.width(), region.height());
        self.grow(asked)?;
        // It looks at a place of its own size, or the picture would be stretched.
        let size = self.size;
        let place = RECT { left: region.l, top: region.t, right: region.l + size.0, bottom: region.t + size.1 };
        PICTURE.with_borrow_mut(|picture| {
            (picture.size, picture.asked) = (size, asked);
            picture.pixels.clear();
        });
        // SAFETY: This thread's own live window. `take` has run when the call is back.
        unsafe { MagSetWindowSource(self.lens, place) }.ok()?;
        let whole = bytes(region);
        PICTURE.with_borrow(
            |Picture { pixels, .. }| if pixels.len() == whole { Ok(on(pixels)) } else { Err(E_FAIL.into()) },
        )
    }
}

impl Drop for Lens {
    fn drop(&mut self) {
        // SAFETY: Made by this thread; the lens goes with its host.
        unsafe {
            let _ = DestroyWindow(self.host);
            let _ = MagUninitialize();
        }
    }
}

/// Windows hands over a picture.
unsafe extern "system" fn take(
    _: HWND,
    data: *mut c_void,
    about: MAGIMAGEHEADER,
    _: *mut c_void,
    _: MAGIMAGEHEADER,
    _: RECT,
    _: RECT,
    _: HRGN,
) -> BOOL {
    PICTURE.with_borrow_mut(|Picture { size, asked, pixels }| {
        // Windows may hand over one of another size, laid out in another way.
        let fits = *size == (about.width as i32, about.height as i32);
        let (row, rows) = (asked.0 as usize * 4, asked.1 as usize);
        let (from, pitch) = (about.offset as usize, about.stride as usize);
        if fits && !data.is_null() && pitch >= row && from + rows.saturating_sub(1) * pitch + row <= about.cbSize {
            pixels.clear();
            // SAFETY: Windows lends `cbSize` bytes, and the last row ends within them.
            let row = |y: usize| unsafe { from_raw_parts(data.cast::<u8>().add(from + y * pitch), row) };
            for y in 0..rows / 2 {
                halve(row(y * 2), row(y * 2 + 1), pixels);
            }
        }
    });
    true.into()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use windows::Win32::{
        Foundation::{COLORREF, LRESULT},
        Graphics::Gdi::{CreateSolidBrush, UpdateWindow},
    };

    use super::*;
    use crate::window_list::ON_TOP;

    /// Windows lets one thread of a program look at a time.
    static ONE: Mutex<()> = Mutex::new(());

    unsafe extern "system" fn plain(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        // SAFETY: Handed on as it came.
        unsafe { DefWindowProcW(hwnd, message, w, l) }
    }

    #[test]
    fn it_wants_the_windows_to_leave_out() {
        for wrong in ["", "a", "77 x"] {
            assert!(serve(wrong.split(' ').map(str::to_owned)).is_err(), "{wrong}");
        }
    }

    /// Two small windows for a moment, one over the other.
    #[test]
    fn it_sees_what_lies_below_a_window() {
        const PLACE: Rect = Rect { l: 8, t: 8, r: 72, b: 24 };
        let (_one, _top) = (ONE.lock(), ON_TOP.lock());
        let class = |name, colour| {
            // SAFETY: Plain calls; the windows go with this thread.
            unsafe {
                let brush = CreateSolidBrush(COLORREF(colour));
                RegisterClassW(&WNDCLASSW {
                    lpfnWndProc: Some(plain),
                    hbrBackground: brush,
                    lpszClassName: name,
                    ..Default::default()
                });
                let style = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
                let (w, h) = (PLACE.width(), PLACE.height());
                let made = CreateWindowExW(
                    style,
                    name,
                    w!(""),
                    WS_POPUP | WS_VISIBLE,
                    PLACE.l,
                    PLACE.t,
                    w,
                    h,
                    None,
                    None,
                    None,
                    None,
                );
                let made = made.unwrap();
                let _ = UpdateWindow(made);
                made
            }
        };
        let (_low, top) = (class(w!("BelowTestLow"), 0x0010_2030), class(w!("BelowTestTop"), 0x0040_5060));
        std::thread::sleep(std::time::Duration::from_millis(150));
        let middle = |pixels: &[u8]| {
            let at = ((PLACE.height() / 4 * PLACE.width() / 2 + PLACE.width() / 4) * 4) as usize;
            [pixels[at], pixels[at + 1], pixels[at + 2]]
        };
        let seen = |without: &[HWND]| Lens::new(without).unwrap().look(PLACE, middle).unwrap();
        assert_eq!((seen(&[HWND::default()]), seen(&[top])), ([0x40, 0x50, 0x60], [0x10, 0x20, 0x30]));
    }

    #[test]
    fn four_pixels_become_one() {
        let grey = |all: &[u8]| all.iter().flat_map(|v| [*v, 255 - *v, 0, 255]).collect::<Vec<_>>();
        let mut to = vec![7];
        halve(&grey(&[0, 40, 255, 255, 9]), &grey(&[80, 121, 255, 254, 9]), &mut to);
        assert_eq!(to, [7, 60, 195, 0, 255, 255, 0, 0, 255], "the last one of an odd row is left out");
    }

    /// The place changes with every panel that opens, and Windows does not bear a lens whose size
    /// changes.
    #[test]
    fn it_sees_places_of_other_sizes() {
        let _one = ONE.lock();
        let mut lens = Lens::new(&[HWND::default()]).unwrap();
        for n in 0..60 {
            let place = Rect { l: 90 - n, t: 200 - n * 3, r: 700 + n * 7 % 90, b: 260 + n * 11 % 60 };
            assert_eq!(lens.look(place, <[u8]>::len).unwrap(), bytes(place), "{place:?}");
        }
        assert_eq!(lens.size, (960, 384), "no larger than needed");
    }

    #[test]
    fn a_helper_that_is_too_large_goes_after_a_while() {
        let start = Instant::now();
        let at = |secs| start + Duration::from_secs(secs);
        let mut need = Need { most: 0, last: start };
        assert!(!need.is_over(100, at(500)), "the bar alone, however long");
        assert!(!need.is_over(900, at(510)), "a panel opens");
        assert!(!need.is_over(100, at(560)), "and may open again soon");
        assert!(need.is_over(100, at(571)));
    }
}
