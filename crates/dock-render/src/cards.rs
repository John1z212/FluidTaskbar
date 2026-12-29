//! Draws windows as cards in the air. See `cards.hlsl` for the look.

use std::{
    mem::replace,
    sync::atomic::{AtomicU32, Ordering::Relaxed},
    time::Duration,
};

use dock_core::{
    cards::{Head, Pose},
    geometry::Rect,
    scenery::Corner,
};
use dock_system::gpu::{Device, made};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST, Direct3D11::*, Dxgi::Common::*},
    },
    core::{Result, s},
};

use crate::{
    flight::FlightPicture,
    names::Names,
    surface::{Pen, Reads, Surface, code, onto},
    timer::Timer,
};

/// The shadow ends this far from the card, at 96 dpi.
const AROUND: f32 = 62.0;
/// A graphics card that works on a frame for more than this share of the time there is for it
/// gets less to draw.
const BUSY: f32 = 0.6;
/// So many frames one after the other tell that.
const FRAMES: u32 = 24;
/// Then at least so much less, and never less than the least.
const FEWER: f32 = 0.75;
const FEWEST: f32 = 0.5;
/// Cards that together are more than so many times as large as the screen lie on top of each other.
const PILE: f32 = 1.5;

/// How large the cards are drawn, of 1000: what was found out stays true until the dock ends.
static DETAIL: AtomicU32 = AtomicU32::new(1000);

/// `cbuffer Card` in the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct CardNumbers {
    across: [f32; 4],
    down: [f32; 4],
    away: [f32; 4],
    half: [f32; 2],
    pixel: [f32; 2],
    corner: f32,
    rim: f32,
    alpha: f32,
    dark: f32,
    scale: f32,
    around: f32,
    there: f32,
    wet: f32,
    mirror: f32,
    head: f32,
    start: f32,
    end: f32,
    name_at: [f32; 2],
    name_size: [f32; 2],
    name_tall: f32,
    long: f32,
    layer: f32,
    unused: f32,
}

/// `cbuffer Scenery` in the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct SceneryNumbers {
    origin: [f32; 2],
    pixel: [f32; 2],
}

/// One card at one moment.
#[derive(Clone, Copy)]
pub struct Card<'a> {
    pub pose: Pose,
    /// Without one it is plain glass.
    pub picture: Option<&'a FlightPicture>,
    pub corner: f32,
    /// How far the glass below it reaches out.
    pub rim: f32,
    pub dark: f32,
    /// How much it looks like a drop of water.
    pub wet: f32,
    /// The floor below shows it, too.
    pub mirrored: bool,
    /// The line above the picture with its name.
    pub title: Option<Title<'a>>,
}

#[derive(Clone, Copy)]
pub struct Title<'a> {
    pub head: Head,
    /// Which one of these it is.
    pub names: &'a Names,
    pub at: usize,
}

/// What is drawn at one moment, from the back to the front.
#[derive(Clone, Copy, Default)]
pub struct View<'a> {
    pub below: &'a [Corner],
    pub cards: &'a [Card<'a>],
    pub above: &'a [Corner],
    /// See `dock_core::cards::unit`.
    pub unit: f32,
    pub scale: f32,
    /// The part of the screen it may be drawn on, if not all.
    pub clip: Option<Rect>,
    /// The cards fade away as one picture: what lies below another one does not shine through it.
    pub as_one: bool,
}

/// Where something lies above, so that nothing below it has to be drawn: a dozen maximised windows
/// that fly out of one place are as many screens full of pixels, and only one of them is seen.
struct Cover {
    size: (u32, u32),
    view: ID3D11DepthStencilView,
    lays: ID3D11DepthStencilState,
    reads: ID3D11DepthStencilState,
}

impl Cover {
    fn new(device: &Device, size: (u32, u32)) -> Result<Self> {
        let about = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_D16_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BindFlags: D3D11_BIND_DEPTH_STENCIL.0 as u32,
            ..Default::default()
        };
        let how = |write, than| D3D11_DEPTH_STENCIL_DESC {
            DepthEnable: true.into(),
            DepthWriteMask: write,
            DepthFunc: than,
            ..Default::default()
        };
        let lays = how(D3D11_DEPTH_WRITE_MASK_ALL, D3D11_COMPARISON_GREATER);
        let reads = how(D3D11_DEPTH_WRITE_MASK_ZERO, D3D11_COMPARISON_GREATER);
        let d3d = &device.d3d;
        // SAFETY: Every description and output is valid.
        unsafe {
            let texture: ID3D11Texture2D = made(|out| d3d.CreateTexture2D(&about, None, Some(out)))?;
            Ok(Self {
                size,
                view: made(|out| d3d.CreateDepthStencilView(&texture, None, Some(out)))?,
                lays: made(|out| d3d.CreateDepthStencilState(&lays, Some(out)))?,
                reads: made(|out| d3d.CreateDepthStencilState(&reads, Some(out)))?,
            })
        }
    }
}

