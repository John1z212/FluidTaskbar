//! What the cards are called: the icon and the title of each window, all on one picture that is
//! drawn once.

use dock_core::{cards::HEAD, geometry::Rect};
use dock_system::gpu::{Device, Levels};
use windows::{Win32::Graphics::Direct3D11::ID3D11ShaderResourceView, core::Result};

use crate::{
    sprites::{Look, Quad, SpriteKey, Sprites},
    surface::onto,
    text::{Align, TextBlock, TextLine},
};

const ICON: f32 = 17.0;
const LETTERS: f32 = 12.5;
const WHITE: [f32; 4] = [0.957, 0.973, 0.969, 1.0];
/// Longer titles end in an ellipsis.
const LONGEST: f32 = 300.0;
/// So many below each other, and the space between them in pixels, for the smaller levels.
const ROWS: usize = 64;
const APART: f32 = 8.0;
const LEVELS: u32 = 4;
/// Quads the sprites draw in one go, two for each name.
const TOGETHER: usize = 200;

/// The name of one card.
pub struct Name {
    pub icon: Option<SpriteKey>,
    pub title: String,
}

pub struct Names {
    pub(crate) view: ID3D11ShaderResourceView,
    /// In pixels, as everything here.
    pub(crate) size: (f32, f32),
    pub(crate) tall: f32,
    /// Where each begins, and how long it is.
    pub(crate) all: Vec<([f32; 2], f32)>,
}

impl Names {
    pub fn new(device: &Device, sprites: &mut Sprites, names: &[Name], scale: f32) -> Result<Self> {
        let (tall, icon, gap) = ((HEAD * scale).round(), (ICON * scale).round(), (8.0 * scale).round());
        let wide = (LONGEST * scale + icon + gap + APART).ceil();
        let (columns, rows) = (names.len().div_ceil(ROWS).max(1), names.len().clamp(1, ROWS));
        let size = (columns as f32 * wide, rows as f32 * (tall + APART));
        let (mut quads, mut all) = (Vec::with_capacity(names.len() * 2), Vec::with_capacity(names.len()));
        for (n, name) in names.iter().enumerate() {
            let (l, t) = ((n / ROWS) as f32 * wide, (n % ROWS) as f32 * (tall + APART));
            let mut x = l;
            let mut put = |look, x: f32, (w, h): (f32, f32)| {
                let y = t + ((tall - h) / 2.0).round();
                quads.push(Quad { rect: [x, y, x + w, y + h], clip: None, alpha: 1.0, look });
            };
            if let Some(key) = name.icon {
                put(Look::Icon(key), x, (icon, icon));
                x += icon + gap;
            }
            let line = TextLine { text: name.title.clone(), size: LETTERS, weight: 500, colour: WHITE, symbol: false };
            let block =
                TextBlock { lines: vec![line], align: Align::Left, widest: Some(LONGEST), ..Default::default() };
            let (key, size) = sprites.text(&block, scale)?;
            put(Look::Text(key), x, size);
            all.push(([l, t], x + size.0 - l));
        }
        let pixels = (size.0 as u32, size.1 as u32);
        let texture = device.texture(pixels, Levels::Empty(LEVELS), true)?;
        let (view, target) = (device.view(&texture)?, device.target(&texture)?);
        // SAFETY: Live objects of this device.
        unsafe { device.ctx.ClearRenderTargetView(&target, &[0.0; 4]) };
        onto(device, &target);
        let whole = Rect { l: 0, t: 0, r: pixels.0 as i32, b: pixels.1 as i32 };
        for some in quads.chunks(TOGETHER) {
            sprites.draw(pixels, whole, some, scale)?;
        }
        // SAFETY: As above. It may not be read while it is drawn to.
        unsafe {
            device.ctx.OMSetRenderTargets(None, None);
            device.ctx.GenerateMips(&view);
        }
        Ok(Self { view, size, tall, all })
    }
}
