//! The glass, drawn into one window. See `glass.hlsl` for the look.

use dock_core::{
    dirty::Dirty,
    geometry::Rect,
    options::{Skin, Slider},
    stain::Stain,
};
use dock_system::gpu::{Backdrop, Device, Levels, native};
use windows::{
    Win32::{Foundation::HWND, Graphics::Direct3D11::*},
    core::Result,
};

use crate::{
    sprites::{Quad, Sprites, reach},
    surface::{Pen, Reads, Surface, code, onto},
    timer::Timer,
};

/// How far the window goes past the bar on every side, to hold its shadow, at 96 dpi.
pub const MARGIN: f32 = 40.0;
/// The drop's edge keeps this far from the bar's: with the same middle, its corners are as
/// much smaller.
const INSET: f32 = 7.0;
/// The bar and the bubble run into each other when they are this near.
pub const MELT: f32 = 24.0;
/// The blur's radius without frost and with all of it.
const CLEAR: f32 = 1.5;
const FROSTED: f32 = 34.0;
/// Spread of the mockup's 18-point blur, as a share of its radius.
const SIGMA: f32 = 0.43;

/// How far outside the bar the glass of this skin looks, at 96 dpi: the pull of the rim
/// plus the blur.
pub fn reach_of(skin: &Skin) -> f32 {
    26.0 + 46.0 * skin[Slider::Bend]
}

/// Far right of everything.
pub const UNCUT: f32 = 1e6;

/// One frame, in screen pixels measured from the window's corner.
#[derive(Clone, Copy, Debug)]
pub struct GlassParams {
    /// Left, top, right, bottom.
    pub bar: [f32; 4],
    /// Where there is no glass between two pieces of the bar: the left and right edges of both
    /// gaps. `UNCUT` if it is one piece.
    pub cuts: [f32; 4],
    /// The drop of glass under the pointer.
    pub drop: [f32; 4],
    pub drop_alpha: f32,
    /// The bubble that flows out of the bar, and the radius of its corners.
    pub bubble: Option<([f32; 4], f32)>,
    /// How near they run into each other, at 96 dpi: `MELT`, or more than 0.
    pub melt: f32,
    /// 1 at 96 dpi.
    pub scale: f32,
    pub skin: Skin,
    /// The colour of all of the glass, which may be on its way to another.
    pub stain: Stain,
}

/// `cbuffer Glass` in the shader.
#[repr(C)]
#[derive(Clone, Copy)]
pub(crate) struct GlassNumbers {
    bar: [f32; 4],
    drop: [f32; 4],
    region: [f32; 4],
    drop_alpha: f32,
    bar_radius: f32,
    drop_radius: f32,
    scale: f32,
    bubble: [f32; 4],
    bubble_radius: f32,
    melt: f32,
    shadow: f32,
    rim: f32,
    tint: [f32; 3],
    depth: f32,
    bend: f32,
    unused: [f32; 3],
    stain: Stain,
    cuts: [f32; 4],
}

impl GlassNumbers {
    /// `region` is the part of the screen there is a picture of.
    pub(crate) fn new(p: &GlassParams, region: Rect, window: Rect) -> Self {
        let (w, h) = (region.width() as f32, region.height() as f32);
        let (bubble, bubble_radius) = p.bubble.unwrap_or_default();
        Self {
            bar: p.bar,
            drop: p.drop,
            region: [(region.l - window.l) as f32, (region.t - window.t) as f32, 1.0 / w, 1.0 / h],
            drop_alpha: p.drop_alpha,
            bar_radius: p.skin[Slider::Radius] * p.scale,
            drop_radius: (p.skin[Slider::Radius] - INSET).max(4.0) * p.scale,
            scale: p.scale,
            bubble,
            bubble_radius,
            melt: if p.bubble.is_some() { p.melt * p.scale } else { 0.0 },
            shadow: p.skin[Slider::Shadow],
            rim: p.skin[Slider::Rim],
            tint: p.skin.tint.glass(),
            depth: p.skin[Slider::Depth],
            bend: p.skin[Slider::Bend],
            unused: [0.0; 3],
            stain: p.stain,
            cuts: p.cuts,
        }
    }
}

const TAPS: usize = 12;

/// `cbuffer Blur` in the shader.
#[repr(C)]
#[derive(Clone, Copy)]
struct BlurNumbers {
    step_uv: [f32; 2],
    total: f32,
    reads: i32,
    taps: [[f32; 4]; TAPS],
}