/// What cards and all around them are drawn with.
struct Brush {
    device: Device,
    cards: Pen<CardNumbers>,
    scenery: Pen<SceneryNumbers>,
    corners: Option<(ID3D11Buffer, usize)>,
    /// Only once so much lies on top of each other that it pays.
    cover: Option<Cover>,
}

/// The inside of a window that shows cards, and what they are drawn with.
pub struct CardStage {
    brush: Brush,
    timer: Timer,
    surface: Surface,
    place: Rect,
    last: Option<Rect>,
    /// How long the graphics card takes, and for how many frames it was too long.
    takes: f32,
    slow: u32,
}

impl CardStage {
    /// `hwnd` lies at `place` on the screen.
    pub fn new(device: &Device, hwnd: HWND, place: Rect) -> Result<Self> {
        let size = (place.width().max(1) as u32, place.height().max(1) as u32);
        let mut stage = Self {
            brush: Brush::new(device)?,
            timer: Timer::new(device)?,
            // Below the pictures Windows itself draws in the window.
            surface: Surface::new(device, hwnd, false, 0, size)?,
            place,
            last: None,
            takes: 0.0,
            slow: 0,
        };
        if detail() < 1.0 {
            stage.surface.resize(stage.size())?;
        }
        Ok(stage)
    }

    /// How large the picture is, which Windows may draw larger.
    fn size(&self) -> (u32, u32) {
        let less = |long: i32| ((long.max(1) as f32 * detail()).round() as u32).max(1);
        (less(self.place.width()), less(self.place.height()))
    }

    /// Draws all of these and shows them. `beat`: the time there is for a frame. Returns how long the
    /// graphics card took for one a little earlier.
    pub fn show(&mut self, views: &[View], beat: Duration) -> Result<Option<f32>> {
        let areas =
            views.iter().flat_map(|view| view.cards.iter().filter_map(|card| area(card, view.unit, view.scale)));
        let areas = areas.filter(|area| area.intersects(self.place)).map(|area| area.within(self.place));
        let all = views.iter().any(|view| !view.below.is_empty() || !view.above.is_empty());
        let now = if all { Some(self.place) } else { areas.reduce(Rect::union) };
        let Some(changed) = replace(&mut self.last, now).into_iter().chain(now).reduce(Rect::union) else {
            return Ok(None);
        };
        let gpu_ms = self.timer.begin();
        if self.is_slow(gpu_ms, beat) {
            self.surface.resize(self.size())?;
        }
        let changed = if self.surface.is_new() { self.place } else { changed };
        self.brush.draw(&self.surface.target, self.surface.size, self.place, views);
        self.timer.end();
        let (w, h) = (self.surface.size.0 as i32, self.surface.size.1 as i32);
        let less = w as f32 / self.place.width().max(1) as f32;
        let [l, t, r, b] = [
            (changed.l - self.place.l) as f32 * less,
            (changed.t - self.place.t) as f32 * less,
            (changed.r - self.place.l) as f32 * less,
            (changed.b - self.place.t) as f32 * less,
        ];
        let whole = Rect { l: 0, t: 0, r: w, b: h };
        let changed = Rect { l: l.floor() as i32, t: t.floor() as i32, r: r.ceil() as i32, b: b.ceil() as i32 };
        self.surface.present(changed.within(whole))?;
        Ok(gpu_ms)
    }

    /// Whether the graphics card has had too much to do for a while. It gets less from now on.
    fn is_slow(&mut self, gpu_ms: Option<f32>, beat: Duration) -> bool {
        let Some(ms) = gpu_ms else { return false };
        self.takes += (ms - self.takes) * 0.15;
        self.slow = if self.takes > beat.as_secs_f32() * 1000.0 * BUSY { self.slow + 1 } else { 0 };
        let less = self.slow > FRAMES && detail() > FEWEST;
        if less {
            // As much as it can do, at once: each step on the way there would be more slow frames.
            let fits = (beat.as_secs_f32() * 1000.0 * BUSY * 0.9 / self.takes).sqrt().min(FEWER);
            DETAIL.store(((detail() * fits).max(FEWEST) * 1000.0) as u32, Relaxed);
            (self.slow, self.takes) = (0, 0.0);
        }
        less
    }
}

