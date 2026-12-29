//! The graphics card and the pictures on it, shared by whoever makes them and whoever
//! draws them.

use std::{
    collections::HashMap,
    mem::{size_of, size_of_val},
    sync::{Arc, Mutex, PoisonError},
};

use dock_core::geometry::Rect;
use windows::{
    Win32::{
        Foundation::{E_POINTER, HMODULE, RECT},
        Graphics::{
            Direct3D::{D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_11_0},
            Direct3D11::*,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
    },
    core::{Interface, Result},
};

/// What a call that fills an `Option` made.
pub fn made<T>(make: impl FnOnce(&mut Option<T>) -> Result<()>) -> Result<T> {
    let mut made = None;
    make(&mut made)?;
    made.ok_or_else(|| E_POINTER.into())
}

pub fn native(r: Rect) -> RECT {
    RECT { left: r.l, top: r.t, right: r.r, bottom: r.b }
}

/// Rows from the top: blue, green, red and alpha, the colours already multiplied by it.
#[derive(Clone, Debug, PartialEq)]
pub struct Pixels {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl Pixels {
    /// Half as large, at least one pixel. An odd last row or column is left out.
    pub fn half(width: u32, height: u32, bgra: &[u8]) -> Self {
        let (w, h) = ((width / 2).max(1), (height / 2).max(1));
        let row = width as usize * 4;
        let (right, down) = (if width > 1 { 4 } else { 0 }, if height > 1 { row } else { 0 });
        let mut half = vec![0; w as usize * h as usize * 4];
        for (y, out) in half.chunks_exact_mut(w as usize * 4).enumerate() {
            let (above, below) = (&bgra[y * 2 * row..][..row], &bgra[y * 2 * row + down..][..row]);
            for (x, out) in out.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                for (i, out) in out.iter_mut().enumerate() {
                    let (a, b) = (x * 8 + i, x * 8 + i + right);
                    *out = ((above[a] as u16 + above[b] as u16 + below[a] as u16 + below[b] as u16 + 2) / 4) as u8;
                }
            }
        }
        Self { width: w, height: h, bgra: half }
    }

    /// Made smaller so that neither side is longer than `side`: every new pixel is the mean of
    /// all it covers. One that is no larger stays as it is.
    pub fn within(self, side: u32) -> Self {
        let longest = self.width.max(self.height);
        if longest <= side || side == 0 {
            return self;
        }
        let shorter = |v: u32| (v * side).div_ceil(longest);
        let (w, h) = (shorter(self.width), shorter(self.height));
        // Which of the old ones lie under the `n`th new one, and how much of each.
        let under = |n: u32, new: u32, old: u32| {
            let (from, to) = (n * old, (n + 1) * old);
            (from / new..to.div_ceil(new)).map(move |at| (at, to.min((at + 1) * new) - from.max(at * new)))
        };
        let mut bgra = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let mut sum = [0; 4];
                for (from_y, tall) in under(y, h, self.height) {
                    for (from_x, wide) in under(x, w, self.width) {
                        let at = ((from_y * self.width + from_x) * 4) as usize;
                        for (sum, one) in sum.iter_mut().zip(&self.bgra[at..at + 4]) {
                            *sum += u64::from(*one) * u64::from(wide * tall);
                        }
                    }
                }
                let all = u64::from(self.width) * u64::from(self.height);
                bgra.extend(sum.map(|sum| ((sum + all / 2) / all) as u8));
            }
        }
        Self { width: w, height: h, bgra }
    }
}

/// Drivers start threads of their own to get games more frames. The dock has nothing for
/// them to do, and without them it needs half the memory.
const FLAGS: D3D11_CREATE_DEVICE_FLAG = D3D11_CREATE_DEVICE_FLAG(
    D3D11_CREATE_DEVICE_BGRA_SUPPORT.0 | D3D11_CREATE_DEVICE_PREVENT_INTERNAL_THREADING_OPTIMIZATIONS.0,
);

/// A Direct3D device. Cloning only copies the handles; `ctx` belongs to the thread that
/// draws.
#[derive(Clone)]
pub struct Device {
    pub d3d: ID3D11Device,
    pub ctx: ID3D11DeviceContext1,
    /// The processor draws, as there is no card or no driver for it.
    pub is_slow: bool,
    /// What was made of the code at this place, see `shader`.
    shaders: Arc<Mutex<HashMap<usize, ID3D11DeviceChild>>>,
}

impl Device {
    /// What `make` makes of this code, only once for each device: a driver keeps something of every
    /// shader for good, and that was up to 250 KB for each Alt+Tab.
    pub fn shader<T: Interface>(
        &self,
        code: &'static [u8],
        make: impl FnOnce(&mut Option<T>) -> Result<()>,
    ) -> Result<T> {
        let mut all = self.shaders.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(known) = all.get(&code.as_ptr().addr()) {
            return known.cast();
        }
        let new = made(make)?;
        all.insert(code.as_ptr().addr(), new.cast()?);
        Ok(new)
    }

