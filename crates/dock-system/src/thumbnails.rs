//! Live pictures of other windows, drawn by Windows itself.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::{replace, size_of},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
};

use dock_core::{WindowId, geometry::Rect};
use windows::{
    Win32::{
        Foundation::{HWND, RECT, SIZE},
        Graphics::{
            Dwm::{
                DWM_THUMBNAIL_PROPERTIES, DWM_TNP_OPACITY, DWM_TNP_RECTDESTINATION, DWM_TNP_RECTSOURCE,
                DWM_TNP_VISIBLE, DwmQueryThumbnailSourceSize, DwmRegisterThumbnail, DwmUnregisterThumbnail,
                DwmUpdateThumbnailProperties,
            },
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
        },
        System::LibraryLoader::{GetProcAddress, LoadLibraryW},
        UI::WindowsAndMessaging::{GA_ROOTOWNER, GetAncestor},
    },
    core::{BOOL, HRESULT, PCSTR, w},
};

use crate::{actions::is_minimised, window_list::hwnd};

/// Where in the window that shows them the picture of a window is, and how clear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub window: WindowId,
    pub rect: Rect,
    /// Only what is in here can be seen of it.
    pub cut: Rect,
    pub alpha: f32,
}

impl Place {
    /// All of it can be seen.
    pub fn whole(window: WindowId, rect: Rect) -> Self {
        Self { window, rect, cut: rect, alpha: 1.0 }
    }

    /// The part of a picture of this size that can be seen, and where.
    fn seen(&self, size: SIZE) -> (RECT, RECT) {
        let (all, seen) = (self.rect, self.rect.within(self.cut));
        let share = |at: i32, from: i32, long: i32, of: i32| (at - from) * of / long.max(1);
        let across = |x| share(x, all.l, all.width(), size.cx);
        let down = |y| share(y, all.t, all.height(), size.cy);
        let rect = |l, t, r, b| RECT { left: l, top: t, right: r, bottom: b };
        (rect(across(seen.l), down(seen.t), across(seen.r), down(seen.b)), rect(seen.l, seen.t, seen.r, seen.b))
    }
}

/// Whether Windows has only a small stand-in for a window that was minimised since it began.
pub(crate) fn is_stand_in(window: WindowId, size: SIZE) -> bool {
    let mut screen = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    // SAFETY: Plain questions; the output carries its size.
    let known = unsafe { GetMonitorInfoW(MonitorFromWindow(hwnd(window), MONITOR_DEFAULTTONEAREST), &mut screen) };
    is_minimised(window) && known.as_bool() && has_shape_of(size, screen.rcWork)
}

/// It has the shape of the free part of the screen.
fn has_shape_of(size: SIZE, free: RECT) -> bool {
    let (w, h) = (free.right - free.left, free.bottom - free.top);
    size.cx <= 600 && (size.cx * h - size.cy * w).abs() <= w
}

/// Shows only `window`, or everything again. The same as the taskbar of Windows does it; not
/// documented.
fn preview(on: bool, window: WindowId, host: HWND) {
    type Preview = unsafe extern "system" fn(BOOL, HWND, HWND, u32, *const c_void) -> HRESULT;
    /// As the taskbar gives it for the picture of a window.
    const TASKBAR: u32 = 3;
    // SAFETY: The function has this number and these arguments since Windows 8; windows that
    // are gone are refused.
    unsafe {
        let Ok(library) = LoadLibraryW(w!("dwmapi.dll")) else { return };
        let Some(preview) = GetProcAddress(library, PCSTR(113 as *const u8)) else { return };
        let preview = std::mem::transmute::<unsafe extern "system" fn() -> isize, Preview>(preview);
        let _ = preview(on.into(), hwnd(window), host, TASKBAR, std::ptr::null());
    }
}

/// Shows everything again after a dock that died while it showed only one window.
pub fn give_back() {
    preview(false, 0, HWND::default());
}

/// What Windows draws of another window, and whether only a part of it is shown.
pub struct Picture(isize, bool);

impl Picture {
    /// `host` is the window it will be drawn over. While Windows still shows how `window` is
    /// minimised, this takes until that is over: up to a quarter of a second.
    pub fn new(host: WindowId, window: WindowId) -> Option<Self> {
        // SAFETY: Fails if either window is gone.
        unsafe { DwmRegisterThumbnail(hwnd(host), hwnd(window)) }.ok().map(|id| Self(id, false))
    }