/// How large the cards are drawn, of their real size.
fn detail() -> f32 {
    DETAIL.load(Relaxed) as f32 / 1000.0
}

impl Brush {
    fn new(device: &Device) -> Result<Self> {
        let corner = code!("paint_corner");
        let mut scenery = Pen::new(device, corner, code!("paint"), Reads::Over)?;
        let element = |name, format, offset| D3D11_INPUT_ELEMENT_DESC {
            SemanticName: name,
            Format: format,
            AlignedByteOffset: offset,
            ..Default::default()
        };
        let elements = [
            element(s!("AT"), DXGI_FORMAT_R32G32_FLOAT, 0),
            element(s!("ACROSS"), DXGI_FORMAT_R32G32_FLOAT, 8),
            element(s!("FILL"), DXGI_FORMAT_R32_FLOAT, 16),
            element(s!("COLOUR"), DXGI_FORMAT_R32G32B32A32_FLOAT, 20),
        ];
        // SAFETY: The description and the output are valid.
        scenery.layout = Some(made(|out| unsafe { device.d3d.CreateInputLayout(&elements, corner, Some(out)) })?);
        Ok(Self {
            cards: Pen::new(device, code!("card_corner"), code!("card"), Reads::Laid)?,
            scenery,
            corners: None,
            cover: None,
            device: device.clone(),
        })
    }

