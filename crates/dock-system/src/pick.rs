//! Has the user pick a colour from the screen: it stands still, and a glass that enlarges
//! goes with the pointer. A click takes the pixel in its middle; Escape, the right button
//! and anything else that comes to the front end it.

use std::{cell::RefCell, thread, time::Duration};

use dock_core::colour::hex_text;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Error, Owned, PCWSTR, Result, w},
};

use crate::{com::aside, log};

const CLASS: PCWSTR = w!("TaskbarDockPicker");
/// The panel that was clicked is gone after this long.
const LEAVES: Duration = Duration::from_millis(220);
/// So many pixels are seen across the glass, an odd number, and how many on either side.
const ACROSS: i32 = 13;
const HALF: i32 = ACROSS / 2;
/// At 96 dpi: how large a pixel gets, the ring around the glass, and the label below it.
const EACH: f32 = 11.0;
const RING: f32 = 3.0;
const LABEL: (f32, f32) = (92.0, 28.0);
const GAP: f32 = 8.0;
/// Of the label.
const DARK: [u8; 3] = [30, 24, 22];

/// Blue comes first, as Windows has it.
type Colour = [u8; 3];
type Pixel = [u8; 4];

/// A picture in memory that both Windows and the code below can draw on.
struct Sheet {
    dc: HDC,
    /// Only to be freed.
    _bitmap: Owned<HBITMAP>,
    old: HGDIOBJ,
    bits: *mut Pixel,
    size: (i32, i32),
}

impl Sheet {
    fn new(size: (i32, i32)) -> Result<Self> {
        let header = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: size.0,
            // From the top to the bottom.
            biHeight: -size.1,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        };
        let (about, mut bits) = (BITMAPINFO { bmiHeader: header, ..Default::default() }, std::ptr::null_mut());
        // SAFETY: `about` describes the picture; both handles are freed with this.
        unsafe {
            let bitmap = Owned::new(CreateDIBSection(None, &about, DIB_RGB_COLORS, &mut bits, None, 0)?);
            let dc = CreateCompatibleDC(None);
            if dc.is_invalid() {
                return Err(Error::from_thread());
            }
            Ok(Self { dc, old: SelectObject(dc, (*bitmap).into()), _bitmap: bitmap, bits: bits.cast(), size })
        }
    }

    fn pixels(&mut self) -> &mut [Pixel] {
        // SAFETY: The bitmap has that many pixels of four bytes and lives as long as this;
        // whatever Windows still wants to draw on it is done first.
        unsafe {
            let _ = GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.size.0 * self.size.1) as usize)
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: Its own handles, each freed once. The bitmap goes after this, no longer in use.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
        }
    }
}

struct Pick {
    screen: Sheet,
    /// Where the screen begins, as others may stand left of the main one.
    from: (i32, i32),
    glass: Sheet,
    scale: f32,
    at: (i32, i32),
    /// Its window is on its way out, and tells so itself.
    ends: bool,
    picked: Option<Colour>,
}

thread_local! {
    static PICK: RefCell<Option<Pick>> = const { RefCell::new(None) };
}

/// How the parts of the glass lie on its sheet, in pixels.
struct Plan {
    each: i32,
    ring: f32,
    /// The middle and the radius of the glass.
    middle: f32,
    radius: f32,
    label: RECT,
    size: (i32, i32),
}

fn plan(scale: f32) -> Plan {
    let each = (EACH * scale).round().max(3.0) as i32;
    let ring = RING * scale;
    let wide = (ACROSS * each) as f32 + 2.0 * ring;
    let side = (wide.ceil() as i32) | 1;
    let (w, h, gap) = ((LABEL.0 * scale) as i32, (LABEL.1 * scale) as i32, (GAP * scale) as i32);
    let l = (side - w) / 2;
    Plan {
        each,
        ring,
        middle: side as f32 / 2.0,
        radius: wide / 2.0,
        label: RECT { left: l, top: side + gap, right: l + w, bottom: side + gap + h },
        size: (side, side + gap + h),
    }
}