impl BlurNumbers {
    /// A soft blur, `sigma` texels wide. Each read takes two texels at once: it is made at
    /// the point between them, weighted by both.
    fn new(step_uv: [f32; 2], sigma: f32) -> Self {
        let bell = |i: f32| (-0.5 * i * i / (sigma * sigma)).exp();
        let reads = ((sigma * 3.0).ceil() as usize).min(2 * TAPS).div_ceil(2);
        let (mut taps, mut sum) = ([[0.0; 4]; TAPS], 1.0);
        for (n, tap) in taps.iter_mut().take(reads).enumerate() {
            let i = (2 * n + 1) as f32;
            let (a, b) = (bell(i), bell(i + 1.0));
            *tap = [i + b / (a + b), a + b, 0.0, 0.0];
            sum += 2.0 * (a + b);
        }
        Self { step_uv, total: 1.0 / sum, reads: reads as i32, taps }
    }
}

/// A texture that is drawn to and then read.
pub(crate) struct Layer {
    target: ID3D11RenderTargetView,
    pub(crate) view: ID3D11ShaderResourceView,
}

/// The softened picture, half as large as the screen part it shows.
pub(crate) struct Soft {
    small: Layer,
    across: Layer,
    pub(crate) bar: Layer,
    /// Finer, for the drop. There is none before one shows.
    drop: Option<Layer>,
    /// The blur `drop` still waits for.
    drop_due: Option<f32>,
    rect: Rect,
    size: (u32, u32),
}

/// What is known about the frames so far, only while measuring.
#[derive(Clone, Copy, Debug, Default)]
pub struct Drawn {
    /// How long the graphics card took for a frame a little earlier.
    pub gpu_ms: Option<f32>,
    /// The number of the frame on the screen, and of the beat it came with.
    pub shown: Option<(u32, u32)>,
}

pub struct Glass {
    device: Device,
    pub(crate) surface: Surface,
    copy: Pen<BlurNumbers>,
    blur: Pen<BlurNumbers>,
    pub(crate) glass: Pen<GlassNumbers>,
    pub(crate) soft: Option<Soft>,
    dirty: Dirty,
    /// What the last frame showed.
    last: Option<GlassParams>,
    /// There is a new picture since, behind the glass or on it.
    fresh: bool,
    /// What stood on the glass then.
    stood: Vec<Quad>,
    timer: Option<Timer>,
}

impl Glass {
    /// `at`: how far right of the window's left edge and below its top the picture begins.
    pub fn new(device: &Device, hwnd: HWND, at: (i32, i32), size: (u32, u32)) -> Result<Self> {
        Ok(Self {
            surface: Surface::new(device, hwnd, true, at, size)?,
            copy: Pen::new(device, code!("cover"), code!("copy"), Reads::Mirrored)?,
            blur: Pen::new(device, code!("cover"), code!("blur"), Reads::Mirrored)?,
            glass: Pen::new(device, code!("cover"), code!("glass"), Reads::Mirrored)?,
            soft: None,
            dirty: Dirty::default(),
            last: None,
            fresh: true,
            stood: Vec::new(),
            timer: None,
            device: device.clone(),
        })
    }

    /// Times every frame from now on.
    pub fn measure(&mut self) -> Result<()> {
        self.timer = Some(Timer::new(&self.device)?);
        Ok(())
    }

    /// Draws into a part of the window that begins there and has this size from now on.
    pub fn place(&mut self, at: (i32, i32), size: (u32, u32)) -> Result<()> {
        self.surface.place(at, size)?;
        (self.dirty, self.last) = (Dirty::default(), None);
        Ok(())
    }

    /// Some picture changed: the next frame draws everything again.
    pub fn forget(&mut self) {
        self.fresh = true;
    }

    /// Whether there is a picture behind the glass, so that `draw` shows something.
    pub fn prepared(&self) -> bool {
        self.soft.is_some()
    }

