//! What a picture is drawn on, and what it is drawn with.

use std::marker::PhantomData;

use dock_core::{dirty::BUFFERS, geometry::Rect};
use dock_system::gpu::{Device, made, native};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{
            Direct3D::D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP,
            Direct3D11::*,
            DirectComposition::{
                DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCompositionCreateDevice, IDCompositionDevice,
                IDCompositionTarget, IDCompositionVisual,
            },
            Dxgi::{Common::*, *},
        },
    },
    core::{Interface, Result},
};
use windows_numerics::Matrix3x2;

/// A shader, compiled while building.
macro_rules! code {
    ($name:literal) => {
        include_bytes!(concat!(env!("OUT_DIR"), "/", $name, ".cso"))
    };
}
pub(crate) use code;

/// The inside of a window, or a part of it.
pub(crate) struct Surface {
    device: Device,
    pub chain: IDXGISwapChain1,
    pub target: ID3D11RenderTargetView,
    pub size: (u32, u32),
    /// The chain is a new one that belongs this far from the left and the top of the window, and
    /// takes the old one's place with its first frame.
    due: Option<(i32, i32)>,
    /// It is shown so many times as large as it is.
    stretch: f32,
    composition: IDCompositionDevice,
    visual: IDCompositionVisual,
    // What DirectComposition shows lasts only as long as this does.
    _window: IDCompositionTarget,
}

impl Surface {
    /// Begins `at` this place, measured from the corner of the window. `above`: in front of the pictures Windows
    /// itself draws in the window.
    pub fn new(device: &Device, hwnd: HWND, above: bool, at: (i32, i32), size: (u32, u32)) -> Result<Self> {
        let (chain, target) = chain(device, size)?;
        // SAFETY: `hwnd` is a live window of this thread, everything else is made here.
        unsafe {
            let composition: IDCompositionDevice = DCompositionCreateDevice(&device.d3d.cast::<IDXGIDevice>()?)?;
            let window = composition.CreateTargetForHwnd(hwnd, above)?;
            let visual = composition.CreateVisual()?;
            window.SetRoot(&visual)?;
            let (device, due) = (device.clone(), Some(at));
            Ok(Self { device, chain, target, size, due, stretch: 1.0, composition, visual, _window: window })
        }
    }

    /// Lies elsewhere in the window from the next frame on. The old picture stays until
    /// then, so nothing blinks.
    pub fn place(&mut self, at: (i32, i32), size: (u32, u32)) -> Result<()> {
        (self.chain, self.target) = chain(&self.device, size)?;
        (self.size, self.due) = (size, Some(at));
        Ok(())
    }

    /// Has another size from the next frame on, and takes up as much of the window as before.
    pub fn resize(&mut self, size: (u32, u32)) -> Result<()> {
        let stretch = self.stretch * self.size.0 as f32 / size.0 as f32;
        self.place((0, 0), size)?;
        self.stretch = stretch;
        Ok(())
    }

    /// Whether nothing was shown on it yet.
    pub fn is_new(&self) -> bool {
        self.due.is_some()
    }

    /// Shows what was drawn, which differs from the last frame only in `changed`: Windows
    /// puts only that together anew. At once, not queued: the caller keeps the beat, and an
    /// old frame is better replaced than shown late.
    pub fn present(&mut self, changed: Rect) -> Result<()> {
        let mut rect = native(changed);
        let only = DXGI_PRESENT_PARAMETERS { DirtyRectsCount: 1, pDirtyRects: &mut rect, ..Default::default() };
        // SAFETY: Live objects; `rect` outlives the call. Presenting unbinds the target.
        unsafe {
            self.chain.Present1(0, DXGI_PRESENT(0), &only).ok()?;
            if let Some((left, top)) = self.due.take() {
                self.visual.SetContent(&self.chain)?;
                self.visual.SetOffsetX2(left as f32)?;
                self.visual.SetOffsetY2(top as f32)?;
                if self.stretch != 1.0 {
                    let by = self.stretch;
                    self.visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                    self.visual.SetTransform2(&Matrix3x2 {
                        M11: by,
                        M12: 0.0,
                        M21: 0.0,
                        M22: by,
                        M31: 0.0,
                        M32: 0.0,
                    })?;
                }
                self.composition.Commit()?;
            }
        }
        Ok(())
    }