/// How much of a pixel `d` inside an edge is covered.
fn cover(d: f32) -> f32 {
    (d + 0.5).clamp(0.0, 1.0)
}

fn mix(a: Pixel, b: Colour, part: f32) -> Pixel {
    let one = |n: usize| (f32::from(a[n]) + (f32::from(b[n]) - f32::from(a[n])) * part).round() as u8;
    [one(0), one(1), one(2), 255]
}

/// Paints the glass over `sheet`, which has what lies below it. `seen` tells the colour of
/// a pixel so far from the pointer.
fn enlarge(sheet: &mut [Pixel], plan: &Plan, seen: impl Fn(i32, i32) -> Colour) {
    let half = (plan.each * ACROSS) as f32 / 2.0;
    let own = plan.each as f32 / 2.0;
    let [b, g, r] = seen(0, 0).map(u32::from);
    let mark = if r * 299 + g * 587 + b * 114 > 150_000 { [20; 3] } else { [255; 3] };
    let RECT { left, top, right, bottom } = plan.label;
    for (n, pixel) in sheet.iter_mut().enumerate() {
        let (px, py) = (n as i32 % plan.size.0, n as i32 / plan.size.0);
        let (x, y) = (px as f32 + 0.5 - plan.middle, py as f32 + 0.5 - plan.middle);
        let far = (x * x + y * y).sqrt();
        if plan.radius - far > -1.0 {
            let cell = |v: f32| (((v + half) / plan.each as f32).floor() as i32 - HALF).clamp(-HALF, HALF);
            // A frame around the pixel that is taken.
            let edge = x.abs().max(y.abs());
            let framed = edge > own - 0.5 && edge < own + plan.ring * 0.67;
            let [b, g, r] = if framed { mark } else { seen(cell(x), cell(y)) };
            let [b, g, r, _] = mix([b, g, r, 255], [255; 3], cover(far - (plan.radius - plan.ring)));
            *pixel = mix(*pixel, [b, g, r], cover(plan.radius - far));
        }
        // The label is as round as it is high.
        let round = (bottom - top) as f32 / 2.0;
        let (cx, cy) = (px as f32 + 0.5, py as f32 + 0.5 - (top as f32 + round));
        let along = cx.clamp(left as f32 + round, right as f32 - round);
        let away = ((cx - along).powi(2) + cy * cy).sqrt();
        if round - away > -1.0 {
            *pixel = mix(*pixel, DARK, cover(round - away));
        }
    }
}

impl Pick {
    fn new() -> Result<Self> {
        // SAFETY: Plain questions and drawing calls; the screen's picture is given back.
        unsafe {
            let from = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
            let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
            let (screen, glass) = (Sheet::new((w, h))?, Sheet::new(plan(1.0).size)?);
            let all = GetDC(None);
            let copied = BitBlt(screen.dc, 0, 0, w, h, Some(all), from.0, from.1, SRCCOPY);
            ReleaseDC(None, all);
            copied?;
            let mut at = POINT::default();
            let _ = GetCursorPos(&mut at);
            let at = (at.x - from.0, at.y - from.1);
            Ok(Self { screen, from, glass, scale: 1.0, at, ends: false, picked: None })
        }
    }

    /// Where the glass lies in the window, with the pixel at the pointer in its middle.
    fn place(&self) -> RECT {
        let (w, h) = plan(self.scale).size;
        let (left, top) = (self.at.0 - w / 2, self.at.1 - w / 2);
        RECT { left, top, right: left + w, bottom: top + h }
    }

    /// The colour of the pixel so far from the pointer.
    fn colour(&mut self, x: i32, y: i32) -> Colour {
        let ((w, h), at) = (self.screen.size, self.at);
        let [b, g, r, _] = self.screen.pixels()[((at.1 + y).clamp(0, h - 1) * w + (at.0 + x).clamp(0, w - 1)) as usize];
        [b, g, r]
    }

