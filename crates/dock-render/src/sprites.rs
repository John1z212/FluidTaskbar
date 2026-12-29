//! Icons, text and plain blocks over the glass. See `sprites.hlsl`.

use std::{
    collections::HashMap,
    hash::{DefaultHasher, Hash, Hasher},
    mem::{replace, take},
};

use dock_core::{geometry::Rect, options::Font};
use dock_system::gpu::{Device, Levels, Pixels, made};
use windows::{
    Win32::Graphics::{Direct3D11::*, Dxgi::Common::DXGI_FORMAT_R32G32B32A32_FLOAT},
    core::{Error, Result, s},
};

use crate::{
    shelves::{STEP, Shelves, Spot},
    surface::{Pen, Reads, code},
    text::{INK, Laid, TextBlock, TextLine, Writer},
};

/// Names a picture.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SpriteKey(pub u64);

impl SpriteKey {
    pub fn of(what: &impl Hash) -> Self {
        let mut hasher = DefaultHasher::new();
        what.hash(&mut hasher);
        Self(hasher.finish())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Icon(SpriteKey),
    Text(SpriteKey),
    Block {
        radius: f32,
        colour: [f32; 4],
    },
    /// A picture with round corners.
    Cover {
        key: SpriteKey,
        radius: f32,
    },
    /// A little glass tube with a liquid in it: 0 is empty, 1 is full.
    Vial {
        level: f32,
        colour: [f32; 4],
    },
    /// A ring `thick` as this that fills from the top around to the right: 0 is empty, 1 is full.
    Ring {
        level: f32,
        colour: [f32; 4],
        thick: f32,
    },
    /// A sheet of glass that glows at its edge in the colours of this icon, `strong` from 0 to 1.
    /// `under`: how far from it the sheet lies that covers it, and how much stays clear around
    /// that one.
    Plate {
        key: SpriteKey,
        radius: f32,
        strong: f32,
        under: Option<([f32; 2], f32)>,
    },
    /// A drop of coloured glass, which shows what it lies on. `colour`: that of the glass, and how
    /// much of it there is; at the edge it gathers.
    Drop {
        radius: f32,
        colour: [f32; 4],
    },
    /// Every colour of one hue: stronger to the right, brighter to the top.
    Field {
        radius: f32,
        hue: [f32; 3],
    },
    /// All hues, from left to right.
    Hues {
        radius: f32,
    },
}

/// Something flat over the glass, in pixels measured from the window's corner.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Quad {
    /// Left, top, right, bottom.
    pub rect: [f32; 4],
    /// Nothing shows outside of it.
    pub clip: Option<[f32; 4]>,
    pub alpha: f32,
    pub look: Look,
}

/// `Quad` in the shader: six times four numbers.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Instance {
    rect: [f32; 4],
    clip: [f32; 4],
    colour: [f32; 4],
    /// Left, top, right, bottom on the sheet: the exact picture and the large one.
    fine: [f32; 4],
    soft: [f32; 4],
    /// Kind, radius, how much of the large picture or how full, alpha.
    more: [f32; 4],
}

const EVERYWHERE: [f32; 4] = [-1e6, -1e6, 1e6, 1e6];
/// Quads in one frame.
const MOST: usize = 512;
/// Icons change over from the exact picture to the large one while they grow by this much,
/// so that nobody sees it.
const CHANGE_OVER: f32 = 0.06;

/// How large a sheet is, unless something needs more.
const SHEET: (u32, u32) = (1024, 512);
/// Every icon is there at its size, half, a quarter and an eighth of it.
const LEVELS: u32 = 4;
/// Clear space around a picture: a whole pixel of the smallest level around icons.
const AROUND_ICON: u32 = 1 << (LEVELS - 1);
const AROUND_TEXT: u32 = 1;

/// Many pictures on one: Windows keeps 72 kB for each texture, however small.
struct Sheet {
    id: u32,
    texture: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    size: (u32, u32),
    /// Texts are only ever shown at their own size: 1 for them, `LEVELS` for icons.
    levels: u32,
    shelves: Shelves,
}