    /// On the card that drives `monitor`: that one is awake anyway, and nothing has to be
    /// copied between cards. Otherwise the most frugal one.
    pub fn for_monitor(monitor: HMONITOR) -> Result<Self> {
        Self::each(monitor).next().map_or_else(|| Self::on(None), Ok)
    }

    /// One on every card, the best for `monitor` first. The last draws with the processor: a
    /// computer without a driver for its card has nothing else.
    pub fn each(monitor: HMONITOR) -> impl Iterator<Item = Self> {
        adapters(monitor).unwrap_or_default().into_iter().filter_map(|adapter| Self::on(Some(&adapter)).ok())
    }

    fn on(adapter: Option<&IDXGIAdapter>) -> Result<Self> {
        let kind = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_WARP };
        let (levels, none) = (&[D3D_FEATURE_LEVEL_11_0][..], HMODULE::default());
        let mut ctx = None;
        let d3d = made(|out| {
            let (d3d, ctx) = (Some(std::ptr::from_mut(out)), Some(std::ptr::from_mut(&mut ctx)));
            // SAFETY: Both outputs are valid for the call.
            unsafe { D3D11CreateDevice(adapter, kind, none, FLAGS, Some(levels), D3D11_SDK_VERSION, d3d, None, ctx) }
        })?;
        let is_slow = adapter.is_none_or(pretends);
        Ok(Self { d3d, ctx: ctx.ok_or(E_POINTER)?.cast()?, is_slow, shaders: Arc::default() })
    }

    /// Gives back what the driver keeps ready for the next pictures. For moments of rest.
    pub fn trim(&self) {
        if let Ok(device) = self.d3d.cast::<IDXGIDevice3>() {
            // SAFETY: A plain call on a live object.
            unsafe { device.Trim() };
        }
    }

    /// Another device on the same card, for another thread.
    pub fn sibling(&self) -> Result<Self> {
        // SAFETY: A plain query on a live object.
        Self::on(Some(&unsafe { self.d3d.cast::<IDXGIDevice>()?.GetAdapter()? }))
    }

    /// A texture that is read, and with `drawn` also drawn to. `levels` holds each of its
    /// sizes, the largest first; without any there is only the first, still empty.
    pub fn texture(&self, size: (u32, u32), levels: Levels, drawn: bool) -> Result<ID3D11Texture2D> {
        let (count, data) = match levels {
            Levels::Empty(count) => (count, Vec::new()),
            Levels::Full(all) => (all.len() as u32, all.to_vec()),
        };
        let bind = D3D11_BIND_SHADER_RESOURCE.0 | if drawn { D3D11_BIND_RENDER_TARGET.0 } else { 0 };
        let about = D3D11_TEXTURE2D_DESC {
            Width: size.0,
            Height: size.1,
            MipLevels: count,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: if data.is_empty() || drawn { D3D11_USAGE_DEFAULT } else { D3D11_USAGE_IMMUTABLE },
            BindFlags: bind as u32,
            // Its smaller sizes are made from the first one once that is drawn.
            MiscFlags: if drawn && data.is_empty() && count > 1 {
                D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32
            } else {
                0
            },
            ..Default::default()
        };
        let mut wide = size.0;
        let data: Vec<_> = data
            .iter()
            .map(|level| {
                let pitch = wide * 4;
                wide = (wide / 2).max(1);
                D3D11_SUBRESOURCE_DATA { pSysMem: level.as_ptr().cast(), SysMemPitch: pitch, SysMemSlicePitch: 0 }
            })
            .collect();
        let first = (!data.is_empty()).then_some(data.as_ptr());
        // SAFETY: There is one entry for each level, and its rows have the given pitch.
        made(|out| unsafe { self.d3d.CreateTexture2D(&about, first, Some(out)) })
    }

    /// For shaders to read it.
    pub fn view(&self, of: &ID3D11Texture2D) -> Result<ID3D11ShaderResourceView> {
        // SAFETY: Live objects and a valid output.
        made(|out| unsafe { self.d3d.CreateShaderResourceView(of, None, Some(out)) })
    }

    /// To draw to it.
    pub fn target(&self, of: &ID3D11Texture2D) -> Result<ID3D11RenderTargetView> {
        // SAFETY: As above.
        made(|out| unsafe { self.d3d.CreateRenderTargetView(of, None, Some(out)) })
    }

    /// Room for one `T` that shaders read.
    pub fn constants<T>(&self) -> Result<ID3D11Buffer> {
        let about = D3D11_BUFFER_DESC {
            ByteWidth: size_of::<T>() as u32,
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32,
            ..Default::default()
        };
        // SAFETY: The description and output are valid.
        made(|out| unsafe { self.d3d.CreateBuffer(&about, None, Some(out)) })
    }

    /// `buffer` must have been made by `constants::<T>`.
    pub fn set<T: Copy>(&self, buffer: &ID3D11Buffer, value: &T) {
        debug_assert!(size_of_val(value).is_multiple_of(16));
        // SAFETY: The buffer is as large as `T`, which is plain numbers.
        unsafe { self.ctx.UpdateSubresource(buffer, 0, None, std::ptr::from_ref(value).cast(), 0, 0) }
    }
}