    fn paint(&mut self, dc: HDC, dirty: RECT) -> Result<()> {
        let (plan, place) = (plan(self.scale), self.place());
        if self.glass.size != plan.size {
            self.glass = Sheet::new(plan.size)?;
        }
        let (glass, (w, h), (left, top)) = (self.glass.dc, plan.size, (place.left, place.top));
        let around: Vec<Colour> =
            (0..ACROSS * ACROSS).map(|n| self.colour(n % ACROSS - HALF, n / ACROSS - HALF)).collect();
        let [b, g, r] = self.colour(0, 0);
        let mut words: Vec<u16> = hex_text([r, g, b]).encode_utf16().collect();
        // SAFETY: Live drawing handles; the font is freed after its last use.
        unsafe {
            BitBlt(glass, 0, 0, w, h, Some(self.screen.dc), left, top, SRCCOPY)?;
            enlarge(self.glass.pixels(), &plan, |x, y| around[((y + HALF) * ACROSS + x + HALF) as usize]);
            let mut look = LOGFONTW {
                lfHeight: -(14.0 * self.scale).round() as i32,
                lfWeight: FW_SEMIBOLD.0 as i32,
                lfCharSet: DEFAULT_CHARSET,
                lfQuality: CLEARTYPE_QUALITY,
                ..Default::default()
            };
            look.lfFaceName[..8].copy_from_slice(w!("Segoe UI").as_wide());
            let font = Owned::new(CreateFontIndirectW(&look));
            let old = SelectObject(glass, (*font).into());
            SetBkMode(glass, TRANSPARENT);
            SetTextColor(glass, COLORREF(0x00FF_FFFF));
            let (mut label, how) = (plan.label, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX);
            DrawTextW(glass, &mut words, &mut label, how);
            SelectObject(glass, old);
            BitBlt(dc, left, top, w, h, Some(glass), 0, 0, SRCCOPY)?;
            // The rest around it, so that nothing flickers.
            ExcludeClipRect(dc, left, top, place.right, place.bottom);
            let (l, t) = (dirty.left, dirty.top);
            BitBlt(dc, l, t, dirty.right - l, dirty.bottom - t, Some(self.screen.dc), l, t, SRCCOPY)
        }
    }
}

fn with<T>(f: impl FnOnce(&mut Pick) -> T) -> Option<T> {
    PICK.with(|pick| pick.try_borrow_mut().ok()?.as_mut().map(f))
}

fn turn_to(hwnd: HWND, at: (i32, i32)) {
    let areas = with(|pick| {
        let old = pick.place();
        pick.at = at;
        [old, pick.place()]
    });
    for area in areas.into_iter().flatten() {
        // SAFETY: A live window of this thread.
        let _ = unsafe { InvalidateRect(Some(hwnd), Some(&area), false) };
    }
}

fn end(hwnd: HWND, takes: bool) {
    let first = with(|pick| {
        let first = !std::mem::replace(&mut pick.ends, true);
        if first && takes {
            pick.picked = Some(pick.colour(0, 0));
        }
        first
    });
    if first == Some(true) {
        // SAFETY: As above.
        let _ = unsafe { DestroyWindow(hwnd) };
    }
}