    /// Softens a new picture behind the glass. Needed only when the picture, `frost` (0 to
    /// 1) or `scale` changed; `draw` uses the result every frame.
    pub fn prepare(&mut self, backdrop: &Backdrop, frost: f32, scale: f32) -> Result<()> {
        let rect = backdrop.rect;
        let size = ((rect.width() as u32).div_ceil(2), (rect.height() as u32).div_ceil(2));
        let mut soft = match self.soft.take().filter(|soft| soft.size == size) {
            Some(soft) => soft,
            None => {
                let (small, across, bar) = (self.layer(size)?, self.layer(size)?, self.layer(size)?);
                Soft { small, across, bar, drop: None, drop_due: None, rect, size }
            }
        };
        soft.rect = rect;
        self.pass(&self.copy, &backdrop.srv, &soft.small, size);
        self.soft = Some(soft);
        self.frost(frost, scale);
        Ok(())
    }

    fn layer(&self, size: (u32, u32)) -> Result<Layer> {
        let tex = self.device.texture(size, Levels::Empty(1), true)?;
        Ok(Layer { target: self.device.target(&tex)?, view: self.device.view(&tex)? })
    }

    /// Softens the picture behind the glass anew. Does nothing before the first `prepare`.
    pub fn frost(&mut self, frost: f32, scale: f32) {
        self.fresh = true;
        // In texels of the half-size picture.
        let sigma = (CLEAR + (FROSTED - CLEAR) * frost.clamp(0.0, 1.0)) * scale * SIGMA / 2.0;
        if let Some(mut soft) = self.soft.take() {
            soft.drop_due = Some(sigma / 2.0);
            self.soften(&soft, &soft.bar, sigma);
            self.soft = Some(soft);
        }
    }

    /// Blurs the small picture into `out`.
    fn soften(&self, soft: &Soft, out: &Layer, sigma: f32) {
        let (across, down) = ([1.0 / soft.size.0 as f32, 0.0], [0.0, 1.0 / soft.size.1 as f32]);
        for (from, to, step) in [(&soft.small, &soft.across, across), (&soft.across, out, down)] {
            self.blur.set(&BlurNumbers::new(step, sigma.max(0.4)));
            self.pass(&self.blur, &from.view, to, soft.size);
        }
    }

    /// One shader over a whole layer.
    fn pass(&self, pen: &Pen<BlurNumbers>, from: &ID3D11ShaderResourceView, to: &Layer, size: (u32, u32)) {
        onto(&self.device, &to.target);
        let all = whole(size);
        pen.draw(all, all, &[Some(from.clone())], 3);
    }

    /// Draws one frame and shows it. `window` is where the window lies on the screen. Does
    /// nothing before the first `prepare`. Only what changed is drawn, and only that is put
    /// together anew by Windows, which costs it more than the drawing costs here.
    pub fn draw(&mut self, window: Rect, p: &GlassParams, sprites: &mut Sprites, quads: &[Quad]) -> Result<Drawn> {
        let Some(mut soft) = self.soft.take() else { return Ok(Drawn::default()) };
        let drawn = self.draw_over(&mut soft, window, p, sprites, quads);
        self.soft = Some(soft);
        drawn
    }

    fn draw_over(
        &mut self,
        soft: &mut Soft,
        window: Rect,
        p: &GlassParams,
        sprites: &mut Sprites,
        quads: &[Quad],
    ) -> Result<Drawn> {
        let last = self.last.as_ref().map(|last| (last, &self.stood[..]));
        let changed = changed(last, std::mem::take(&mut self.fresh), (p, quads));
        self.last = Some(*p);
        self.stood.clear();
        self.stood.extend_from_slice(quads);
        let Some(areas) = self.dirty.next(changed, whole(self.surface.size)) else { return Ok(Drawn::default()) };
        let gpu_ms = self.timer.as_mut().and_then(Timer::begin);
        if p.drop_alpha > 0.0
            && let Some(sigma) = soft.drop_due.take()
        {
            let drop = soft.drop.take().map_or_else(|| self.layer(soft.size), Ok)?;
            self.soften(soft, &drop, sigma);
            soft.drop = Some(drop);
        }
        self.glass.set(&GlassNumbers::new(p, soft.rect, window));
        onto(&self.device, &self.surface.target);
        let parts = glass_parts(p, areas.draw);
        // Glass covers whatever was there.
        if !parts.contains(&Some(areas.draw)) {
            // SAFETY: A live target of this device.
            unsafe { self.device.ctx.ClearView(&self.surface.target, &[0.0; 4], Some(&[native(areas.draw)])) };
        }
        let pictures = [&soft.bar, soft.drop.as_ref().unwrap_or(&soft.bar)].map(|layer| Some(layer.view.clone()));
        for part in parts.into_iter().flatten() {
            self.glass.draw(part, part, &pictures, 3);
        }
        sprites.draw(self.surface.size, areas.draw, quads, p.scale)?;
        if let Some(timer) = &mut self.timer {
            timer.end();
        }
        self.surface.present(areas.changed)?;
        Ok(Drawn { gpu_ms, shown: self.timer.as_ref().and_then(|_| self.surface.shown()) })
    }
}