    fn put(&mut self, place: &Place) {
        let there = place.rect.intersects(place.cut);
        let was = replace(&mut self.1, there && place.rect.within(place.cut) != place.rect);
        // SAFETY: A live picture.
        let size = (was || self.1).then(|| unsafe { DwmQueryThumbnailSourceSize(self.0) }.ok()).flatten();
        let (from, to) = place.seen(size.unwrap_or_default());
        let mut flags = DWM_TNP_RECTDESTINATION | DWM_TNP_OPACITY | DWM_TNP_VISIBLE;
        if size.is_some() {
            flags |= DWM_TNP_RECTSOURCE;
        }
        let about = DWM_THUMBNAIL_PROPERTIES {
            dwFlags: flags,
            rcDestination: to,
            rcSource: from,
            opacity: (place.alpha.clamp(0.0, 1.0) * 255.0) as u8,
            fVisible: there.into(),
            ..Default::default()
        };
        // SAFETY: A live picture and valid properties.
        let _ = unsafe { DwmUpdateThumbnailProperties(self.0, &about) };
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        // SAFETY: Registered above and given back once.
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

pub struct Thumbnails {
    host: HWND,
    shown: HashMap<WindowId, (Picture, Place)>,
    peeks: Option<WindowId>,
}

impl Thumbnails {
    /// They are drawn over `host`, a window of this thread.
    pub fn new(host: HWND) -> Self {
        Self { host, shown: HashMap::new(), peeks: None }
    }

    /// How large a window's picture is. `None` if Windows has none.
    pub fn size(&self, window: WindowId) -> Option<(f32, f32)> {
        // SAFETY: Plain questions; the picture is given back right away.
        unsafe {
            let thumbnail = DwmRegisterThumbnail(self.host, hwnd(window)).ok()?;
            let size = DwmQueryThumbnailSourceSize(thumbnail).ok();
            let _ = DwmUnregisterThumbnail(thumbnail);
            size.filter(|size| !is_stand_in(window, *size)).map(|size| (size.cx as f32, size.cy as f32))
        }
    }

    pub fn any(&self) -> bool {
        !self.shown.is_empty()
    }

    /// Shows this window on the screen, with only the edges of all others, or everything as it
    /// is.
    pub fn peek(&mut self, window: Option<WindowId>) {
        if window != self.peeks {
            // Windows puts it right below the window it is given. The glass is the owner of `host`
            // and lies below that one: it would be covered.
            // SAFETY: Only asks. A window without an owner is its own.
            let lowest = unsafe { GetAncestor(self.host, GA_ROOTOWNER) };
            preview(window.is_some(), window.or(self.peeks).unwrap_or(0), lowest);
            self.peeks = window;
        }
    }

    /// Shows these and no others.
    pub fn show(&mut self, places: &[Place]) {
        self.shown.retain(|window, _| places.iter().any(|place| place.window == *window));
        for place in places {
            if self.shown.get(&place.window).is_some_and(|(_, last)| last == place) {
                continue;
            }
            let known = self.shown.remove(&place.window).map(|(picture, _)| picture);
            if let Some(picture) = known.or_else(|| Picture::new(self.host.0 as WindowId, place.window)) {
                self.put(picture, *place);
            }
        }
    }

    /// Shows this one, too.
    pub fn put(&mut self, mut picture: Picture, place: Place) {
        picture.put(&place);
        self.shown.insert(place.window, (picture, place));
    }
}

/// The picture of one window, for somebody who must never wait: while windows come to the front,
/// Windows takes up to two frames for each thing it is asked to do with one.
pub struct Live(Sender<Place>);

impl Live {
    /// `None` if there is no thread for it.
    pub fn new(host: WindowId, window: WindowId) -> Option<Self> {
        let (put, places) = channel();
        let show = move || Self::follow(host, window, &places);
        thread::Builder::new().name("live picture".into()).spawn(show).ok().map(|_| Self(put))
    }

    fn follow(host: WindowId, window: WindowId, places: &Receiver<Place>) {
        // Before anybody wants to see it, as that takes the longest.
        let Some(mut picture) = Picture::new(host, window) else { return };
        while let Ok(place) = places.recv() {
            // Only where it is by now counts.
            picture.put(&places.try_iter().last().unwrap_or(place));
        }
    }

    /// Shows it here from now on, or as soon as Windows has it.
    pub fn put(&self, place: Place) {
        // Without the thread there is no picture, as of a window that is gone.
        let _ = self.0.send(place);
    }
}

impl Drop for Thumbnails {
    fn drop(&mut self) {
        self.peek(None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    #[test]
    fn a_picture_that_is_cut_is_not_squeezed() {
        let rect = Rect { l: 100, t: 0, r: 300, b: 100 };
        let place = Place { cut: Rect { l: 150, t: -50, r: 900, b: 60 }, ..Place::whole(1, rect) };
        let (from, to) = place.seen(SIZE { cx: 800, cy: 400 });
        assert_eq!((from.left, from.top, from.right, from.bottom), (200, 0, 800, 240));
        assert_eq!((to.left, to.top, to.right, to.bottom), (150, 0, 300, 60));
        let (from, _) = Place::whole(1, rect).seen(SIZE { cx: 800, cy: 400 });
        assert_eq!((from.left, from.top, from.right, from.bottom), (0, 0, 800, 400));
    }

    /// A window that is minimised from the start or a moment later, and never takes the keyboard.
    fn minimised(size: (i32, i32), later: bool) -> HWND {
        crate::window_list::count_in_points();
        let style = WS_OVERLAPPEDWINDOW | if later { WINDOW_STYLE(0) } else { WS_VISIBLE | WS_MINIMIZE };
        let quiet = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        // SAFETY: Windows' own class; the windows belong to this thread.
        unsafe {
            let (class, name) = (w!("STATIC"), w!("t"));
            let new = CreateWindowExW(quiet, class, name, style, 20, 20, size.0, size.1, None, None, None, None);
            let new = new.unwrap();
            if later {
                for (how, ms) in [(SW_SHOWNOACTIVATE, 150), (SW_MINIMIZE, 300)] {
                    let _ = ShowWindow(new, how);
                    let until = std::time::Instant::now() + std::time::Duration::from_millis(ms);
                    let mut msg = MSG::default();
                    while std::time::Instant::now() < until {
                        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            DispatchMessageW(&msg);
                        }
                        std::thread::sleep(std::time::Duration::from_millis(5));
                    }
                }
            }
            new
        }
    }

    #[test]
    fn only_a_window_that_was_open_has_a_picture() {
        let host = minimised((300, 200), false);
        let (never, was) = (minimised((400, 300), false), minimised((400, 300), true));
        let size = |of: HWND| Thumbnails::new(host).size(of.0 as isize);
        let (none, some) = (size(never), size(was));
        // SAFETY: All belong to this thread.
        [host, never, was].into_iter().for_each(|window| unsafe { DestroyWindow(window) }.unwrap());
        assert_eq!(none, None);
        let (w, h) = some.unwrap();
        assert!((350.0..=400.0).contains(&w) && (270.0..=300.0).contains(&h), "{w} x {h}");
    }

    #[test]
    fn a_live_picture_goes_with_whoever_wanted_it() {
        let (host, of) = (minimised((300, 200), false), minimised((400, 300), true));
        let (at, window) = (host.0 as WindowId, of.0 as WindowId);
        let (put, places) = channel();
        let follows = thread::spawn(move || Live::follow(at, window, &places));
        for r in [10, 50, 100] {
            put.send(Place::whole(window, Rect { l: 0, t: 0, r, b: 75 })).unwrap();
        }
        assert!(!follows.is_finished());
        drop(put);
        follows.join().unwrap();
        // One of a window that is gone says nothing, and whoever moves it does not notice.
        // SAFETY: Both belong to this thread.
        [host, of].into_iter().for_each(|window| unsafe { DestroyWindow(window) }.unwrap());
        let gone = Live::new(at, window).unwrap();
        gone.put(Place::whole(window, Rect { l: 0, t: 0, r: 100, b: 75 }));
    }

    #[test]
    fn a_stand_in_has_the_shape_of_the_free_space() {
        let free = |bottom| RECT { left: 0, top: 0, right: 1920, bottom };
        for (h, bottom) in [(104, 998), (113, 1080), (108, 1032)] {
            assert!(has_shape_of(SIZE { cx: 200, cy: h }, free(bottom)), "{h} {bottom}");
        }
        assert!(!has_shape_of(SIZE { cx: 200, cy: 150 }, free(1080)));
        assert!(!has_shape_of(SIZE { cx: 1920, cy: 1080 }, free(1080)), "a window that is maximised");
    }
}
