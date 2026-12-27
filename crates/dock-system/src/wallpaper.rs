//! The wallpaper as the user sees it on one monitor, and other pictures in files.

use std::path::Path;

use dock_core::geometry::Rect;
use windows::{
    Win32::{
        Foundation::GENERIC_READ,
        Graphics::Imaging::*,
        System::Com::{CLSCTX_ALL, CLSCTX_INPROC_SERVER, CoCreateInstance},
        UI::Shell::{DesktopWallpaper, IDesktopWallpaper},
    },
    core::{HSTRING, Result},
};

use crate::{
    gpu::{Backdrop, Device, Pixels},
    log,
    programs::take,
};

/// The wallpaper of `monitor`, as large as that. Every placement counts as "Fill", and without
/// a picture there is one pixel of its colour. The calling thread needs COM.
pub fn wallpaper(monitor: Rect) -> Pixels {
    let (file, colour) = chosen(monitor).unwrap_or_else(|e| {
        log!("wallpaper: Windows did not say which one it is: {e}");
        (String::new(), [0; 3])
    });
    load(&file, colour, (monitor.width() as u32, monitor.height() as u32))
}

fn chosen(monitor: Rect) -> Result<(String, [u8; 3])> {
    // SAFETY: Plain calls; every text they return is freed by `take`.
    unsafe {
        let desktop: IDesktopWallpaper = CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL)?;
        let [r, g, b, _] = desktop.GetBackgroundColor()?.0.to_le_bytes();
        for i in 0..desktop.GetMonitorDevicePathCount()? {
            let id = HSTRING::from(take(desktop.GetMonitorDevicePathAt(i)?));
            // Monitors that are no longer attached are listed too, without a place.
            if desktop.GetMonitorRECT(&id).is_ok_and(|at| (at.left, at.top) == (monitor.l, monitor.t)) {
                return Ok((desktop.GetWallpaper(&id).map(|name| take(name)).unwrap_or_default(), [r, g, b]));
            }
        }
        Ok((String::new(), [r, g, b]))
    }
}

/// The picture in `file` in this size, or else one pixel of `colour`.
fn load(file: &str, [r, g, b]: [u8; 3], size: (u32, u32)) -> Pixels {
    let plain = Pixels { width: 1, height: 1, bgra: vec![b, g, r, 255] };
    if file.is_empty() {
        return plain;
    }
    picture(Path::new(file), size).unwrap_or_else(|e| {
        log!("wallpaper: the picture cannot be read, using the background colour: {e}");
        plain
    })
}

impl Backdrop {
    /// `rect` of a monitor that shows this wallpaper.
    pub fn from_wallpaper(device: &Device, wallpaper: &Pixels, monitor: Rect, rect: Rect) -> Result<Self> {
        Self::new(device, rect, &part(wallpaper, monitor, rect))
    }
}

/// Beyond its edges a picture goes on as it is there.
fn part(Pixels { width, height, bgra }: &Pixels, monitor: Rect, rect: Rect) -> Vec<u8> {
    let at = |v: i32, end: u32| v.clamp(0, end as i32 - 1) as usize;
    let mut part = Vec::with_capacity((rect.width() * rect.height() * 4) as usize);
    for y in rect.t - monitor.t..rect.b - monitor.t {
        let row = at(y, *height) * *width as usize;
        for x in rect.l - monitor.l..rect.r - monitor.l {
            part.extend_from_slice(&bgra[(row + at(x, *width)) * 4..][..4]);
        }
    }
    part
}

fn factory() -> Result<IWICImagingFactory> {
    // SAFETY: A plain call.
    unsafe { CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER) }
}

fn picture(file: &Path, size: (u32, u32)) -> Result<Pixels> {
    let wic = factory()?;
    let how = WICDecodeMetadataCacheOnDemand;
    // SAFETY: A plain call with a text that outlives it.
    let decoder = unsafe { wic.CreateDecoderFromFilename(&HSTRING::from(file), None, GENERIC_READ, how)? };
    fitted(&wic, &decoder, size)
}

/// The picture in a file that was read, without what does not fit into this shape. The calling
/// thread needs COM.
pub fn covering(file: &[u8], size: (u32, u32)) -> Result<Pixels> {
    let wic = factory()?;
    // SAFETY: The stream does not outlive `file`.
    unsafe {
        let stream = wic.CreateStream()?;
        stream.InitializeFromMemory(file)?;
        let decoder = wic.CreateDecoderFromStream(&stream, std::ptr::null(), WICDecodeMetadataCacheOnDemand)?;
        fitted(&wic, &decoder, size)
    }
}