fn whole((w, h): (u32, u32)) -> Rect {
    Rect { l: 0, t: 0, r: w as i32, b: h as i32 }
}

/// The parts of `area` that hold glass or its shadow: one around the bar and, above it, one
/// around the bubble. A box around both would be mostly empty.
pub(crate) fn glass_parts(p: &GlassParams, area: Rect) -> [Option<Rect>; 2] {
    let around = |edges| Rect::around(edges, MARGIN * p.scale);
    let mut bar = around(p.bar);
    let bubble = p.bubble.map(|(rect, _)| around(rect)).map(|bubble| {
        if bubble.b > bar.t {
            (bar.l, bar.r) = (bar.l.min(bubble.l), bar.r.max(bubble.r));
        }
        Rect { b: bubble.b.min(bar.t), ..bubble }
    });
    [Some(bar), bubble].map(|part| part.filter(|r| r.t < r.b && r.intersects(area)).map(|r| r.within(area)))
}

/// The part of the window that looks different from the last frame. `fresh`: what shows
/// through the glass or stands on it has a new picture.
fn changed(last: Option<(&GlassParams, &[Quad])>, fresh: bool, (now, quads): (&GlassParams, &[Quad])) -> Rect {
    let scale = now.scale;
    let bar = Rect::around(now.bar, 1.0);
    let mut sum: Option<Rect> = None;
    let mut add = |r: Rect| {
        if r.l < r.r && r.t < r.b {
            sum = Some(sum.map_or(r, |sum| sum.union(r)));
        }
    };
    if fresh || last.is_none() {
        // A new picture shows through everything.
        add(bar);
        now.bubble.iter().for_each(|(rect, _)| add(Rect::around(*rect, 1.0)));
        quads.iter().for_each(|quad| add(reach(quad, scale)));
    }
    if let Some((last, stood)) = last {
        let restyled = last.skin != now.skin || last.stain != now.stain;
        let both = [last, now];
        // Bar and bubble with their shadows, and with the neck between them.
        if last.bar != now.bar || restyled {
            both.iter().for_each(|p| add(Rect::around(p.bar, MARGIN * scale)));
        }
        if last.bubble != now.bubble || restyled {
            both.iter().filter_map(|p| p.bubble).for_each(|(rect, _)| add(Rect::around(rect, MARGIN * scale)));
        }
        if (last.drop, last.drop_alpha) != (now.drop, now.drop_alpha) {
            let seen = both.iter().filter(|p| p.drop_alpha > 0.0);
            seen.for_each(|p| add(Rect::around(p.drop, 2.0 * scale).within(bar)));
        }
        for i in 0..stood.len().max(quads.len()) {
            let (old, new) = (stood.get(i), quads.get(i));
            if old != new {
                old.into_iter().chain(new).for_each(|quad| add(reach(quad, scale)));
            }
        }
    }
    sum.unwrap_or(bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        help::{device, seen, window},
        sprites::Look,
    };
    use dock_core::{
        dirty::BUFFERS,
        options::{Options, Paint, Tint},
    };
    use windows::{Win32::Graphics::Dxgi::IDXGIDevice, core::Interface};

    /// The usual look but for this.
    fn skin(slider: Slider, value: f32) -> Skin {
        let mut options = Options::default();
        options.set(slider, value);
        options.skin
    }

    const BAR: Rect = Rect { l: 99, t: 99, r: 501, b: 161 };

    fn params() -> GlassParams {
        GlassParams {
            bar: [100.0, 100.0, 500.0, 160.0],
            cuts: [UNCUT; 4],
            drop: [0.0; 4],
            drop_alpha: 0.0,
            bubble: None,
            melt: MELT,
            scale: 1.0,
            skin: Skin::default(),
            stain: [0.0; 4],
        }
    }

    fn block(l: f32, t: f32) -> Quad {
        let look = Look::Block { radius: 0.0, colour: [1.0; 4] };
        Quad { rect: [l, t, l + 30.0, t + 30.0], clip: None, alpha: 1.0, look }
    }

    #[test]
    fn changed_covers_every_sprite_that_moved() {
        let p = params();
        let (a, b) = ([block(120.0, 110.0), block(300.0, 110.0)], [block(120.0, 80.0), block(300.0, 110.0)]);
        // Where it was and where it is, even above the bar; not the one that stayed.
        assert_eq!(changed(Some((&p, &a)), false, (&p, &b)), Rect { l: 119, t: 79, r: 151, b: 141 });
        assert_eq!(changed(Some((&p, &a)), false, (&p, &a[..1])), Rect { l: 299, t: 109, r: 331, b: 141 });
    }

    #[test]
    fn a_new_picture_changes_the_bar_and_what_stands_on_it() {
        assert_eq!(changed(None, true, (&params(), &[])), BAR);
        assert_eq!(changed(None, true, (&params(), &[block(120.0, 80.0)])).t, 79);
    }

    #[test]
    fn what_moves_while_the_picture_changes_leaves_nothing_behind() {
        let p = params();
        let (up, down) = ([block(120.0, 60.0)], [block(120.0, 110.0)]);
        // The icon stood above the bar.
        assert_eq!(changed(Some((&p, &up)), true, (&p, &down)), Rect { t: 59, ..BAR });
        let mut wide = params();
        wide.bar[2] = 560.0;
        assert_eq!(changed(Some((&wide, &[])), true, (&p, &[])), Rect { l: 60, t: 60, r: 600, b: 200 });
    }

    #[test]
    fn another_skin_changes_all_of_it_and_its_shadow() {
        let (p, mut q) = (params(), params());
        q.skin = skin(Slider::Shadow, 0.5);
        assert_eq!(changed(Some((&p, &[])), false, (&q, &[])), Rect { l: 60, t: 60, r: 540, b: 200 });
        (q, q.bubble) = (p, Some(([200.0, -100.0, 300.0, 90.0], 20.0)));
        let mut r = q;
        r.skin.tint = Paint::Known(Tint::Wine);
        assert_eq!(changed(Some((&q, &[])), false, (&r, &[])), Rect { l: 60, t: -140, r: 540, b: 200 });
    }

    #[test]
    fn a_wider_bar_takes_its_shadow_along() {
        let (a, mut b) = (params(), params());
        b.bar[2] = 510.0;
        assert_eq!(changed(Some((&a, &[])), false, (&b, &[])), Rect { l: 60, t: 60, r: 550, b: 200 });
    }

    #[test]
    fn a_bubble_is_drawn_where_it_was_and_where_it_is() {
        let (a, mut b) = (params(), params());
        b.bubble = Some(([200.0, -100.0, 300.0, 90.0], 20.0));
        let around = Rect { l: 160, t: -140, r: 340, b: 130 };
        assert_eq!(changed(Some((&a, &[])), false, (&b, &[])), around);
        assert_eq!(changed(Some((&b, &[])), false, (&a, &[])), around);
        // It covers part of the bar with its shadow only while it moves.
        assert_eq!(changed(Some((&b, &[])), false, (&b, &[block(210.0, 0.0)])), Rect { l: 209, t: -1, r: 241, b: 31 });
        assert_eq!(changed(None, true, (&b, &[])).t, -101);
    }

    #[test]
    fn only_what_holds_glass_is_drawn() {
        let mut p = params();
        let all = Rect { l: 0, t: -400, r: 1920, b: 200 };
        assert_eq!(glass_parts(&p, all), [Some(Rect { l: 60, t: 60, r: 540, b: 200 }), None]);
        p.bubble = Some(([200.0, -300.0, 300.0, 80.0], 20.0));
        let (bar, bubble) = (Rect { l: 60, t: 60, r: 540, b: 200 }, Rect { l: 160, t: -340, r: 340, b: 60 });
        assert_eq!(glass_parts(&p, all), [Some(bar), Some(bubble)]);
        // A bubble that reaches past the end of the bar has its shadow beside it too.
        p.bubble = Some(([450.0, -300.0, 700.0, 80.0], 20.0));
        assert_eq!(glass_parts(&p, all)[0], Some(Rect { r: 740, ..bar }));
        // One that hangs high above leaves the bar alone.
        p.bubble = Some(([450.0, -300.0, 700.0, 10.0], 20.0));
        assert_eq!(glass_parts(&p, all), [Some(bar), Some(Rect { l: 410, t: -340, r: 740, b: 50 })]);
        assert_eq!(glass_parts(&p, Rect { l: 0, t: 100, r: 50, b: 120 }), [None, None]);
    }

    #[test]
    fn a_hidden_quad_changes_nothing() {
        let (p, mut q) = (params(), block(120.0, 110.0));
        q.clip = Some([0.0, 0.0, 50.0, 50.0]);
        assert_eq!(changed(Some((&p, &[])), false, (&p, &[q, block(300.0, 110.0)])).l, 299);
    }

    const SIZE: (u32, u32) = (640, 360);

    /// A window nobody sees, with glass in it over a picture full of colours and edges.
    struct Stage {
        device: Device,
        glass: Glass,
        sprites: Sprites,
        backdrop: Backdrop,
    }

    impl Stage {
        fn new() -> Self {
            Self::on(device(), 1)
        }

        /// `times` as large as usual.
        fn on(device: Device, times: u32) -> Self {
            let (w, h) = (SIZE.0 * times, SIZE.1 * times);
            let mut glass = Glass::new(&device, window((w, h)), (0, 0), (w, h)).unwrap();
            let colours = (0..w * h).flat_map(|n| {
                let (x, y) = (n % w, n / w);
                let stripe = if (x / 24 + y / 24) % 2 == 0 { 60 } else { 0 };
                let side = (x * 195 / w) as u8;
                [side + stripe, (y * 195 / h) as u8 + stripe, 195 - side + stripe, 255]
            });
            let backdrop = Backdrop::new(&device, whole((w, h)), &colours.collect::<Vec<u8>>()).unwrap();
            glass.prepare(&backdrop, 0.22, times as f32).unwrap();
            Self { sprites: Sprites::new(&device).unwrap(), device, glass, backdrop }
        }

        /// What is on the glass once every buffer holds this frame.
        fn drawn(&mut self, p: &GlassParams) -> Vec<u8> {
            for _ in 0..BUFFERS {
                self.glass.forget();
                self.glass.dirty = Dirty::default();
                self.glass.draw(whole(SIZE), p, &mut self.sprites, &[]).unwrap();
            }
            // SAFETY: Buffer 0 always exists.
            seen(&self.device, &unsafe { self.glass.surface.chain.GetBuffer(0).unwrap() })
        }
    }

    fn everything() -> GlassParams {
        crate::help::everything(1.0, Skin::default())
    }

    #[test]
    fn every_part_of_the_skin_shows() {
        let mut stage = Stage::new();
        let usual = stage.drawn(&everything());
        let mut with = |skin| stage.drawn(&GlassParams { skin, ..everything() });
        let at = |p: &[u8], x: usize, y: usize| -> [i32; 4] {
            std::array::from_fn(|i| i32::from(p[(y * SIZE.0 as usize + x) * 4 + i]))
        };
        let light = |p: &[u8], x, y| at(p, x, y)[..3].iter().sum::<i32>();
        // In the shadow below the bar, on its upper rim, in its middle, near its side.
        let (below, rim, middle, side) = ((320, 336), (120, 271), (400, 300), (84, 300));
        let alpha = |p: &[u8]| at(p, below.0, below.1)[3];
        assert!(alpha(&usual) > 40);
        assert_eq!(alpha(&with(skin(Slider::Shadow, 0.0))), 0);
        assert!(alpha(&with(skin(Slider::Shadow, 2.0))) > alpha(&usual) + 30);
        assert!(light(&with(skin(Slider::Rim, 0.0)), rim.0, rim.1) < light(&usual, rim.0, rim.1) - 40);
        assert!(light(&with(skin(Slider::Rim, 2.0)), rim.0, rim.1) > light(&usual, rim.0, rim.1) + 40);
        assert!(light(&with(skin(Slider::Depth, 0.9)), middle.0, middle.1) < light(&usual, middle.0, middle.1) - 60);
        assert!(light(&with(skin(Slider::Depth, 0.2)), middle.0, middle.1) > light(&usual, middle.0, middle.1) + 60);
        assert_ne!(at(&with(skin(Slider::Bend, 0.0)), side.0, side.1), at(&usual, side.0, side.1));
        let mut wine = Skin::default();
        wine.tint = Paint::Known(Tint::Wine);
        let red = with(wine);
        assert!(at(&red, middle.0, middle.1)[2] > at(&usual, middle.0, middle.1)[2] + 5);
        // A colour for all of it goes through the bar and the bubble alike, and leaves the rim.
        let stained = stage.drawn(&GlassParams { stain: [0.6, 0.05, 0.1, 0.6], ..everything() });
        for (x, y) in [middle, (340, 150)] {
            let ([b, _, r, _], [b0, _, r0, _]) = (at(&stained, x, y), at(&usual, x, y));
            assert!(r - b > r0 - b0 + 40, "{r} {b}, and {r0} {b0} without");
        }
        assert_eq!(alpha(&stained), alpha(&usual));
        let mut with = |skin| stage.drawn(&GlassParams { skin, ..everything() });
        // A corner that is almost square covers what a round one leaves free.
        assert_eq!(at(&with(skin(Slider::Radius, 4.0)), 83, 273)[3], 255);
        assert!(at(&with(skin(Slider::Radius, 30.0)), 83, 273)[3] < 200);
        assert!(!usual.is_empty());
    }

    /// Whoever made the card: here those of the computer and the one Microsoft measures them by.
    #[test]
    fn every_card_draws_the_same() {
        crate::help::com();
        let mut usual: Option<Vec<u8>> = None;
        for device in Device::each(Default::default()) {
            let seen = Stage::on(device, 1).drawn(&everything());
            let usual = usual.get_or_insert_with(|| seen.clone());
            let apart: Vec<u8> = usual.iter().zip(&seen).map(|(a, b)| a.abs_diff(*b)).collect();
            let far = apart.iter().filter(|apart| **apart > 3).count();
            println!("at most {} apart, {far} of {} by more than 3", apart.iter().max().unwrap(), apart.len());
            assert!(far * 1000 < apart.len(), "{far}");
        }
    }

    #[test]
    #[ignore = "measures the cards of this computer"]
    fn what_a_frame_costs_on_every_card() {
        crate::help::com();
        for device in Device::each(Default::default()) {
            // SAFETY: Plain queries on live objects.
            let about = unsafe { device.d3d.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetDesc().unwrap() };
            for times in [1, 2, 3] {
                let mut stage = Stage::on(device.clone(), times);
                stage.glass.measure().unwrap();
                let (size, mut frames, mut pictures) = (stage.glass.surface.size, Vec::new(), Vec::new());
                let mut timer = Timer::new(&device).unwrap();
                for _ in 0..60 {
                    pictures.extend(timer.begin());
                    let backdrop = stage.backdrop.clone();
                    stage.glass.prepare(&backdrop, 0.22, times as f32).unwrap();
                    timer.end();
                    let p = crate::help::everything(times as f32, Skin::default());
                    frames.extend(stage.glass.draw(whole(size), &p, &mut stage.sprites, &[]).unwrap().gpu_ms);
                    std::thread::sleep(std::time::Duration::from_millis(12));
                }
                let worst = |all: &mut Vec<f32>| {
                    all.sort_by(f32::total_cmp);
                    all.get(all.len() * 95 / 100).copied().unwrap_or(f32::NAN)
                };
                println!(
                    "{:x} {size:?}: frame {:.2} ms, new picture {:.2} ms",
                    about.VendorId,
                    worst(&mut frames),
                    worst(&mut pictures)
                );
            }
        }
    }

    #[test]
    fn it_can_be_frosted_anew_without_a_new_picture() {
        let mut stage = Stage::new();
        let usual = stage.drawn(&everything());
        stage.glass.frost(1.0, 1.0);
        let frosted = stage.drawn(&everything());
        // The pattern behind is gone.
        let spread = |p: &[u8]| {
            let row: Vec<u8> = (300..460).map(|x| p[(150 * SIZE.0 as usize + x) * 4 + 1]).collect();
            row.windows(12).map(|w| w[0].abs_diff(w[11])).max().unwrap()
        };
        assert!(spread(&frosted) < spread(&usual) / 2, "{} {}", spread(&frosted), spread(&usual));
        stage.glass.frost(0.22, 1.0);
        assert!(stage.drawn(&everything()) == usual);
    }
}