#[derive(Default)]
struct Picture {
    sheet: u32,
    /// The exact one, and the larger one if there is one.
    spots: Vec<Spot>,
    /// Where on the sheet they are, from 0 to 1. The same if there is only one.
    fine: [f32; 4],
    soft: [f32; 4],
    size: (f32, f32),
    /// Whether it was drawn or asked for since the last `tidy`.
    used: bool,
    text: bool,
    /// A text that did not show yet, so nobody drew it.
    laid: Option<Laid>,
}

/// The pictures, and what it takes to draw them.
pub struct Sprites {
    device: Device,
    pen: Pen<[f32; 4]>,
    instances: ID3D11Buffer,
    pictures: HashMap<SpriteKey, Picture>,
    sheets: Vec<Sheet>,
    next_sheet: u32,
    writer: Writer,
    /// What stands in for `INK`.
    ink: [f32; 3],
    batch: Vec<Instance>,
    /// How many of the batch are drawn in one go, and with which sheet.
    runs: Vec<(u32, Option<u32>)>,
}

impl Sprites {
    /// The calling thread needs COM.
    pub fn new(device: &Device) -> Result<Self> {
        let names = [s!("RECT"), s!("CLIP"), s!("COLOUR"), s!("FINE"), s!("SOFT"), s!("MORE")];
        let mut offset = 0;
        let elements = names.map(|name| {
            let at = offset;
            offset += 16;
            D3D11_INPUT_ELEMENT_DESC {
                SemanticName: name,
                Format: DXGI_FORMAT_R32G32B32A32_FLOAT,
                AlignedByteOffset: at,
                InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA,
                InstanceDataStepRate: 1,
                ..Default::default()
            }
        });
        let about = D3D11_BUFFER_DESC {
            ByteWidth: (MOST * size_of::<Instance>()) as u32,
            Usage: D3D11_USAGE_DYNAMIC,
            BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32,
            CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32,
            ..Default::default()
        };
        let corner = code!("sprite_corner");
        let mut pen = Pen::new(device, corner, code!("sprite"), Reads::Over)?;
        // SAFETY: Every description and output is valid.
        unsafe {
            pen.layout = Some(made(|out| device.d3d.CreateInputLayout(&elements, corner, Some(out)))?);
            Ok(Self {
                pen,
                instances: made(|out| device.d3d.CreateBuffer(&about, None, Some(out)))?,
                device: device.clone(),
                pictures: HashMap::new(),
                sheets: Vec::new(),
                next_sheet: 0,
                writer: Writer::new()?,
                ink: [INK[0], INK[1], INK[2]],
                batch: Vec::with_capacity(MOST),
                runs: Vec::new(),
            })
        }
    }

    pub fn has(&self, key: SpriteKey) -> bool {
        self.pictures.contains_key(&key)
    }

    /// `large` is for every size above the exact one.
    pub fn set_icon(&mut self, key: SpriteKey, exact: &Pixels, large: Option<&Pixels>) -> Result<()> {
        let both: Vec<&Pixels> = [exact].into_iter().chain(large).collect();
        self.set(key, &both, false)
    }

    /// A picture that is only shown smaller than it is, with `Look::Cover`.
    pub fn set_cover(&mut self, key: SpriteKey, cover: &Pixels) -> Result<()> {
        self.set(key, &[cover], false)
    }

    /// Stands in for an icon that could not be found.
    pub fn set_letter(&mut self, key: SpriteKey, name: &str, side: u32) -> Result<()> {
        let (exact, large) = (self.writer.letter(name, side)?, self.writer.letter(name, side * 3)?);
        self.set_icon(key, &exact, Some(&large))
    }

    /// Every text is written in this one from now on. Returns whether that is another one.
    pub fn set_font(&mut self, font: &Font) -> bool {
        replace(&mut self.writer.font, font.clone()) != *font
    }

    /// What is written in `INK`, however faint, has this colour from now on.
    pub fn set_ink(&mut self, ink: [f32; 3]) {
        self.ink = ink;
    }

    /// Whether the font of the dock was not there and is now.
    pub fn font_came(&self) -> bool {
        self.writer.font_came()
    }

    /// Fonts came or went.
    pub fn renew_fonts(&mut self) {
        self.writer.renew_fonts();
    }