    /// Puts all corners where the graphics card reads them.
    fn bring(&mut self, below: &[Corner], above: &[Corner]) -> Result<ID3D11Buffer> {
        let count = below.len() + above.len();
        let known = self.corners.take().filter(|(_, room)| *room >= count);
        let (buffer, room) = match known {
            Some(known) => known,
            None => {
                let room = count.next_power_of_two();
                let about = D3D11_BUFFER_DESC {
                    ByteWidth: (room * size_of::<Corner>()) as u32,
                    Usage: D3D11_USAGE_DYNAMIC,
                    BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
                    CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
                    ..Default::default()
                };
                // SAFETY: The description and the output are valid.
                (made(|out| unsafe { self.device.d3d.CreateBuffer(&about, None, Some(out)) })?, room)
            }
        };
        let ctx = &self.device.ctx;
        let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
        // SAFETY: The buffer has room for `count` corners, and is only written while mapped.
        unsafe {
            ctx.Map(&buffer, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            let to = mapped.pData.cast::<Corner>();
            std::ptr::copy_nonoverlapping(below.as_ptr(), to, below.len());
            std::ptr::copy_nonoverlapping(above.as_ptr(), to.add(below.len()), above.len());
            ctx.Unmap(&buffer, 0);
        }
        self.corners = Some((buffer.clone(), room));
        Ok(buffer)
    }

    /// `size`: of the target, which shows `place`.
    fn draw(&mut self, target: &ID3D11RenderTargetView, size: (u32, u32), place: Rect, views: &[View]) {
        // SAFETY: A live target of this device.
        unsafe { self.device.ctx.ClearRenderTargetView(target, &[0.0; 4]) };
        onto(&self.device, target);
        for view in views {
            self.draw_one(target, size, place, view);
        }
    }

    fn draw_one(&mut self, target: &ID3D11RenderTargetView, size: (u32, u32), place: Rect, view: &View) {
        let all = Rect { l: 0, t: 0, r: size.0 as i32, b: size.1 as i32 };
        let clip = view.clip.map_or(all, |clip| {
            let less = all.width() as f32 / place.width().max(1) as f32;
            let [l, t, r, b] = [clip.l - place.l, clip.t - place.t, clip.r - place.l, clip.b - place.t]
                .map(|at| (at as f32 * less).round() as i32);
            Rect { l, t, r, b }.within(all)
        });
        let count = view.below.len() + view.above.len();
        // Without its scenery it is still all there is to choose from.
        let corners = if count > 0 { self.bring(view.below, view.above).ok() } else { None };
        let piles = view.as_one || piles_up(view, place);
        if piles && self.cover.as_ref().is_none_or(|cover| cover.size != size) {
            // Without it all is drawn as ever.
            self.cover = Cover::new(&self.device, size).ok();
        }
        let paint = |from: usize, many: usize| {
            let Some(corners) = corners.as_ref().filter(|_| many > 0) else { return };
            self.scenery.set(&SceneryNumbers {
                origin: [place.l as f32, place.t as f32],
                pixel: [1.0 / place.width().max(1) as f32, 1.0 / place.height().max(1) as f32],
            });
            self.scenery.take(all, clip, &[]);
            let (stride, offset) = (size_of::<Corner>() as u32, 0);
            // SAFETY: The buffer holds that many corners.
            unsafe {
                let ctx = &self.device.ctx;
                ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
                ctx.IASetVertexBuffers(0, 1, Some(&Some(corners.clone())), Some(&stride), Some(&offset));
                ctx.Draw(many as u32, from as u32);
            }
        };
        paint(0, view.below.len());
        let seen = || view.cards.iter().enumerate().filter(|(_, card)| card.pose.alpha > 0.0);
        let (step, how) = (1.0 / (view.cards.len() + 1) as f32, (view.unit, view.scale));
        let covers = piles && self.lay(target, (all, clip), place, view, step);
        for (_, card) in seen().filter(|(_, card)| card.mirrored) {
            // What the floor shows lies below all cards.
            self.card(card, (1.0, step * 0.5), (all, clip), place, how);
        }
        for (at, card) in seen() {
            self.card(card, (0.0, step * (at as f32 + 1.5)), (all, clip), place, how);
        }
        if covers {
            // SAFETY: Live objects of this device.
            unsafe { self.device.ctx.OMSetDepthStencilState(None, 0) };
            onto(&self.device, target);
        }
        paint(view.below.len(), view.above.len());
    }

    /// Notes where a card lies that nothing is to shine through. Returns whether it did.
    fn lay(
        &self,
        target: &ID3D11RenderTargetView,
        (all, clip): (Rect, Rect),
        place: Rect,
        view: &View,
        step: f32,
    ) -> bool {
        let Some(cover) = &self.cover else { return false };
        let ctx = &self.device.ctx;
        // SAFETY: Live objects of this device, and a cover as large as the target.
        unsafe {
            ctx.ClearDepthStencilView(&cover.view, D3D11_CLEAR_DEPTH.0, 0.0, 0);
            ctx.OMSetRenderTargets(None, &cover.view);
            ctx.OMSetDepthStencilState(&cover.lays, 0);
        }
        for (at, card) in view.cards.iter().enumerate().filter(|(_, card)| is_solid(card, view.as_one)) {
            let (mut numbers, _) = numbers(card, (0.0, step * (at as f32 + 1.0)), all, place, (view.unit, view.scale));
            // As much of it as has neither an edge nor a round corner.
            numbers.around = -(numbers.corner * 0.3 + 2.0 * numbers.scale.max(1.0));
            if numbers.half.iter().any(|half| half + numbers.around <= 0.0) {
                continue;
            }
            self.cards.set(&numbers);
            self.cards.take(all, clip, &[]);
            // SAFETY: Everything it needs was just set. Nothing is painted.
            unsafe {
                ctx.PSSetShader(None, None);
                ctx.Draw(4, 0);
            }
        }
        // SAFETY: As above.
        unsafe {
            ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), &cover.view);
            ctx.OMSetDepthStencilState(&cover.reads, 0);
        }
        true
    }

    fn card(&self, card: &Card, how: (f32, f32), (all, clip): (Rect, Rect), place: Rect, by: (f32, f32)) {
        let (numbers, names) = numbers(card, how, all, place, by);
        let pictures = [card.picture.map(FlightPicture::view), names.map(|names| names.view.clone())];
        self.cards.set(&numbers);
        self.cards.draw(all, clip, &pictures, 4);
    }
}

/// Whether nothing shines through its middle.
fn is_solid(card: &Card, as_one: bool) -> bool {
    card.pose.alpha >= if as_one { f32::MIN_POSITIVE } else { 1.0 } && card.picture.is_some()
}

/// Whether there is much more to draw than anybody sees.
fn piles_up(view: &View, place: Rect) -> bool {
    let size = |at: Rect| at.width().max(0) as f32 * at.height().max(0) as f32;
    let solid = view.cards.iter().filter(|card| is_solid(card, false));
    let areas = solid.filter_map(|card| area(card, view.unit, view.scale)).filter(|area| area.intersects(place));
    areas.map(|area| size(area.within(place))).sum::<f32>() > PILE * size(place)
}

