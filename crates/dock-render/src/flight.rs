//! Draws a window on its way into its icon. See `flight.hlsl` for the look.

use std::mem::replace;

use dock_core::{
    flight::{Flight, Style},
    geometry::Rect,
};
use dock_system::gpu::{Device, Levels, Pixels};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::Direct3D11::{ID3D11RenderTargetView, ID3D11ShaderResourceView},
    },
    core::Result,
};

use crate::{
    surface::{Pen, Reads, Surface, code, onto},
    timer::Timer,
};

/// The shadow ends this far from the shape, at 96 dpi; `MARGIN` in the shader.
pub const FLIGHT_MARGIN: f32 = 40.0;
/// The cloth hangs on so many rows.
const ROWS: usize = 65;

/// `cbuffer Flight` in the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct FlightNumbers {
    rect: [f32; 4],
    window: [f32; 4],
    pixel: [f32; 2],
    corner: f32,
    round: f32,
    glass: f32,
    alpha: f32,
    scale: f32,
    unused: f32,
    rows: [[f32; 4]; ROWS],
}

/// The picture of a window on the graphics card, in every size down to one pixel.
pub struct FlightPicture {
    view: ID3D11ShaderResourceView,
    pub size: (i32, i32),
    /// The radius of the window's own corners.
    pub corner: f32,
}

impl FlightPicture {
    /// `bgra` holds every row of a picture this large. Takes a few milliseconds, so better on
    /// the thread that read it.
    pub fn new(device: &Device, (w, h): (u32, u32), bgra: &[u8]) -> Result<Self> {
        let next = |w, h, bgra: &[u8]| (w > 1 || h > 1).then(|| Pixels::half(w, h, bgra));
        let smaller = std::iter::successors(next(w, h, bgra), |last| next(last.width, last.height, &last.bgra));
        let smaller: Vec<Pixels> = smaller.collect();
        let levels: Vec<&[u8]> = [bgra].into_iter().chain(smaller.iter().map(|level| &level.bgra[..])).collect();
        // Nobody draws to it, but of others the Intel driver makes two more copies: 25 MB for a
        // window as large as the screen.
        let view = device.view(&device.texture((w, h), Levels::Full(&levels), true)?)?;
        Ok(Self { view, size: (w as i32, h as i32), corner: 0.0 })
    }

    pub(crate) fn view(&self) -> ID3D11ShaderResourceView {
        self.view.clone()
    }
}

pub struct FlightPainter {
    device: Device,
    drop: Pen<FlightNumbers>,
    cloth: Pen<FlightNumbers>,
    timer: Option<Timer>,
}

impl FlightPainter {
    pub fn new(device: &Device) -> Result<Self> {
        Ok(Self {
            drop: Pen::new(device, code!("drop_corner"), code!("drop"), Reads::Slanted)?,
            cloth: Pen::new(device, code!("cloth_corner"), code!("cloth"), Reads::Slanted)?,
            timer: None,
            device: device.clone(),
        })
    }

    /// Times every frame from now on.
    pub fn measure(&mut self) -> Result<()> {
        self.timer = Some(Timer::new(&self.device)?);
        Ok(())
    }

    /// Draws one moment into `target`, which lies at `place` on the screen. Whatever was
    /// there before is gone.
    pub(crate) fn draw(
        &self,
        target: &ID3D11RenderTargetView,
        place: Rect,
        flight: &Flight,
        picture: &FlightPicture,
        (scale, alpha): (f32, f32),
    ) {
        let (x, y) = (place.l as f32, place.t as f32);
        let from = |[l, t, r, b]: [f32; 4]| [l - x, t - y, r - x, b - y];
        let (s, size) = (flight.shape(), (place.width() as f32, place.height() as f32));
        let cloth = flight.style == Style::Pull;
        let mut rows = [[0.0; 4]; ROWS];
        for (i, row) in rows.iter_mut().enumerate().filter(|_| cloth) {
            let down = i as f32 / (ROWS - 1) as f32;
            let [l, r, at] = flight.row(down);
            *row = [l - x, r - x, at - y, down];
        }
        let (pen, corners) = if cloth { (&self.cloth, 2 * ROWS as u32) } else { (&self.drop, 4) };
        pen.set(&FlightNumbers {
            rect: from([s.l, s.t, s.r, s.b]),
            window: from(flight.window.edges()),
            pixel: [1.0 / size.0, 1.0 / size.1],
            corner: picture.corner,
            round: s.round,
            glass: s.glass,
            alpha: s.alpha * alpha,
            scale,
            unused: 0.0,
            rows,
        });
        // SAFETY: A live target of this device.
        unsafe { self.device.ctx.ClearRenderTargetView(target, &[0.0; 4]) };
        onto(&self.device, target);
        let all = Rect { l: 0, t: 0, r: place.width(), b: place.height() };
        pen.draw(all, all, &[Some(picture.view.clone())], corners);
    }
}