    /// How wide a line of text is, in units of 1/96 inch, spaces at its end included.
    pub fn width(&mut self, line: &TextLine, scale: f32) -> f32 {
        self.writer.width(line, scale).unwrap_or(0.0)
    }

    /// The picture of a text and its size in pixels. It is drawn once it shows.
    pub fn text(&mut self, block: &TextBlock, scale: f32) -> Result<(SpriteKey, (f32, f32))> {
        let ([r, g, b], mut inked) = (self.ink, None);
        if self.ink != INK[..3] {
            let block = inked.insert(block.clone());
            let lines = block.lines.iter_mut().map(|line| &mut line.colour);
            lines.chain(block.sign.as_mut().map(|(_, colour)| colour)).for_each(|colour| {
                if colour[..3] == INK[..3] {
                    *colour = [r, g, b, colour[3]];
                }
            });
        }
        let block = inked.as_ref().unwrap_or(block);
        let bits = |colour: [f32; 4]| colour.map(f32::to_bits);
        let mut hasher = DefaultHasher::new();
        for line in &block.lines {
            (&line.text, line.symbol, line.size.to_bits(), line.weight, bits(line.colour)).hash(&mut hasher);
        }
        block.sign.map(|(sign, colour)| (sign, bits(colour))).hash(&mut hasher);
        let font = block.font.as_ref().unwrap_or(&self.writer.font);
        (block.align, block.widest.map(f32::to_bits), scale.to_bits(), font, self.writer.turn()).hash(&mut hasher);
        let key = SpriteKey(hasher.finish());
        if !self.has(key) {
            if let Some((sign, colour)) = block.sign {
                let (width, height, bgra) = sign.draw(colour, scale);
                self.set(key, &[&Pixels { width, height, bgra }], true)?;
            } else {
                let laid = self.writer.lay(block, scale)?;
                let size = (laid.size.0 as f32, laid.size.1 as f32);
                let picture = Picture { size, text: true, laid: Some(laid), ..Default::default() };
                self.pictures.insert(key, picture);
            }
        }
        let picture = self.pictures.get_mut(&key).ok_or_else(Error::empty)?;
        picture.used = true;
        Ok((key, picture.size))
    }

    /// Lets go of every icon that is not wanted any more.
    pub fn keep_icons(&mut self, wanted: impl Fn(SpriteKey) -> bool) {
        self.keep(|key, picture| picture.text || wanted(key));
    }

    /// Lets go of every text that neither stands in `shown` nor was asked for since the last
    /// time. Call it at rest.
    pub fn tidy(&mut self, shown: &[Quad]) {
        for quad in shown {
            // What did not change was not drawn again, but still stands there.
            if let Look::Text(key) = quad.look
                && let Some(picture) = self.pictures.get_mut(&key)
            {
                picture.used = true;
            }
        }
        self.keep(|_, picture| !picture.text || take(&mut picture.used));
    }

    fn keep(&mut self, mut wanted: impl FnMut(SpriteKey, &mut Picture) -> bool) {
        let gone: Vec<_> = self.pictures.extract_if(|key, picture| !wanted(*key, picture)).collect();
        gone.into_iter().for_each(|(_, picture)| self.free(picture));
    }

    /// Lets go of its places, and of the sheet if it was the last one there.
    fn free(&mut self, gone: Picture) {
        if let Some(sheet) = self.sheets.iter_mut().find(|sheet| sheet.id == gone.sheet) {
            gone.spots.into_iter().for_each(|spot| sheet.shelves.free(spot));
        }
        self.sheets.retain(|sheet| !sheet.shelves.is_empty());
    }

