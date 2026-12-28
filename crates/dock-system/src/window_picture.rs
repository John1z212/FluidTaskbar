//! What a window looks like, also once it is minimised: Windows keeps its last picture and lends
//! it to other windows. The window itself is never asked, so it may hang.

use std::{
    mem::size_of,
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, Sender, TryRecvError, channel},
    },
    thread,
    time::{Duration, Instant},
};

use dock_core::{WindowId, air::Seen, geometry::Rect};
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

use crate::{
    thumbnails::{Place, Thumbnails},
    window_list::state_of,
};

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

/// So many pixels are read at once, if it is more than one window: about 40 ms, most of which is
/// waiting. So several are read side by side, but no more than need little memory.
const AT_ONCE: i32 = 2_300_000;
const SIDE_BY_SIDE: usize = 3;

/// Reads several windows, each in the size that is given, on threads of its own: a few at once,
/// the first ones first. `each` gets them as soon as they are there; those that cannot be read are
/// left out. It stops once `each` says that nobody waits for them any more.
pub fn read_all(
    windows: Vec<(WindowId, (i32, i32))>,
    each: impl Fn(WindowId, Picture) -> bool + Send + Sync + 'static,
) {
    let lots = lots(&windows);
    let (count, all) = (lots.len().min(SIDE_BY_SIDE), Arc::new((Mutex::new(lots.into_iter()), each)));
    for _ in 0..count {
        let all = all.clone();
        // Without a thread the windows go without pictures.
        let _ = thread::Builder::new().name("window pictures".into()).spawn(move || {
            let Ok(host) = Host::new() else { return };
            let mut lent = Thumbnails::new(host.0);
            let next = || all.0.lock().ok()?.next();
            while let Some(lot) = next() {
                if !read_lot(&lot, &host, &mut lent, &all.1) {
                    // Nor do the others go on.
                    _ = all.0.lock().map(|mut rest| rest.by_ref().for_each(drop));
                }
            }
        });
    }
}

/// The windows that are read at once: where they lie on one picture, and how large that is.
type Lot = (Vec<Place>, (i32, i32));

fn lots(windows: &[(WindowId, (i32, i32))]) -> Vec<Lot> {
    let mut lots: Vec<Lot> = Vec::new();
    for (id, (w, h)) in windows {
        let (w, h) = ((*w).clamp(1, LARGEST as i32), (*h).clamp(1, LARGEST as i32));
        let fits = |(_, (wide, tall)): &&mut Lot| (tall + h) * w.max(*wide) <= AT_ONCE && tall + h <= LARGEST as i32;
        let (places, (wide, tall)) = match lots.pop_if(|lot| fits(&lot)) {
            Some(lot) => lot,
            None => (Vec::new(), (1, 0)),
        };
        let mut places = places;
        places.push(Place::whole(*id, Rect { l: 0, t: tall, r: w, b: tall + h }));
        lots.push((places, (wide.max(w), tall + h)));
    }
    lots
}

/// Returns whether anybody waits for more.
fn read_lot(
    (places, size): &Lot,
    host: &Host,
    lent: &mut Thumbnails,
    each: impl Fn(WindowId, Picture) -> bool,
) -> bool {
    // Windows lends no picture of a window that is gone, or never had one.
    let there: Vec<_> = places.iter().filter(|place| lent.size(place.window).is_some()).copied().collect();
    let Ok(drawn) = Drawing::all(&there, host, lent, *size) else { return true };
    let (row, all) = (size.0 as usize * 4, drawn.bgra());
    there.into_iter().all(|place| {
        let (w, h) = (place.rect.width() as usize * 4, place.rect.height() as u32);
        let rows = all.chunks_exact(row).skip(place.rect.t as usize).take(h as usize);
        let bgra: Vec<u8> = rows.flat_map(|row| &row[..w]).copied().collect();
        each(place.window, Picture { size: (w as u32 / 4, h), bgra: &bgra })
    })
}

