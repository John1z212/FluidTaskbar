//! What the tests draw on and look at.
#![allow(clippy::unwrap_used)]

use dock_core::options::Skin;
use dock_system::gpu::{Device, Levels};
use windows::{
    Win32::{
        Foundation::HWND,
        Graphics::{Direct3D11::*, Gdi::HMONITOR},
        System::Com::{COINIT_MULTITHREADED, CoInitializeEx},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

use crate::GlassParams;

pub fn com() {
    // SAFETY: Concerns only this test's thread, which ends with the test.
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
}

pub fn device() -> Device {
    com();
    Device::for_monitor(HMONITOR::default()).unwrap()
}

/// A window nobody sees. It goes with the thread.
pub fn window((w, h): (u32, u32)) -> HWND {
    let style = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOOLWINDOW;
    // SAFETY: A class every program has.
    unsafe {
        CreateWindowExW(style, w!("Static"), w!(""), WS_POPUP, 0, 0, w as i32, h as i32, None, None, None, None)
            .unwrap()
    }
}

/// Every pixel of a texture, rows from the top.
pub fn seen(device: &Device, texture: &ID3D11Texture2D) -> Vec<u8> {
    let (mut about, mut map) = (D3D11_TEXTURE2D_DESC::default(), D3D11_MAPPED_SUBRESOURCE::default());
    // SAFETY: Both textures are alike; the memory is read before `Unmap`.
    unsafe {
        texture.GetDesc(&mut about);
        let mut copy = None;
        let kind = D3D11_CPU_ACCESS_READ.0 as u32;
        let to = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: kind,
            MiscFlags: 0,
            ..about
        };
        device.d3d.CreateTexture2D(&to, None, Some(&mut copy)).unwrap();
        let copy = copy.unwrap();
        device.ctx.CopyResource(&copy, texture);
        device.ctx.Map(&copy, 0, D3D11_MAP_READ, 0, Some(&mut map)).unwrap();
        let mut all = Vec::with_capacity((about.Width * about.Height * 4) as usize);
        for y in 0..about.Height {
            let row = map.pData.cast::<u8>().add((y * map.RowPitch) as usize);
            all.extend_from_slice(std::slice::from_raw_parts(row, about.Width as usize * 4));
        }
        device.ctx.Unmap(&copy, 0);
        all
    }
}

/// A bar with a drop on it and a bubble above it.
pub fn everything(scale: f32, skin: Skin) -> GlassParams {
    let at = |r: [f32; 4]| r.map(|v| v * scale);
    GlassParams {
        bar: at([80.0, 270.0, 560.0, 330.0]),
        cuts: [1e6; 4],
        drop: at([200.0, 277.0, 248.0, 323.0]),
        drop_alpha: 1.0,
        bubble: Some((at([220.0, 40.0, 470.0, 262.0]), 20.0 * scale)),
        scale,
        skin,
        stain: [0.0; 4],
        melt: crate::MELT,
    }
}

/// What a texture that is drawn to holds after `draw`.
pub fn drawn(device: &Device, size: (u32, u32), draw: impl FnOnce(&ID3D11RenderTargetView)) -> Vec<u8> {
    let texture = device.texture(size, Levels::Empty(1), true).unwrap();
    draw(&device.target(&texture).unwrap());
    seen(device, &texture)
}