    /// Puts the exact picture, and the large one if there is one, on the same sheet.
    fn set(&mut self, key: SpriteKey, pictures: &[&Pixels], text: bool) -> Result<()> {
        if let Some(old) = self.pictures.remove(&key) {
            self.free(old);
        }
        let (around, levels) = if text { (AROUND_TEXT, 1) } else { (AROUND_ICON, LEVELS) };
        let rooms: Vec<_> = pictures.iter().map(|p| (p.width + 2 * around, p.height + 2 * around)).collect();
        let mut fit = self.sheets.iter_mut().enumerate().filter(|(_, sheet)| sheet.levels == levels);
        let known = fit.find_map(|(n, sheet)| Some((n, places(&mut sheet.shelves, &rooms)?)));
        let (n, spots) = match known {
            Some(found) => found,
            None => {
                let wide = rooms.iter().map(|(w, _)| w.next_multiple_of(STEP)).fold(SHEET.0, u32::max);
                let tall = rooms.iter().map(|(_, h)| h.next_multiple_of(STEP)).sum::<u32>().max(SHEET.1);
                let (size, id) = ((wide, tall), self.next_sheet);
                let texture = self.device.texture(size, Levels::Empty(levels), false)?;
                let view = self.device.view(&texture)?;
                let mut shelves = Shelves::new(size);
                let spots = places(&mut shelves, &rooms).ok_or_else(Error::empty)?;
                self.sheets.push(Sheet { id, texture, view, size, levels, shelves });
                self.next_sheet += 1;
                (self.sheets.len() - 1, spots)
            }
        };
        let sheet = &self.sheets[n];
        let (wide, tall) = (sheet.size.0 as f32, sheet.size.1 as f32);
        let mut on = pictures.iter().zip(&spots).map(|(p, spot)| {
            self.write(sheet, p, *spot, around);
            let (l, t) = (spot.x + around, spot.y + around);
            [l as f32 / wide, t as f32 / tall, (l + p.width) as f32 / wide, (t + p.height) as f32 / tall]
        });
        let fine = on.next().unwrap_or_default();
        let (soft, size) = (on.next().unwrap_or(fine), pictures.first().map_or((0, 0), |p| (p.width, p.height)));
        let (sheet, size) = (sheet.id, (size.0 as f32, size.1 as f32));
        self.pictures.insert(key, Picture { sheet, spots, fine, soft, size, used: true, text, laid: None });
        Ok(())
    }

    /// Fills the whole spot, the space around the picture too: something else may have been
    /// there.
    fn write(&self, sheet: &Sheet, pixels: &Pixels, spot: Spot, around: u32) {
        let mut level = framed(pixels, spot, around);
        for n in 0..sheet.levels {
            if n > 0 {
                level = Pixels::half(level.width, level.height, &level.bgra);
            }
            let (l, t, from) = (spot.x >> n, spot.y >> n, level.bgra.as_ptr().cast());
            let to = D3D11_BOX { left: l, top: t, front: 0, right: l + level.width, bottom: t + level.height, back: 1 };
            // SAFETY: `bgra` holds all rows of the box, which lies on the sheet.
            unsafe { self.device.ctx.UpdateSubresource(&sheet.texture, n, Some(&to), from, level.width * 4, 0) }
        }
    }