/// Moves the pointer by a pixel, which the mouse can hardly do.
fn nudge(x: i32, y: i32) {
    if let Some(at) = with(|pick| (pick.from.0 + pick.at.0 + x, pick.from.1 + pick.at.1 + y)) {
        // SAFETY: Plain call. The window hears of it like of any other move.
        let _ = unsafe { SetCursorPos(at.0, at.1) };
    }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let at = (i32::from(lparam.0 as i16), i32::from((lparam.0 >> 16) as i16));
    match msg {
        WM_MOUSEMOVE => turn_to(hwnd, at),
        WM_LBUTTONDOWN => {
            turn_to(hwnd, at);
            end(hwnd, true);
        }
        WM_RBUTTONDOWN => end(hwnd, false),
        WM_KEYDOWN => match VIRTUAL_KEY(wparam.0 as u16) {
            VK_ESCAPE => end(hwnd, false),
            VK_RETURN => end(hwnd, true),
            VK_LEFT => nudge(-1, 0),
            VK_RIGHT => nudge(1, 0),
            VK_UP => nudge(0, -1),
            VK_DOWN => nudge(0, 1),
            _ => {}
        },
        WM_ACTIVATE if wparam.0 as u32 & 0xFFFF == WA_INACTIVE => end(hwnd, false),
        // The glass stands where the pointer would.
        // SAFETY: Plain call.
        WM_SETCURSOR => unsafe {
            SetCursor(None);
            return LRESULT(1);
        },
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut about = PAINTSTRUCT::default();
            // SAFETY: Balanced calls about a live window.
            unsafe {
                let dc = BeginPaint(hwnd, &mut about);
                with(|pick| pick.paint(dc, about.rcPaint));
                let _ = EndPaint(hwnd, &about);
            }
        }
        // SAFETY: Ends the loop of this thread.
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        // SAFETY: Passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
    LRESULT(0)
}

fn run() -> Result<Option<Colour>> {
    let pick = Pick::new()?;
    let ((x, y), (w, h)) = (pick.from, pick.screen.size);
    PICK.set(Some(pick));
    // SAFETY: The class is registered once and stays; the window lives until the loop ends.
    unsafe {
        let module = GetModuleHandleW(None)?.into();
        let class =
            WNDCLASSW { lpfnWndProc: Some(procedure), hInstance: module, lpszClassName: CLASS, ..Default::default() };
        // It is there already the second time.
        RegisterClassW(&class);
        let look = WS_EX_TOPMOST | WS_EX_TOOLWINDOW;
        let hwnd = CreateWindowExW(look, CLASS, None, WS_POPUP, x, y, w, h, None, None, Some(module), None)?;
        with(|pick| pick.scale = GetDpiForWindow(hwnd) as f32 / 96.0);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    Ok(PICK.take().and_then(|pick| pick.picked))
}

/// `on` hears what was picked, red first, or `None`, on a thread of its own.
pub fn pick(on: impl FnOnce(Option<[u8; 3]>) + Send + 'static) {
    aside("pick", move || {
        thread::sleep(LEAVES);
        let picked = run().inspect_err(|e| log!("pick: no colour can be picked: {e}")).ok().flatten();
        on(picked.map(|[b, g, r]| [r, g, b]));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_glass_has_the_pixel_in_its_middle() {
        for scale in [1.0, 1.25, 2.0] {
            let plan = plan(scale);
            let (w, h) = plan.size;
            let mut sheet = vec![[7, 7, 7, 255]; (w * h) as usize];
            enlarge(&mut sheet, &plan, |x, y| if (x, y) == (0, 0) { [200, 30, 30] } else { [0, 90, 0] });
            let at = |x: i32, y: i32| sheet[(y * w + x) as usize];
            let middle = w / 2;
            assert_eq!(at(middle, middle), [200, 30, 30, 255], "{scale}");
            assert_eq!(at(middle + plan.each * 2, middle), [0, 90, 0, 255], "{scale}");
            assert_eq!(at(0, 0), [7, 7, 7, 255], "around it is the screen");
            assert_eq!(at(middle, 2), [255, 255, 255, 255], "the ring");
            assert_eq!(at(middle, (plan.label.top + plan.label.bottom) / 2), [30, 24, 22, 255], "the label");
        }
    }

    #[test]
    fn a_sheet_can_be_painted() {
        let mut sheet = Sheet::new((20, 10)).unwrap();
        sheet.pixels()[199] = [1, 2, 3, 4];
        assert_eq!((sheet.pixels().len(), sheet.pixels()[199]), (200, [1, 2, 3, 4]));
    }
}