    /// The number of the frame on the screen now, and of the beat it came with.
    pub fn shown(&self) -> Option<(u32, u32)> {
        let mut now = DXGI_FRAME_STATISTICS::default();
        // SAFETY: The chain is live. There is no answer before its first frame.
        unsafe { self.chain.GetFrameStatistics(&mut now).ok()? };
        Some((now.PresentCount, now.SyncRefreshCount))
    }
}

fn chain(device: &Device, size: (u32, u32)) -> Result<(IDXGISwapChain1, ID3D11RenderTargetView)> {
    let about = DXGI_SWAP_CHAIN_DESC1 {
        Width: size.0,
        Height: size.1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
        // One on the screen, one waiting for it, one to draw into.
        BufferCount: BUFFERS as u32,
        Scaling: DXGI_SCALING_STRETCH,
        SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
        AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
        ..Default::default()
    };
    // SAFETY: Only live objects and a valid description. Buffer 0 always exists.
    unsafe {
        let factory: IDXGIFactory2 = device.d3d.cast::<IDXGIDevice>()?.GetAdapter()?.GetParent()?;
        let chain = factory.CreateSwapChainForComposition(&device.d3d, &about, None)?;
        let target = device.target(&chain.GetBuffer(0)?)?;
        Ok((chain, target))
    }
}

/// Everything after this is drawn there.
pub(crate) fn onto(device: &Device, target: &ID3D11RenderTargetView) {
    // SAFETY: Live objects of one device. The old pictures are released first, as one of
    // them may be the target now.
    unsafe {
        device.ctx.PSSetShaderResources(0, Some(&[None, None]));
        device.ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None);
    }
}

/// How a pen reads the pictures it is given.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Reads {
    /// Mirrored past their edges: repeating the last row would show as streaks where the
    /// rim of the glass looks past it.
    Mirrored,
    /// The same, and sharp also where they are drawn much narrower than high.
    Slanted,
    /// The same as `Slanted`, and laid over what is there.
    Laid,
    /// Nothing is past their edges, and what is drawn is laid over what is there.
    Over,
}

/// One way to draw: two shaders and the numbers `N` they read. It sets all it needs each
/// time, so no pen depends on what another one left behind.
pub(crate) struct Pen<N> {
    device: Device,
    corner: ID3D11VertexShader,
    colour: ID3D11PixelShader,
    numbers: ID3D11Buffer,
    sampler: ID3D11SamplerState,
    raster: ID3D11RasterizerState,
    blend: Option<ID3D11BlendState>,
    /// Only for what is drawn many at a time.
    pub layout: Option<ID3D11InputLayout>,
    of: PhantomData<N>,
}