    /// Draws the texts among `shown` that nobody saw so far, all at once: to begin takes
    /// longer than to write one.
    fn write_due<'a>(&mut self, shown: impl Iterator<Item = &'a Quad>) -> Result<()> {
        let mut due = Vec::new();
        for quad in shown {
            // One that cannot be drawn is gone, and laid out anew when asked for again.
            if let Look::Text(key) = quad.look
                && self.pictures.get(&key).is_some_and(|picture| picture.laid.is_some())
                && let Some(laid) = self.pictures.remove(&key).and_then(|picture| picture.laid)
            {
                due.push((key, laid));
            }
        }
        let (keys, laid): (Vec<_>, Vec<_>) = due.into_iter().unzip();
        for (key, pixels) in keys.into_iter().zip(self.writer.write(&laid)?) {
            self.set(key, &[&pixels], true)?;
        }
        Ok(())
    }

    /// Draws `quads` in their order into the bound target of `size`, within `area`. What has
    /// no picture yet is left out.
    pub(crate) fn draw(&mut self, size: (u32, u32), area: Rect, quads: &[Quad], scale: f32) -> Result<()> {
        let shown = quads.iter().filter(|quad| quad.alpha > 0.002 && reach(quad, scale).intersects(area));
        self.write_due(shown.clone())?;
        self.batch.clear();
        self.runs.clear();
        self.runs.push((0, None));
        for quad in shown {
            if self.batch.len() == MOST {
                break;
            }
            let (kind, radius, much, colour, key) = match quad.look {
                Look::Block { radius, colour: [r, g, b, a] } => (0.0, radius, 0.0, [r * a, g * a, b * a, a], None),
                Look::Plate { key, radius, strong, .. } => (7.0, radius, strong, [0.0; 4], Some(key)),
                Look::Icon(key) => (1.0, 0.0, 0.0, [0.0; 4], Some(key)),
                Look::Text(key) => (2.0, 0.0, 0.0, [0.0; 4], Some(key)),
                Look::Cover { key, radius } => (3.0, radius, 0.0, [0.0; 4], Some(key)),
                Look::Vial { level, colour } => (4.0, 0.0, level, colour, None),
                Look::Ring { level, colour, thick } => (9.0, thick, level, colour, None),
                Look::Drop { radius, colour } => (8.0, radius, 0.0, colour, None),
                Look::Field { radius, hue: [r, g, b] } => (5.0, radius, 0.0, [r, g, b, 1.0], None),
                Look::Hues { radius } => (6.0, radius, 0.0, [0.0; 4], None),
            };
            let clip = quad.clip.unwrap_or(EVERYWHERE);
            let mut one = Instance {
                rect: quad.rect,
                clip,
                colour,
                more: [kind, radius, much, quad.alpha],
                ..Default::default()
            };
            if let Some(key) = key {
                let Some(picture) = self.pictures.get_mut(&key) else { continue };
                picture.used = true;
                (one.fine, one.soft) = (picture.fine, picture.soft);
                if let Look::Icon(_) = quad.look {
                    let grown = (quad.rect[2] - quad.rect[0]) / picture.size.0 - 1.0;
                    one.more[2] = (grown.abs() / CHANGE_OVER).min(1.0);
                }
                // Neighbours on the same sheet, or on none, are drawn in one go.
                match self.runs.last_mut() {
                    Some((_, sheet)) if sheet.is_none_or(|sheet| sheet == picture.sheet) => {
                        *sheet = Some(picture.sheet)
                    }
                    _ => self.runs.push((0, Some(picture.sheet))),
                }
            }
            if let Look::Plate { under, .. } = quad.look {
                // Without one over it all of it is clear.
                let ([x, y], around) = under.unwrap_or(([0.0; 2], -1e4));
                one.fine = [x, y, around, 0.0];
            }
            self.batch.push(one);
            if let Some((count, _)) = self.runs.last_mut() {
                *count += 1;
            }
        }
        if self.batch.is_empty() {
            return Ok(());
        }
        let (w, h) = (size.0 as f32, size.1 as f32);
        self.pen.set(&[1.0 / w, 1.0 / h, scale, 0.0]);
        self.pen.take(Rect { l: 0, t: 0, r: size.0 as i32, b: size.1 as i32 }, area, &[None]);
        let ctx = &self.device.ctx;
        let (stride, offset) = (size_of::<Instance>() as u32, 0);
        // SAFETY: Only live objects of this device. The buffer holds `MOST` instances and the
        // batch is no longer than that.
        unsafe {
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            ctx.Map(&self.instances, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut mapped))?;
            std::ptr::copy_nonoverlapping(self.batch.as_ptr(), mapped.pData.cast(), self.batch.len());
            ctx.Unmap(&self.instances, 0);
            ctx.IASetVertexBuffers(0, 1, Some(&Some(self.instances.clone())), Some(&stride), Some(&offset));
            let mut first = 0;
            for (count, id) in &self.runs {
                let sheet = self.sheets.iter().find(|sheet| Some(sheet.id) == *id);
                ctx.PSSetShaderResources(0, Some(&[sheet.map(|sheet| sheet.view.clone())]));
                ctx.DrawInstanced(4, *count, 0, first);
                first += count;
            }
        }
        Ok(())
    }
}

/// A place for each of these, or for none.
fn places(shelves: &mut Shelves, rooms: &[(u32, u32)]) -> Option<Vec<Spot>> {
    let spots: Vec<Spot> = rooms.iter().map_while(|(w, h)| shelves.place(*w, *h)).collect();
    if spots.len() == rooms.len() {
        return Some(spots);
    }
    spots.into_iter().for_each(|spot| shelves.free(spot));
    None
}