/// Enough to tell a window from an empty one, and too few to cost anything.
const FEW: (i32, i32) = (96, 60);
/// Some show what they were for a moment, and only then are empty.
const STEADY: Duration = Duration::from_millis(60);
/// After this long nobody waits for the window any more.
const PATIENCE: Duration = Duration::from_millis(700);

/// Tells when a window that comes back has drawn itself: Windows shows it at once, but what is in
/// it comes up to a tenth of a second later, with a browser for instance. Made while it is still
/// minimised.
pub struct Return {
    back: Sender<()>,
    drawn: Receiver<()>,
}

impl Return {
    pub fn of(id: WindowId) -> Self {
        let ((back, told), (done, drawn)) = (channel(), channel());
        // Without a thread `done` is dropped, and nobody waits.
        let _ = thread::Builder::new().name("window return".into()).spawn(move || {
            let Ok(host) = Host::new() else { return };
            let mut lent = Thumbnails::new(host.0);
            let mut look = || Drawing::of(id, &host, &mut lent, FEW).map(|all| all.bgra().to_vec());
            let Ok(was) = look() else { return };
            // Fails once the picture is on its way back into the dock.
            if told.recv().is_err() {
                return;
            }
            let (until, mut since) = (Instant::now() + PATIENCE, None);
            while Instant::now() < until && state_of(id) != Seen::Gone {
                // Each look waits for the next frame of Windows.
                let Ok(now) = look() else { break };
                let drawn = state_of(id) == Seen::Open && is_drawn(&was, &now);
                since = since.filter(|_| drawn).or_else(|| drawn.then(Instant::now));
                if since.is_some_and(|since| since.elapsed() >= STEADY) {
                    break;
                }
            }
            let _ = done.send(());
        });
        Self { back, drawn }
    }

    /// The window was just told to come back.
    pub fn begin(&self) {
        let _ = self.back.send(());
    }

    pub fn is_drawn(&self) -> bool {
        self.drawn.try_recv() != Err(TryRecvError::Empty)
    }
}