/// What the shader is told of a card, a mirrored one or the card itself, in this layer.
fn numbers<'a>(
    card: &Card<'a>,
    (mirror, layer): (f32, f32),
    all: Rect,
    place: Rect,
    (unit, scale): (f32, f32),
) -> (CardNumbers, Option<&'a Names>) {
    // Smaller, if the graphics card is a weak one.
    let less = all.width() as f32 / place.width().max(1) as f32;
    let was = card.pose;
    let pose = Pose {
        x: (was.x - place.l as f32) * less,
        y: (was.y - place.t as f32) * less,
        w: was.w * less,
        h: was.h * less,
        eye: was.eye.map(|by| by * less),
        ..was
    };
    let (scale, rim) = (scale * less, card.rim * less);
    let [across, down, away] = pose.matrix(unit * less).map(|[a, b, c]| [a, b, c, 0.0]);
    let (head, names) = card.title.map_or((Head::default(), None), |title| (title.head, Some(title.names)));
    let name = card.title.and_then(|title| title.names.all.get(title.at));
    let (name_at, long) = name.copied().unwrap_or_default();
    let numbers = CardNumbers {
        across,
        down,
        away,
        half: [pose.w / 2.0, pose.h / 2.0],
        pixel: [1.0 / all.width() as f32, 1.0 / all.height() as f32],
        corner: card.corner * less,
        rim,
        alpha: pose.alpha,
        dark: card.dark,
        scale,
        around: AROUND * scale + rim,
        there: if card.picture.is_some() { 1.0 } else { 0.0 },
        wet: card.wet,
        mirror,
        head: head.tall * less,
        start: head.start * less,
        end: head.end * less,
        name_at,
        name_size: names.map_or([1.0; 2], |names| [names.size.0, names.size.1]),
        name_tall: names.map_or(1.0, |names| names.tall),
        long,
        layer,
        unused: 0.0,
    };
    (numbers, names)
}