/// The picture with clear space around it, as large as its spot.
fn framed(p: &Pixels, spot: Spot, around: u32) -> Pixels {
    let mut bgra = vec![0; (spot.w * spot.h * 4) as usize];
    for (y, row) in p.bgra.chunks_exact((p.width * 4) as usize).enumerate() {
        let at = (((y as u32 + around) * spot.w + around) * 4) as usize;
        bgra[at..at + row.len()].copy_from_slice(row);
    }
    Pixels { width: spot.w, height: spot.h, bgra }
}

/// Every pixel a quad may touch.
pub(crate) fn reach(quad: &Quad, scale: f32) -> Rect {
    // Icons have a shadow.
    let by = if let Look::Icon(_) = quad.look { 5.0 * scale } else { 1.0 };
    let all = Rect::around(quad.rect, by);
    quad.clip.map_or(all, |clip| all.within(Rect::around(clip, 0.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Align, help::device};

    #[test]
    fn nothing_of_the_neighbours_is_left_around_a_picture() {
        let two = Pixels { width: 2, height: 1, bgra: vec![9; 8] };
        let framed = framed(&two, Spot { x: 0, y: 0, w: 4, h: 3 }, 1);
        let at = |x: usize, y: usize| framed.bgra[(y * 4 + x) * 4];
        assert_eq!([at(0, 1), at(1, 1), at(2, 1), at(3, 1), at(1, 0), at(1, 2)], [0, 9, 9, 0, 0, 0]);
    }

    fn text(sprites: &mut Sprites, text: &str) -> SpriteKey {
        let line = TextLine { text: text.into(), size: 12.0, weight: 400, colour: [1.0; 4], symbol: false };
        let block = TextBlock { lines: vec![line], align: Align::Left, ..Default::default() };
        sprites.text(&block, 1.0).unwrap().0
    }

    #[test]
    fn letters_take_the_colour_of_the_user_and_those_with_one_of_their_own_keep_it() {
        let mut sprites = Sprites::new(&device()).unwrap();
        let key = |sprites: &mut Sprites, colour| {
            let line = TextLine { text: "14:20".into(), size: 12.0, weight: 400, colour, symbol: false };
            let sign = TextBlock { sign: Some((dock_core::signs::Sign::Tiles, colour)), ..Default::default() };
            let text = TextBlock { lines: vec![line], ..Default::default() };
            [text, sign].map(|block| sprites.text(&block, 1.0).unwrap().0)
        };
        let (soft, own) = ([INK[0], INK[1], INK[2], 0.5], [0.9, 0.7, 0.4, 1.0]);
        let before = [INK, soft, own].map(|colour| key(&mut sprites, colour));
        sprites.set_ink([1.0, 0.5, 0.7]);
        let after = [INK, soft, own].map(|colour| key(&mut sprites, colour));
        assert!((0..2).all(|n| before[0][n] != after[0][n] && before[1][n] != after[1][n]));
        assert_eq!(before[2], after[2]);
        // It is the same as if it had been asked for in that colour.
        assert_eq!(after[1], key(&mut sprites, [1.0, 0.5, 0.7, 0.5]));
        sprites.set_ink([INK[0], INK[1], INK[2]]);
        assert_eq!(before[0], key(&mut sprites, INK));
    }

    #[test]
    fn a_text_that_stands_there_is_kept_though_only_others_change() {
        let mut sprites = Sprites::new(&device()).unwrap();
        let (clock, old) = (text(&mut sprites, "14:20"), text(&mut sprites, "old"));
        let quad = Quad { rect: [0.0; 4], clip: None, alpha: 1.0, look: Look::Text(clock) };
        for _ in 0..3 {
            sprites.tidy(&[quad]);
        }
        assert!(sprites.has(clock) && !sprites.has(old));
    }

    /// Opening a page asks for a hundred texts, of which few may show.
    #[test]
    fn a_text_is_drawn_once_it_shows() {
        let mut sprites = Sprites::new(&device()).unwrap();
        let (shown, hidden) = (text(&mut sprites, "shown"), text(&mut sprites, "hidden"));
        assert!(sprites.sheets.is_empty());
        let quad = Quad { rect: [0.0, 0.0, 9.0, 9.0], clip: None, alpha: 1.0, look: Look::Text(shown) };
        let away = Quad { rect: [500.0, 0.0, 509.0, 9.0], look: Look::Text(hidden), ..quad };
        for _ in 0..2 {
            sprites.draw((100, 100), Rect { l: 0, t: 0, r: 100, b: 100 }, &[quad, away], 1.0).unwrap();
            let drawn = |key| sprites.pictures[&key].spots.len();
            assert_eq!((drawn(shown), drawn(hidden)), (1, 0));
        }
        // It keeps its size, and the caller need not ask again.
        assert!(sprites.has(hidden));
        let near = Quad { rect: [50.0, 0.0, 59.0, 9.0], ..away };
        sprites.draw((100, 100), Rect { l: 0, t: 0, r: 100, b: 100 }, &[near], 1.0).unwrap();
        assert_eq!(sprites.pictures[&hidden].spots.len(), 1);
    }

    /// A dock that runs for weeks must not keep a sheet for what is long gone.
    #[test]
    fn a_sheet_goes_with_its_last_picture() {
        let mut sprites = Sprites::new(&device()).unwrap();
        let icon = Pixels { width: 30, height: 30, bgra: vec![255; 3600] };
        sprites.set_icon(SpriteKey(1), &icon, None).unwrap();
        let all = (0..500).map(|n| Quad {
            rect: [0.0, 0.0, 9.0, 9.0],
            clip: None,
            alpha: 1.0,
            look: Look::Text(text(&mut sprites, &format!("number {n}"))),
        });
        let all: Vec<_> = all.collect();
        sprites.draw((100, 100), Rect { l: 0, t: 0, r: 100, b: 100 }, &all, 1.0).unwrap();
        assert!(sprites.sheets.len() > 1);
        // Asked for since the last time, so they stay once.
        sprites.tidy(&[]);
        assert_eq!(sprites.pictures.len(), 501);
        sprites.tidy(&[]);
        assert_eq!((sprites.pictures.len(), sprites.sheets.len()), (1, 1));
        sprites.keep_icons(|_| false);
        assert!(sprites.sheets.is_empty());
    }

    /// One as wide as the screen gets a sheet of its own.
    #[test]
    fn a_picture_larger_than_a_sheet_finds_room() {
        let mut sprites = Sprites::new(&device()).unwrap();
        let large = Pixels { width: 1500, height: 700, bgra: vec![1; 1500 * 700 * 4] };
        sprites.set_cover(SpriteKey(1), &large).unwrap();
        assert!(sprites.has(SpriteKey(1)));
    }

    /// Text lies on it and glass below it, so it must cover neither.
    #[test]
    fn a_drop_of_glass_lets_through_what_it_lies_on_and_catches_the_light_at_its_edge() {
        let device = device();
        let mut sprites = Sprites::new(&device).unwrap();
        let look = Look::Drop { radius: 14.0, colour: [0.2, 0.9, 0.6, 0.4] };
        let quad = Quad { rect: [10.0, 10.0, 130.0, 38.0], clip: None, alpha: 1.0, look };
        let pixels = crate::help::drawn(&device, (140, 48), |target| {
            // SAFETY: Live objects of this thread.
            unsafe { device.ctx.OMSetRenderTargets(Some(&[Some(target.clone())]), None) };
            sprites.draw((140, 48), Rect { l: 0, t: 0, r: 140, b: 48 }, &[quad], 1.0).unwrap();
        });
        let at = |x: usize, y: usize| -> [u8; 4] { std::array::from_fn(|i| pixels[(y * 140 + x) * 4 + i]) };
        let ([blue, green, red, alpha], top, low) = (at(70, 26), at(70, 10), at(70, 37));
        assert!((60..140).contains(&alpha), "{alpha}");
        assert!(green > red + 30 && green > blue && green <= alpha);
        // The light is above, and a little of it comes out below.
        assert!(top[2] > red + 40 && top[2] > low[2] && low[1] > green, "{top:?} {low:?} {red}");
        // Its corners are round, and nothing is beside it.
        assert_eq!((at(10, 10)[3], at(5, 26)[3]), (0, 0));
    }
}