/// What a flight is shown on: the inside of a window that lies over all of its way.
pub struct FlightStage {
    surface: Surface,
    place: Rect,
    /// The part of the screen the last frame was drawn on.
    last: Option<Rect>,
}

impl FlightStage {
    /// `hwnd` lies at `place` on the screen.
    pub fn new(device: &Device, hwnd: HWND, place: Rect) -> Result<Self> {
        // Below the pictures Windows itself draws in the window.
        let surface = Surface::new(device, hwnd, false, (0, 0), (place.width() as u32, place.height() as u32))?;
        Ok(Self { surface, place, last: None })
    }

    /// Draws one moment and shows it. Returns how long the graphics card took for one a little
    /// earlier, while measuring.
    pub fn show(
        &mut self,
        painter: &mut FlightPainter,
        flight: &Flight,
        picture: &FlightPicture,
        look: (f32, f32),
    ) -> Result<Option<f32>> {
        let now = part_of(area(flight, look.0), self.place);
        // While the dock is out of the way, windows go to where it waits below the screen.
        let Some(changed) = changed(&mut self.last, now) else { return Ok(None) };
        let changed = if self.surface.is_new() { self.place } else { changed };
        let gpu_ms = painter.timer.as_mut().and_then(Timer::begin);
        painter.draw(&self.surface.target, self.place, flight, picture, look);
        if let Some(timer) = &mut painter.timer {
            timer.end();
        }
        // All of it was drawn, but Windows needs to put together only what is new.
        let (x, y) = (self.place.l, self.place.t);
        self.surface.present(Rect { l: changed.l - x, t: changed.t - y, r: changed.r - x, b: changed.b - y })?;
        Ok(gpu_ms)
    }
}

/// What of `area` lies in `place`. Windows takes no rectangle that is empty or reaches out.
fn part_of(area: Rect, place: Rect) -> Option<Rect> {
    area.intersects(place).then(|| area.within(place))
}

/// Where the shape is now, and where it was and must be gone.
fn changed(last: &mut Option<Rect>, now: Option<Rect>) -> Option<Rect> {
    replace(last, now).into_iter().chain(now).reduce(Rect::union)
}