/// Whether `now` shows about as much as `was`. It need not be the same: a film goes on.
fn is_drawn(was: &[u8], now: &[u8]) -> bool {
    let pixels = |all: &[u8]| all.as_chunks::<4>().0.to_vec();
    let apart = |a: &[u8; 4], b: &[u8; 4]| (0..3).any(|i| a[i].abs_diff(b[i]) > 12);
    let edges = |all: &[[u8; 4]]| {
        all.chunks(FEW.0 as usize).flat_map(|row| row.windows(2)).filter(|two| apart(&two[0], &two[1])).count()
    };
    let (was, now) = (pixels(was), pixels(now));
    let other = was.iter().zip(&now).filter(|(a, b)| apart(a, b)).count();
    let (much, there) = (edges(&was), edges(&now));
    other * 50 <= was.len() || (much * 50 > was.len() && there * 10 >= much * 7)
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
        Self::all(&[Place::whole(id, Rect { l: 0, t: 0, r: w, b: h })], host, lent, (w, h))
    }

    /// The same with several of them on a picture of this size.
    fn all(places: &[Place], host: &Host, lent: &mut Thumbnails, (w, h): (i32, i32)) -> Result<Self> {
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
            lent.show(places);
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
    fn many_windows_are_read_at_once_each_in_its_size() {
        let (one, two) = (coloured(0x1450a0, (300, 220)), coloured(0x28a03c, (260, 300)));
        let ids = [one, two].map(|hwnd| hwnd.0 as isize);
        let (told, news) = channel();
        read_all(vec![(ids[0], (150, 110)), (77, (50, 50)), (ids[1], (60, 80))], move |id, picture| {
            let (w, h) = picture.size;
            let at = ((h / 2 * w + w / 2) * 4) as usize;
            assert_eq!(picture.bgra.len() as u32, w * h * 4);
            told.send((id, picture.size, picture.bgra[at..at + 3].to_vec())).is_ok()
        });
        // Ends once the thread is through.
        let seen: Vec<_> = news.iter().collect();
        // SAFETY: This thread's own windows.
        [one, two].into_iter().for_each(|hwnd| unsafe { DestroyWindow(hwnd).unwrap() });
        assert_eq!(seen, [(ids[0], (150, 110), vec![0x14, 0x50, 0xa0]), (ids[1], (60, 80), vec![0x28, 0xa0, 0x3c])]);
    }

    #[test]
    fn no_lot_is_too_large_and_none_is_left_out() {
        for (size, count, most) in [((1300, 800), 9, 5), ((300, 200), 60, 3), ((9000, 9000), 3, 3), ((0, 0), 5, 1)] {
            let windows: Vec<_> = (0..count).map(|n| (n, size)).collect();
            let lots = lots(&windows);
            assert!(lots.len() <= most, "{size:?}: {}", lots.len());
            assert!(lots.iter().flat_map(|(places, _)| places).map(|place| place.window).eq(0..count));
            for (places, (w, h)) in &lots {
                assert!(places.len() == 1 || w * h <= AT_ONCE && *h <= LARGEST as i32);
                assert_eq!(places.last().map(|place| (place.rect.r, place.rect.b)), Some((*w, *h)));
            }
        }
    }

    /// `cargo test --release how_long -- --ignored --nocapture`
    #[test]
    #[ignore = "only measures"]
    fn how_long_five_cards_take() {
        let five = [0; 5].map(|_| coloured(0x1450a0, (1200, 900)));
        for _ in 0..5 {
            let (began, (told, news)) = (Instant::now(), channel());
            let five = five.map(|hwnd| (hwnd.0 as isize, (1300, 812))).to_vec();
            read_all(five, move |_, _| told.send(began.elapsed()).is_ok());
            println!("{:?}", news.iter().collect::<Vec<_>>());
        }
        // SAFETY: This thread's own windows.
        five.into_iter().for_each(|hwnd| unsafe { DestroyWindow(hwnd).unwrap() });
    }

    #[test]
    fn an_empty_window_is_not_drawn_yet() {
        let few = (FEW.0 * FEW.1) as usize;
        let of = |colour: &dyn Fn(usize) -> u8| (0..few).flat_map(|i| [colour(i), 40, 90, 0]).collect::<Vec<u8>>();
        let (page, empty) = (of(&|i| if i % 5 < 2 { 230 } else { 20 }), of(&|_| 32));
        assert!(is_drawn(&page, &page) && is_drawn(&empty, &empty));
        assert!(!is_drawn(&page, &empty) && !is_drawn(&empty, &of(&|_| 250)));
        // Only its upper part.
        assert!(!is_drawn(&page, &of(&|i| if i < few / 3 && i % 5 < 2 { 230 } else { 20 })));
        // It moved on meanwhile.
        assert!(is_drawn(&page, &of(&|i| if i % 5 > 2 { 230 } else { 20 })));
    }

    #[test]
    fn a_window_that_comes_back_is_told_and_one_that_does_not_holds_nobody_up() {
        let hwnd = coloured(0x3264c8, (300, 220));
        // SAFETY: This thread's own window.
        let _ = unsafe { ShowWindow(hwnd, SW_MINIMIZE) };
        pump(300);
        let back = Return::of(hwnd.0 as isize);
        pump(200);
        assert!(!back.is_drawn(), "nobody asked it to come back");
        back.begin();
        pump(100);
        assert!(!back.is_drawn(), "it is still minimised");
        // SAFETY: This thread's own window.
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        pump(300);
        assert!(back.is_drawn());
        let gone = Return::of(hwnd.0 as isize);
        gone.begin();
        // SAFETY: This thread's own window.
        unsafe { DestroyWindow(hwnd).unwrap() };
        pump(200);
        assert!(gone.is_drawn());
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