/// What a new texture holds.
pub enum Levels<'a> {
    /// Nothing yet, in so many sizes.
    Empty(u32),
    Full(&'a [&'a [u8]]),
}

/// Whether it draws with the processor.
fn pretends(adapter: &IDXGIAdapter) -> bool {
    // SAFETY: Plain queries on a live object.
    let about = unsafe { adapter.cast::<IDXGIAdapter1>().and_then(|adapter| adapter.GetDesc1()) };
    about.is_ok_and(|about| about.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0)
}

/// All cards, those that drive `monitor` first, then by power use, and what only pretends to be one
/// last.
fn adapters(monitor: HMONITOR) -> Result<Vec<IDXGIAdapter>> {
    // SAFETY: Plain queries on live objects.
    unsafe {
        let factory: IDXGIFactory6 = CreateDXGIFactory1()?;
        let by_power = |i| factory.EnumAdapterByGpuPreference::<IDXGIAdapter1>(i, DXGI_GPU_PREFERENCE_MINIMUM_POWER);
        let drives = |adapter: &IDXGIAdapter1| {
            let mut outputs = (0..).map_while(|o| adapter.EnumOutputs(o).ok());
            outputs.any(|output| output.GetDesc().is_ok_and(|about| about.Monitor == monitor))
        };
        let mut all: Vec<_> = (0..).map_while(|i| by_power(i).ok()).collect();
        all.sort_by_key(|adapter| (pretends(adapter), !drives(adapter)));
        all.iter().map(|adapter| adapter.cast()).collect()
    }
}

/// The part of the screen the glass can show.
#[derive(Clone)]
pub struct Backdrop {
    pub tex: ID3D11Texture2D,
    pub srv: ID3D11ShaderResourceView,
    /// Where it lies on the screen, however large the picture of it is.
    pub rect: Rect,
}

impl Backdrop {
    /// `bgra` holds every row of `rect`.
    pub fn new(device: &Device, rect: Rect, bgra: &[u8]) -> Result<Self> {
        let tex = device.texture((rect.width() as u32, rect.height() as u32), Levels::Full(&[bgra]), false)?;
        Ok(Self { srv: device.view(&tex)?, tex, rect })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn halving_mixes_four_pixels_and_leaves_an_odd_row_out() {
        let half = |w, h, grey: &[u8]| {
            let half = Pixels::half(w, h, &grey.iter().flat_map(|v| [*v; 4]).collect::<Vec<_>>());
            (half.width, half.height, half.bgra.iter().step_by(4).copied().collect::<Vec<_>>())
        };
        assert_eq!(half(3, 2, &[0, 40, 100, 80, 120, 100]), (1, 1, vec![60]));
        assert_eq!(half(3, 2, &[10, 20, 99, 30, 41, 99]), (1, 1, vec![25]));
        assert_eq!(half(1, 5, &[10, 20, 30, 40, 50]), (1, 2, vec![15, 35]));
        assert_eq!(half(1, 1, &[7]), (1, 1, vec![7]));
    }

    #[test]
    fn a_smaller_one_mixes_all_that_it_covers() {
        let within = |side, w, h, grey: &[u8]| {
            let all = Pixels { width: w, height: h, bgra: grey.iter().flat_map(|v| [*v; 4]).collect() }.within(side);
            (all.width, all.height, all.bgra.iter().step_by(4).copied().collect::<Vec<_>>())
        };
        assert_eq!(within(2, 4, 2, &[0, 20, 40, 60, 0, 20, 40, 60]), (2, 1, vec![10, 50]));
        // Three on two: the one in the middle belongs to both, half to each.
        assert_eq!(within(2, 3, 3, &[0, 90, 180, 0, 90, 180, 0, 90, 180]), (2, 2, vec![30, 150, 30, 150]));
        assert_eq!(within(2, 2, 1, &[7, 9]), (2, 1, vec![7, 9]));
        assert_eq!(within(8, 2, 1, &[7, 9]), (2, 1, vec![7, 9]));
    }

    #[test]
    fn a_card_is_found_and_has_a_sibling() {
        let device = Device::for_monitor(HMONITOR::default()).unwrap();
        assert!(device.sibling().is_ok());
        device.trim();
    }

    #[test]
    fn without_a_card_the_processor_draws() {
        let maker = |device: &Device| {
            // SAFETY: Plain queries on live objects.
            unsafe { device.d3d.cast::<IDXGIDevice>().unwrap().GetAdapter().unwrap().GetDesc().unwrap().VendorId }
        };
        const MICROSOFT: u32 = 0x1414;
        let all: Vec<_> = Device::each(HMONITOR::default()).collect();
        assert_eq!(all.iter().position(|device| maker(device) == MICROSOFT), Some(all.len() - 1));
        assert_eq!(all.iter().position(|device| device.is_slow), Some(all.len() - 1));
        assert!(all.last().unwrap().sibling().unwrap().is_slow);
        assert_eq!(maker(&Device::on(None).unwrap()), MICROSOFT);
    }
}