/// The part of the screen a card is drawn on, with its shadow.
fn area(card: &Card, unit: f32, scale: f32) -> Option<Rect> {
    let corners = card.pose.corners(unit, AROUND * scale + card.rim);
    // What the floor shows is as high again.
    let floor = corners.map(|[x, y]| [x, y + if card.mirrored { card.pose.h * 0.6 } else { 0.0 }]);
    let edges = corners.iter().chain(&floor).fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |[l, t, r, b], [x, y]| {
        [l.min(*x), t.min(*y), r.max(*x), b.max(*y)]
    });
    (card.pose.alpha > 0.0).then(|| Rect::around(edges, 1.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::{device, window};

    const SIZE: (u32, u32) = (400, 300);
    const PLACE: Rect = Rect { l: 0, t: 0, r: 400, b: 300 };

    /// Left half red, right half blue.
    fn picture(device: &Device) -> FlightPicture {
        let half = |x| if x % 200 < 100 { [0, 0, 200, 0] } else { [200, 0, 0, 0] };
        FlightPicture::new(device, (200, 120), &(0..200 * 120).flat_map(half).collect::<Vec<u8>>()).unwrap()
    }

    fn plain<'a>(pose: Pose, picture: Option<&'a FlightPicture>, rim: f32) -> Card<'a> {
        Card { pose, picture, corner: 8.0, rim, dark: 0.0, wet: 0.0, mirrored: false, title: None }
    }

    type At = Box<dyn Fn(u32, u32) -> [u8; 4]>;

    /// Drawn `less` large, and then looked at as if it were as large as ever.
    fn seen(less: f32, view: impl FnOnce(&FlightPicture) -> (Vec<Corner>, Vec<Card<'_>>, Vec<Corner>)) -> At {
        let device = device();
        let (picture, mut brush) = (picture(&device), Brush::new(&device).unwrap());
        let size = ((SIZE.0 as f32 * less) as u32, (SIZE.1 as f32 * less) as u32);
        let (below, cards, above) = view(&picture);
        let view = View { below: &below, cards: &cards, above: &above, unit: 0.5, scale: 1.0, ..View::default() };
        let all = crate::help::drawn(&device, size, |target| brush.draw(target, size, PLACE, &[view]));
        Box::new(move |x, y| {
            let (x, y) = ((x as f32 * less) as u32, (y as f32 * less) as u32);
            all[((y * size.0 + x) * 4) as usize..][..4].try_into().unwrap()
        })
    }

    fn drawn(poses: &[Pose], rim: f32, there: bool) -> At {
        seen(1.0, |picture| {
            let card = |pose: &Pose| plain(*pose, there.then_some(picture), rim);
            (Vec::new(), poses.iter().map(card).collect(), Vec::new())
        })
    }

    fn flat() -> Pose {
        Pose::flat(Rect { l: 100, t: 90, r: 300, b: 210 })
    }

    #[test]
    fn flat_it_is_the_window_itself() {
        let at = drawn(&[flat()], 0.0, true);
        for (x, blue) in [(110, 0), (190, 0), (210, 200), (290, 200)] {
            let [b, g, r, a] = at(x, 150);
            assert!(b.abs_diff(blue) < 4 && r.abs_diff(200 - blue) < 4 && g < 4 && a == 255, "{x} {:?}", [b, g, r, a]);
        }
        let [.., a] = at(200, 225);
        assert!((20..140).contains(&a), "its shadow {a}");
        assert_eq!(at(5, 5), [0; 4]);
    }

    #[test]
    fn the_chosen_one_lies_on_glass_and_covers_the_others() {
        let other = Pose { x: 260.0, ..flat() };
        let at = drawn(&[other, flat()], 10.0, true);
        assert!(at(290, 150)[0] > 190, "blue of the chosen one, not red of the other");
        let ([.., bare], [b, g, r, glass]) = (drawn(&[flat()], 0.0, true)(94, 150), at(94, 150));
        assert!(glass > bare && glass > 120 && b.max(g).max(r) > 60, "{bare} {:?}", [b, g, r, glass]);
    }

    #[test]
    fn a_tilted_card_is_drawn_where_a_click_finds_it() {
        let pose = Pose { tilted: 0.4, turned: 0.5, ..flat() };
        let at = drawn(&[pose], 0.0, true);
        for y in (0..300).step_by(7) {
            for x in (0..400).step_by(7) {
                let (x, y) = (x as f32, y as f32);
                // Not right at the edge, and not in a round corner.
                let near = |by: f32| Pose { w: pose.w + by, h: pose.h + by, ..pose }.is_at(0.5, (x + 0.5, y + 0.5));
                let [.., a] = at(x as u32, y as u32);
                assert!(!near(-14.0) || a == 255, "{x} {y} {a}");
                assert!(near(14.0) || a < 150, "{x} {y} {a}");
            }
        }
    }

    #[test]
    fn without_a_picture_it_is_a_pane_of_glass() {
        let [_, _, _, a] = drawn(&[flat()], 0.0, false)(200, 150);
        assert!((150..250).contains(&a), "{a}");
    }

    #[test]
    fn a_weak_graphics_card_draws_the_same_only_smaller() {
        let pose = Pose { tilted: 0.4, turned: 0.5, eye: [40.0, -20.0], ..flat() };
        let small = seen(0.5, |picture| (Vec::new(), vec![plain(pose, Some(picture), 0.0)], Vec::new()));
        let large = drawn(&[pose], 0.0, true);
        for (x, y) in [(150, 120), (250, 180), (200, 150), (20, 20), (380, 280)] {
            let (a, b) = (large(x, y), small(x, y));
            assert!(a.iter().zip(b).all(|(a, b)| a.abs_diff(b) < 25), "{x} {y} {a:?} {b:?}");
        }
    }

    #[test]
    fn the_floor_shows_a_card_upside_down() {
        let at = seen(1.0, |picture| {
            let pose = Pose { h: 100.0, y: 80.0, ..flat() };
            (Vec::new(), vec![Card { mirrored: true, ..plain(pose, Some(picture), 0.0) }], Vec::new())
        });
        let ([.., near], [.., far]) = (at(200, 146), at(200, 170));
        assert!(near > far + 15 && at(200, 200)[3] < near / 2, "{near} {far}");
        assert!(at(110, 146)[2] > at(110, 146)[0] && at(210, 146)[0] > at(210, 146)[2], "left stays left");
    }

    #[test]
    fn what_is_around_the_cards_lies_below_and_above_them() {
        let square = |l: f32, colour: [f32; 4], fill: f32| -> Vec<Corner> {
            let corner = |x: f32, y: f32| Corner {
                at: [l + x * 60.0, 120.0 + y * 60.0],
                across: [x * 2.0 - 1.0, y * 2.0 - 1.0],
                fill,
                colour,
            };
            [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)].map(|(x, y)| corner(x, y)).to_vec()
        };
        let green = [0.0, 1.0, 0.0, 1.0];
        let at = seen(1.0, |picture| {
            let mut below = square(70.0, green, 0.0);
            below.extend(square(320.0, green, 2.0));
            (below, vec![plain(flat(), Some(picture), 0.0)], square(170.0, [1.0, 1.0, 1.0, 0.5], 0.0))
        });
        assert!(at(75, 150)[1] > 200 && at(75, 150)[3] == 255);
        assert!(at(115, 150)[1] < 10, "the card covers what is below it");
        assert!(at(200, 150)[1].abs_diff(128) < 6, "{:?}", at(200, 150));
        assert!(at(350, 150)[1] > 250 && at(322, 122)[1] < 5, "a disc is round");
    }

    #[test]
    fn a_drop_is_brighter_than_a_card() {
        let of = |wet: f32| {
            seen(1.0, move |picture| (Vec::new(), vec![Card { wet, ..plain(flat(), Some(picture), 0.0) }], Vec::new()))
        };
        let (wet, dry) = (of(1.0), of(0.0));
        assert!(wet(140, 98)[1] > dry(140, 98)[1] + 40);
        assert!(wet(200, 160)[1].abs_diff(dry(200, 160)[1]) < 12, "one can still see what is in it");
    }

    #[test]
    fn several_of_them_stay_in_their_own_places() {
        let device = device();
        let (picture, mut brush) = (picture(&device), Brush::new(&device).unwrap());
        let card = [plain(flat(), Some(&picture), 0.0)];
        let of = |l, r| View {
            cards: &card,
            unit: 0.5,
            scale: 1.0,
            clip: Some(Rect { l, t: 100, r, b: 200 }),
            ..View::default()
        };
        let views = [of(100, 150), of(250, 300)];
        let all = crate::help::drawn(&device, SIZE, |target| brush.draw(target, SIZE, PLACE, &views));
        let there = |x: u32, y: u32| all[((y * SIZE.0 + x) * 4 + 3) as usize];
        assert_eq!([there(120, 150), there(280, 150)], [255; 2]);
        assert_eq!([there(200, 150), there(90, 150), there(120, 95), there(280, 205)], [0; 4]);
    }

    #[test]
    fn its_name_is_a_line_above_the_picture() {
        use crate::{Name, Sprites};
        let device = device();
        let (picture, mut brush) = (picture(&device), Brush::new(&device).unwrap());
        let mut sprites = Sprites::new(&device).unwrap();
        let names = ["", "Name", &"A very long title ".repeat(30)];
        let names = names.map(|title| Name { icon: None, title: title.into() });
        let names = Names::new(&device, &mut sprites, &names, 1.0).unwrap();
        let head = Head { tall: 30.0, start: -90.0, end: 60.0, cross: 80.0 };
        let mut draw = |at| {
            let title = Some(Title { head, names: &names, at });
            let card = [Card { title, ..plain(flat(), Some(&picture), 0.0) }];
            let view = View { cards: &card, unit: 0.5, scale: 1.0, ..View::default() };
            crate::help::drawn(&device, SIZE, |target| brush.draw(target, SIZE, PLACE, &[view]))
        };
        let at =
            |all: &[u8], x: u32, y: u32| -> [u8; 4] { all[((y * SIZE.0 + x) * 4) as usize..][..4].try_into().unwrap() };
        // Bright pixels between these columns of the line.
        let bright = |all: &[u8], from: u32, to: u32| {
            (from..to).flat_map(|x| (92..118).map(move |y| (x, y))).filter(|(x, y)| at(all, *x, *y)[1] > 140).count()
        };
        let (none, short, long) = (draw(0), draw(1), draw(2));
        assert_eq!(bright(&none, 105, 295), 0);
        assert!(bright(&short, 108, 150) > 20 && bright(&short, 160, 295) == 0);
        assert!(bright(&long, 160, 230) > 20 && bright(&long, 262, 295) == 0, "it ends before the button");
        for all in [&none, &short] {
            // Red and blue all the way down from there, and nothing of that in the line.
            assert!(at(all, 150, 124)[2] > 190 && at(all, 250, 205)[0] > 190, "{:?}", at(all, 150, 124));
            assert!(at(all, 200, 100)[..3].iter().all(|part| *part < 110));
        }
    }

    /// What lies below is left out, and nobody sees a difference.
    #[test]
    fn a_pile_looks_the_same_as_its_cards_one_by_one() {
        let device = device();
        let (picture, mut brush) = (picture(&device), Brush::new(&device).unwrap());
        let cards = [0, 1, 2, 3, 4, 5, 6].map(|n| {
            let by = n as f32;
            let at = Rect { l: 10 * n, t: 5 * n, r: 330 + 11 * n, b: 250 + 7 * n };
            let pose = Pose { turned: 0.08 * by, tilted: 0.05 * by, tipped: 0.03 * by, ..Pose::flat(at) };
            let pose = Pose { alpha: if n == 5 { 0.6 } else { 1.0 }, ..pose };
            let mut card = plain(pose, (n != 3).then_some(&picture), by * 3.0);
            (card.wet, card.mirrored) = (if n == 2 { 1.0 } else { 0.0 }, n < 2);
            card
        });
        let view = |cards| View { cards, unit: 0.5, scale: 1.0, ..View::default() };
        let mut draw = |views: &[View]| {
            brush.cover = None;
            let all = crate::help::drawn(&device, SIZE, |target| brush.draw(target, SIZE, PLACE, views));
            (all, brush.cover.is_some())
        };
        // Those the floor shows come first.
        let still = cards.map(|card| Card { mirrored: false, ..card });
        for some in [&still[..], &cards[1..]] {
            let (alone, none) = draw(&some.iter().map(|card| view(std::slice::from_ref(card))).collect::<Vec<_>>());
            let (pile, some) = draw(&[view(some)]);
            assert!(!none && some);
            let worst = alone.iter().zip(&pile).map(|(a, b)| a.abs_diff(*b)).max();
            assert!(worst <= Some(1), "{worst:?}");
        }
    }

    #[test]
    fn fading_as_one_only_the_upper_card_is_seen() {
        let device = device();
        let (picture, mut brush) = (picture(&device), Brush::new(&device).unwrap());
        let faint = plain(Pose { alpha: 0.5, ..flat() }, Some(&picture), 0.0);
        let mut at = |as_one| {
            let view = View { cards: &[faint; 5], unit: 0.5, scale: 1.0, as_one, ..View::default() };
            let all = crate::help::drawn(&device, SIZE, |target| brush.draw(target, SIZE, PLACE, &[view]));
            all[((150 * SIZE.0 + 150) * 4 + 3) as usize]
        };
        assert!(at(true).abs_diff(128) < 3 && at(false) > 240);
    }

    /// On a real window, as Windows is the one that refuses.
    #[test]
    fn no_moment_is_refused() {
        let device = device();
        let (mut stage, picture) = (CardStage::new(&device, window(SIZE), PLACE).unwrap(), picture(&device));
        let dot = |at| Corner { at, across: [0.0; 2], fill: 0.0, colour: [1.0; 4] };
        let below = [dot([0.0, 0.0]), dot([400.0, 0.0]), dot([0.0, 300.0])];
        let beat = Duration::from_millis(6);
        for step in 0..60 {
            let pose = Pose { x: step as f32 * 20.0 - 300.0, tilted: step as f32 * 0.1, ..flat() };
            let card = Card { dark: 0.2, mirrored: step > 30, ..plain(pose, Some(&picture), 4.0) };
            let below = if step % 20 < 10 { &below[..] } else { &[] };
            stage.show(&[View { below, cards: &[card], unit: 0.5, scale: 1.0, ..View::default() }], beat).unwrap();
        }
        stage.show(&[View { unit: 0.5, scale: 1.0, ..View::default() }], beat).unwrap();
        stage.show(&[View { unit: 0.5, scale: 1.0, ..View::default() }], beat).unwrap();
        // It is drawn smaller once it was too much for a while, and only so much smaller.
        let mut less = |ms| {
            DETAIL.store(1000, Relaxed);
            let times = (0..FRAMES * 20).filter(|_| stage.is_slow(Some(ms), beat)).count();
            (times.min(1), detail())
        };
        assert_eq!([less(3.0), less(50.0)], [(0, 1.0), (1, FEWEST)]);
        // Half the pixels are enough for a card that takes twice as long as it may.
        let at_once = |stage: &mut CardStage| {
            DETAIL.store(1000, Relaxed);
            (stage.takes, stage.slow) = (7.2, FRAMES);
            assert!(stage.is_slow(Some(7.2), beat));
            detail()
        };
        assert!((at_once(&mut stage) - 0.67).abs() < 0.01);
        DETAIL.store((FEWEST * 1000.0) as u32, Relaxed);
        let card = plain(flat(), Some(&picture), 0.0);
        stage.surface.resize(stage.size()).unwrap();
        stage.show(&[View { cards: &[card], unit: 0.5, scale: 1.0, ..View::default() }], beat).unwrap();
        assert_eq!(stage.surface.size, (200, 150));
        DETAIL.store(1000, Relaxed);
    }
}
