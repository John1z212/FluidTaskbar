//! A dark film over a whole window. It has the size of one point, which Windows draws larger, so
//! it costs no memory however large the screen is.

use dock_core::geometry::Rect;
use dock_system::gpu::Device;
use windows::{
    Win32::{
        Foundation::{HWND, POINT},
        Graphics::{
            Direct3D11::{ID3D11RenderTargetView, ID3D11Texture2D},
            DirectComposition::*,
            Dxgi::{Common::*, IDXGIDevice},
        },
    },
    core::{Interface, Result},
};
use windows_numerics::Matrix3x2;

pub struct Film {
    _composition: IDCompositionDevice,
    // What DirectComposition shows lasts only as long as this does.
    _window: IDCompositionTarget,
}

impl Film {
    /// Black, over all of `hwnd`, which takes up `place`.
    pub fn new(device: &Device, hwnd: HWND, place: Rect) -> Result<Self> {
        // SAFETY: `hwnd` is a live window of this thread, everything else is made here.
        unsafe {
            let composition: IDCompositionDevice = DCompositionCreateDevice(&device.d3d.cast::<IDXGIDevice>()?)?;
            let window = composition.CreateTargetForHwnd(hwnd, true)?;
            let visual = composition.CreateVisual()?;
            let format = DXGI_FORMAT_B8G8R8A8_UNORM;
            let point = composition.CreateSurface(1, 1, format, DXGI_ALPHA_MODE_IGNORE)?;
            let mut at = POINT::default();
            let texture: ID3D11Texture2D = point.BeginDraw(None, &mut at)?;
            let mut target: Option<ID3D11RenderTargetView> = None;
            device.d3d.CreateRenderTargetView(&texture, None, Some(&mut target))?;
            if let Some(target) = &target {
                device.ctx.ClearRenderTargetView(target, &[0.0, 0.0, 0.0, 1.0]);
            }
            point.EndDraw()?;
            visual.SetContent(&point)?;
            visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR)?;
            let (w, h) = (place.width() as f32, place.height() as f32);
            visual.SetTransform2(&Matrix3x2 { M11: w, M12: 0.0, M21: 0.0, M22: h, M31: 0.0, M32: 0.0 })?;
            window.SetRoot(&visual)?;
            composition.Commit()?;
            Ok(Self { _composition: composition, _window: window })
        }
    }
}