/// The part of the screen one moment is drawn on, with its shadow.
fn area(flight: &Flight, scale: f32) -> Rect {
    let rows = [0.0, 0.25, 0.5, 0.75, 1.0].map(|v| flight.row(v));
    let [l, r, t] =
        rows.into_iter().reduce(|a, b| [a[0].min(b[0]), a[1].max(b[1]), a[2].min(b[2])]).unwrap_or_default();
    let b = rows.iter().fold(t, |most, row| most.max(row[2]));
    Rect::around([l, t, r, b], FLIGHT_MARGIN * scale + 2.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::{device, window};

    const SIZE: (u32, u32) = (400, 300);
    const PLACE: Rect = Rect { l: 0, t: 0, r: 400, b: 300 };
    const WINDOW: Rect = Rect { l: 50, t: 40, r: 250, b: 160 };
    const ICON: Rect = Rect { l: 280, t: 250, r: 320, b: 290 };

    /// Left half red, right half blue.
    fn picture(device: &Device) -> FlightPicture {
        let half = |x| if x % 200 < 100 { [0, 0, 200, 0] } else { [200, 0, 0, 0] };
        FlightPicture::new(device, (200, 120), &(0..200 * 120).flat_map(half).collect::<Vec<u8>>()).unwrap()
    }

    fn at(pixels: &[u8], x: u32, y: u32) -> [u8; 4] {
        pixels[((y * SIZE.0 + x) * 4) as usize..][..4].try_into().unwrap()
    }

    fn drawn(style: Style, seconds: f32) -> Vec<u8> {
        let device = device();
        let mut flight = Flight::new(WINDOW, ICON, style, false);
        (0..(seconds * 100.0) as u32).for_each(|_| flight.step(0.01));
        let (painter, picture) = (FlightPainter::new(&device).unwrap(), picture(&device));
        crate::help::drawn(&device, SIZE, |target| painter.draw(target, PLACE, &flight, &picture, (1.0, 1.0)))
    }

    #[test]
    fn no_trail_is_left_behind() {
        let at = |l| Some(Rect { l, t: 0, r: l + 10, b: 10 });
        let mut last = None;
        // Comes, moves, goes below the screen, stays there.
        let seen = [at(0), at(5), None, None].map(|now| changed(&mut last, now));
        assert_eq!(seen, [at(0), Some(Rect { l: 0, t: 0, r: 15, b: 10 }), at(5), None]);
    }

    #[test]
    fn it_starts_as_the_window_itself() {
        for style in [Style::Drop, Style::Pull, Style::Fade] {
            let p = drawn(style, 0.0);
            for (x, y) in [(60, 50), (100, 100), (55, 150)] {
                let [b, g, r, a] = at(&p, x, y);
                assert!(r.abs_diff(200) < 3 && b < 3 && g < 3 && a == 255, "{style:?} {:?}", [b, g, r, a]);
            }
            let [b, _, r, a] = at(&p, 240, 100);
            assert!(b.abs_diff(200) < 3 && r < 3 && a == 255, "{style:?}");
            assert_eq!(at(&p, 390, 5), [0; 4], "nothing far from it");
        }
    }

    #[test]
    fn below_the_screen_nothing_is_to_be_seen() {
        let mut flight = Flight::new(WINDOW, Rect { l: 280, t: 390, r: 320, b: 430 }, Style::Drop, false);
        assert_eq!(part_of(area(&flight, 1.0), PLACE).map(|part| part.b), Some(202));
        (0..100).for_each(|_| flight.step(0.01));
        assert_eq!(part_of(area(&flight, 1.0), PLACE), None);
    }

    /// On a real window, as Windows is the one that refuses.
    #[test]
    fn no_moment_is_refused_on_the_way_below_the_screen() {
        let device = device();
        let (mut painter, picture) = (FlightPainter::new(&device).unwrap(), picture(&device));
        let below = Rect { l: 280, t: 390, r: 320, b: 430 };
        for opening in [false, true] {
            let mut stage = FlightStage::new(&device, window(SIZE), PLACE).unwrap();
            let mut flight = Flight::new(WINDOW, below, Style::Drop, opening);
            for moment in 0..60 {
                let shown = stage.show(&mut painter, &flight, &picture, (1.0, 1.0));
                assert!(shown.is_ok(), "opening {opening}, moment {moment}: {:?}", shown.err());
                flight.step(0.01);
            }
        }
    }

    #[test]
    fn on_the_way_it_is_elsewhere() {
        for style in [Style::Drop, Style::Pull] {
            let p = drawn(style, 0.2);
            assert!(at(&p, 60, 50)[3] < 90, "{style:?} has left its corner");
            assert!((0..SIZE.1).any(|y| (0..SIZE.0).any(|x| at(&p, x, y)[3] > 150)), "{style:?} is somewhere");
        }
    }

    #[test]
    fn in_the_end_nothing_is_left_over() {
        for style in [Style::Drop, Style::Fade, Style::Pull] {
            let p = drawn(style, 0.6);
            assert!((0..240).all(|y| (0..SIZE.0).all(|x| at(&p, x, y)[3] < 3)), "{style:?}");
        }
    }

    #[test]
    fn nothing_is_drawn_outside_the_part_windows_is_told_about() {
        for (style, ms) in
            [Style::Drop, Style::Pull, Style::Fade].into_iter().flat_map(|s| [0, 60, 120, 200].map(|ms| (s, ms)))
        {
            let mut flight = Flight::new(WINDOW, ICON, style, false);
            (0..ms).for_each(|_| flight.step(0.001));
            let (p, a) = (drawn(style, ms as f32 / 1000.0), area(&flight, 1.0));
            let outside =
                |x: u32, y: u32| (x as i32) < a.l || (x as i32) >= a.r || (y as i32) < a.t || (y as i32) >= a.b;
            let seen = (0..SIZE.1)
                .flat_map(|y| (0..SIZE.0).map(move |x| (x, y)))
                .find(|(x, y)| outside(*x, *y) && at(&p, *x, *y)[3] > 0);
            assert_eq!(seen, None, "{style:?} after {ms} ms, {a:?}");
        }
    }
}