impl<N: Copy> Pen<N> {
    pub fn new(device: &Device, corner: &'static [u8], colour: &'static [u8], reads: Reads) -> Result<Self> {
        let over = matches!(reads, Reads::Over | Reads::Laid);
        let around = if reads == Reads::Over { D3D11_TEXTURE_ADDRESS_BORDER } else { D3D11_TEXTURE_ADDRESS_MIRROR };
        let sampler = D3D11_SAMPLER_DESC {
            Filter: if matches!(reads, Reads::Slanted | Reads::Laid) {
                D3D11_FILTER_ANISOTROPIC
            } else {
                D3D11_FILTER_MIN_MAG_MIP_LINEAR
            },
            MaxAnisotropy: 8,
            AddressU: around,
            AddressV: around,
            AddressW: around,
            MaxLOD: f32::MAX,
            ..Default::default()
        };
        let raster = D3D11_RASTERIZER_DESC {
            FillMode: D3D11_FILL_SOLID,
            CullMode: D3D11_CULL_NONE,
            ScissorEnable: true.into(),
            ..Default::default()
        };
        let mut blend = D3D11_BLEND_DESC::default();
        blend.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC {
            BlendEnable: true.into(),
            SrcBlend: D3D11_BLEND_ONE,
            DestBlend: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOp: D3D11_BLEND_OP_ADD,
            SrcBlendAlpha: D3D11_BLEND_ONE,
            DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA,
            BlendOpAlpha: D3D11_BLEND_OP_ADD,
            RenderTargetWriteMask: D3D11_COLOR_WRITE_ENABLE_ALL.0 as u8,
        };
        let d3d = &device.d3d;
        // SAFETY: The code was compiled for this, every description and output is valid.
        unsafe {
            Ok(Self {
                corner: device.shader(corner, |out| d3d.CreateVertexShader(corner, None, Some(out)))?,
                colour: device.shader(colour, |out| d3d.CreatePixelShader(colour, None, Some(out)))?,
                numbers: device.constants::<N>()?,
                sampler: made(|out| d3d.CreateSamplerState(&sampler, Some(out)))?,
                raster: made(|out| d3d.CreateRasterizerState(&raster, Some(out)))?,
                blend: if over { Some(made(|out| d3d.CreateBlendState(&blend, Some(out)))?) } else { None },
                layout: None,
                device: device.clone(),
                of: PhantomData,
            })
        }
    }

    pub fn set(&self, numbers: &N) {
        self.device.set(&self.numbers, numbers);
    }

    /// Everything but the drawing itself: `view` is what the shaders take for the whole
    /// target, and nothing outside of `clip` is touched.
    pub fn take(&self, view: Rect, clip: Rect, pictures: &[Option<ID3D11ShaderResourceView>]) {
        let [x, y, ..] = view.edges();
        let (w, h) = (view.width() as f32, view.height() as f32);
        let view = D3D11_VIEWPORT { TopLeftX: x, TopLeftY: y, Width: w, Height: h, MinDepth: 0.0, MaxDepth: 1.0 };
        let (ctx, numbers) = (&self.device.ctx, [Some(self.numbers.clone())]);
        // SAFETY: Only live objects of this device.
        unsafe {
            ctx.RSSetViewports(Some(&[view]));
            ctx.RSSetScissorRects(Some(&[native(clip)]));
            ctx.RSSetState(&self.raster);
            ctx.OMSetBlendState(self.blend.as_ref(), None, u32::MAX);
            ctx.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            ctx.IASetInputLayout(self.layout.as_ref());
            ctx.VSSetShader(&self.corner, None);
            ctx.VSSetConstantBuffers(0, Some(&numbers));
            ctx.PSSetShader(&self.colour, None);
            ctx.PSSetConstantBuffers(0, Some(&numbers));
            ctx.PSSetSamplers(0, Some(&[Some(self.sampler.clone())]));
            ctx.PSSetShaderResources(0, Some(pictures));
        }
    }

    /// Draws one shape with so many corners.
    pub fn draw(&self, view: Rect, clip: Rect, pictures: &[Option<ID3D11ShaderResourceView>], corners: u32) {
        self.take(view, clip, pictures);
        // SAFETY: Everything it needs was just set.
        unsafe { self.device.ctx.Draw(corners, 0) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::help::device;

    #[test]
    fn a_shader_is_made_only_once_for_each_device() {
        let pen = |device| Pen::<[f32; 4]>::new(device, code!("card_corner"), code!("card"), Reads::Laid).unwrap();
        let (one, other) = (device(), device());
        let (first, again, elsewhere) = (pen(&one), pen(&one.clone()), pen(&other));
        assert!(first.corner == again.corner && first.colour == again.colour);
        assert!(first.corner != elsewhere.corner && first.colour != elsewhere.colour);
    }
}