fn fitted(wic: &IWICImagingFactory, decoder: &IWICBitmapDecoder, (w, h): (u32, u32)) -> Result<Pixels> {
    // SAFETY: Plain calls on objects that live until the end; the buffer has exactly the size
    // the copy is told.
    unsafe {
        let frame = decoder.GetFrame(0)?;
        let (mut iw, mut ih) = (0, 0);
        frame.GetSize(&mut iw, &mut ih)?;
        let clip = wic.CreateBitmapClipper()?;
        clip.Initialize(&frame, &fill_crop((iw, ih), (w, h)))?;
        let scaled = wic.CreateBitmapScaler()?;
        scaled.Initialize(&clip, w, h, WICBitmapInterpolationModeFant)?;
        let bgra = wic.CreateFormatConverter()?;
        let format = &GUID_WICPixelFormat32bppBGRA;
        bgra.Initialize(&scaled, format, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom)?;
        let mut pixels = vec![0; (w * h * 4) as usize];
        bgra.CopyPixels(std::ptr::null(), w * 4, &mut pixels)?;
        Ok(Pixels { width: w, height: h, bgra: pixels })
    }
}

/// The middle part of a picture of size `i` that has the shape of `o`.
fn fill_crop(i: (u32, u32), o: (u32, u32)) -> WICRect {
    let [iw, ih, w, h] = [i.0, i.1, o.0.max(1), o.1.max(1)].map(i64::from);
    let (cw, ch) = if iw * h > ih * w { ((ih * w / h).max(1), ih) } else { (iw, (iw * h / w).max(1)) };
    let [x, y, cw, ch] = [(iw - cw) / 2, (ih - ch) / 2, cw, ch].map(|v| v as i32);
    WICRect { X: x, Y: y, Width: cw, Height: ch }
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx};

    #[test]
    fn a_part_of_the_wallpaper_is_what_lies_there() {
        let all = Pixels { width: 3, height: 2, bgra: (0..6).flat_map(|n| [n; 4]).collect() };
        let monitor = Rect { l: 10, t: 20, r: 13, b: 22 };
        let points = |of: &Pixels, l, t, r, b| {
            part(of, monitor, Rect { l, t, r, b }).iter().step_by(4).copied().collect::<Vec<_>>()
        };
        assert_eq!(points(&all, 11, 20, 13, 22), [1, 2, 4, 5]);
        assert_eq!(points(&all, 12, 21, 14, 23), [5; 4], "it goes on beyond the edge");
        assert_eq!(points(&Pixels { width: 1, height: 1, bgra: vec![7; 4] }, 11, 20, 13, 22), [7; 4]);
    }

    #[test]
    fn a_picture_is_cut_to_the_shape_of_the_screen() {
        for (i, o, crop) in [
            ((3840, 2400), (1920, 1080), [0, 120, 3840, 2160]),
            ((2160, 3840), (1920, 1080), [0, 1312, 2160, 1215]),
            ((1920, 1080), (1920, 1080), [0, 0, 1920, 1080]),
            ((400, 100), (100, 100), [150, 0, 100, 100]),
        ] {
            let r = fill_crop(i, o);
            assert_eq!([r.X, r.Y, r.Width, r.Height], crop, "{i:?}");
        }
    }

    /// 200 by 200: the upper and lower eighths are red, the rest is green.
    fn striped() -> Vec<u8> {
        let numbers = [54 + 200 * 600, 0, 54, 40, 200, 200u32].map(u32::to_le_bytes).concat();
        let mut bmp = [b"BM".to_vec(), numbers, vec![1, 0, 24, 0], vec![0; 24]].concat();
        for y in 0..200 {
            let colour = if (25..175).contains(&y) { [0, 255, 0] } else { [0, 0, 255] };
            bmp.extend(colour.repeat(200));
        }
        bmp
    }

    #[test]
    fn a_picture_fills_the_monitor_and_without_one_there_is_the_colour() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let file = std::env::temp_dir().join(format!("dock-fill-{}.bmp", std::process::id()));
        std::fs::write(&file, striped()).unwrap();
        // 16:9 keeps 200 by 112 from the middle: no red is left.
        let all = load(&file.to_string_lossy(), [9; 3], (192, 108));
        std::fs::remove_file(file).unwrap();
        assert_eq!((all.width, all.height, all.bgra.len()), (192, 108, 192 * 108 * 4));
        for y in [0, 54, 107] {
            assert_eq!(all.bgra[(y * 192 + 96) * 4..][..4], [0, 255, 0, 255], "row {y}");
        }
        assert_eq!(covering(&striped(), (192, 108)).unwrap(), all);
        let plain = Pixels { width: 1, height: 1, bgra: vec![3, 2, 1, 255] };
        assert_eq!(load(r"C:\no\such\picture.jpg", [1, 2, 3], (192, 108)), plain);
        assert_eq!(load("", [1, 2, 3], (192, 108)), plain);
    }
}
