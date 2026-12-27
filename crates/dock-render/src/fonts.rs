//! Fits every font into the places that were made for the usual one.
//!
//! The usual fonts are written as they are. All others are measured once: how wide they run, how
//! far they reach up and down, and how far beside their place. They are then written in the size,
//! and on the line, at which nothing is cut off and nothing needs more room.

use std::collections::{HashMap, HashSet};

use dock_core::options::Font;
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::{BOOL, Error, HSTRING, Result, w},
};

/// Fonts are measured at this size.
const EM: f32 = 100.0;
/// How far the size may go from what is asked for.
const SMALLEST: f32 = 0.5;
const LARGEST: f32 = 1.2;
/// Less beside its place, as a share of the size, cannot be seen.
const UNSEEN: f32 = 0.03;

/// What stands on the dock, about as often as it does there.
const WORDS: &str = "Show new notifications on the dock, Wednesday 28 December, Icons & text. \
                     Hiện thông báo mới trên dock, chọn một ứng dụng để mở, cỡ chữ và khoảng cách.";
/// Whatever reaches far up or down.
const TALLEST: &str = "ẾỖẮẨŨÅÇQgjpqyự()|{}@/";
const LETTERS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789";
const VIETNAMESE: &str = "ăâđêôơưĂÂĐÊÔƠƯạảãàáặẳẵằắậẩẫầấẹẻẽèéệểễềếịỉĩìíọỏõòóộổỗồốợởỡờớụủũùúựửữừứỵỷỹỳý";

/// A family of fonts on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Family {
    pub font: Font,
    /// Whether it has every letter of Vietnamese. Those it lacks come from another font.
    pub viet: bool,
}

/// How a font is written so that it fits. Lengths are shares of the size that is asked for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Fit {
    pub size: f32,
    pub tall: f32,
    pub baseline: f32,
    /// Room on both sides for what reaches out of its place.
    pub side: f32,
}

#[derive(Clone)]
pub(crate) struct Face {
    pub family: HSTRING,
    pub from: Option<IDWriteFontCollection>,
    /// `None`: as it is.
    pub fit: Option<Fit>,
}

pub(crate) struct Fonts {
    dwrite: IDWriteFactory,
    all: Option<IDWriteFontCollection>,
    known: HashMap<Font, Face>,
    /// Those that are not there.
    pub lost: HashSet<Font>,
    /// Another number whenever something may look different under the same name.
    pub turn: u32,
}

/// Where the ink of a text is, seen from where its first letter stands on the line, and how wide
/// the text is.
struct Ink {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
    wide: f32,
}

fn all(dwrite: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    let mut all = None;
    // SAFETY: A valid output.
    unsafe { dwrite.GetSystemFontCollection(&mut all, true)? };
    all.ok_or_else(Error::empty)
}

fn find(all: &IDWriteFontCollection, name: &HSTRING) -> bool {
    let (mut at, mut there) = (0, BOOL(0));
    // SAFETY: Valid outputs.
    unsafe { all.FindFamilyName(name, &mut at, &mut there) }.is_ok() && there.as_bool()
}

/// Every font the dock can be read in, by name. Takes a while: ask for it beside the main loop.
pub fn families() -> Result<Vec<Family>> {
    // SAFETY: Plain calls on live objects with valid outputs.
    unsafe {
        let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let all = all(&dwrite)?;
        let one = |at| -> Result<Option<Family>> {
            let family = all.GetFontFamily(at)?;
            let (weight, stretch) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
            let font = family.GetFirstMatchingFont(weight, stretch, DWRITE_FONT_STYLE_NORMAL)?;
            let has = |letters: &str| {
                letters.chars().all(|letter| font.HasCharacter(letter as u32).is_ok_and(|has| has.as_bool()))
            };
            // Signs only, or letters of another script.
            if font.IsSymbolFont().as_bool() || !has(LETTERS) {
                return Ok(None);
            }
            let names = family.GetFamilyNames()?;
            let (mut at, mut there) = (0, BOOL(0));
            names.FindLocaleName(w!("en-us"), &mut at, &mut there)?;
            let at = if there.as_bool() { at } else { 0 };
            let mut name = vec![0; names.GetStringLength(at)? as usize + 1];
            names.GetString(at, &mut name)?;
            name.pop();
            Ok(Font::new(&String::from_utf16_lossy(&name)).map(|font| Family { font, viet: has(VIETNAMESE) }))
        };
        // One that is damaged takes only itself away.
        let mut list: Vec<_> = (0..all.GetFontFamilyCount()).filter_map(|at| one(at).ok().flatten()).collect();
        list.sort_by_cached_key(|family| family.font.family().to_lowercase());
        list.dedup_by(|a, b| a.font.is(&b.font));
        Ok(list)
    }
}

impl Fonts {
    pub fn new(dwrite: &IDWriteFactory) -> Self {
        Self { dwrite: dwrite.clone(), all: None, known: HashMap::new(), lost: HashSet::new(), turn: 0 }
    }

    /// Fonts came or went.
    pub fn renew(&mut self) {
        (self.all, self.turn) = (None, self.turn + 1);
        self.known.clear();
        self.lost.clear();
    }

    /// Whether this font was not there and is now: those of one user may come only after the
    /// dock has started.
    pub fn came(&self, font: &Font) -> bool {
        let there = |all: IDWriteFontCollection| find(&all, &HSTRING::from(font.family()));
        self.lost.contains(font) && all(&self.dwrite).is_ok_and(there)
    }

    /// This font cannot be written, whatever Windows says: the usual one stands in for it.
    pub fn give_up(&mut self, font: Font) {
        self.known.insert(font, plain(&Font::default()));
    }

    pub fn face(&mut self, font: &Font) -> Face {
        if let Some(face) = self.known.get(font) {
            return face.clone();
        }
        let face = if font.usual().is_some() { Ok(plain(font)) } else { self.measured(font) };
        let face = face.unwrap_or_else(|_| plain(&Font::default()));
        self.known.insert(font.clone(), face.clone());
        face
    }

    fn measured(&mut self, font: &Font) -> Result<Face> {
        let family = HSTRING::from(font.family());
        let from = match self.all.take() {
            Some(all) => all,
            None => all(&self.dwrite)?,
        };
        let from = self.all.insert(from).clone();
        if !find(&from, &family) {
            self.lost.insert(font.clone());
            return Err(Error::empty());
        }
        let (own, like) = (Face { family, from: Some(from), fit: None }, plain(&Font::default()));
        let ink = |face: &Face, weight, text: &str| self.ink(face, weight, text);
        // Half bold runs wider in some and not in others.
        let mut size = LARGEST;
        for weight in [DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_WEIGHT_SEMI_BOLD] {
            size = size.min(ink(&like, weight, WORDS)?.wide / ink(&own, weight, WORDS)?.wide.max(1.0));
        }
        // Small letters are as large as they were, if there is room.
        let small = |face: &Face| ink(face, DWRITE_FONT_WEIGHT_NORMAL, "x").map(|ink| -ink.top);
        size = size.min(small(&like)? / small(&own)?.max(1.0));
        let (usual, most) = (self.line(&like)?, ink(&own, DWRITE_FONT_WEIGHT_BOLD, TALLEST)?);
        let (up, down) = (-most.top / EM, most.bottom / EM);
        size = size.min(usual.0 / (up + down).max(0.1)).clamp(SMALLEST, LARGEST);
        // Capitals keep their middle, as far as nothing is cut off.
        let capital = |face: &Face| ink(face, DWRITE_FONT_WEIGHT_NORMAL, "H").map(|ink| -ink.top / EM);
        let middle = usual.1 - capital(&like)? / 2.0;
        let baseline = (middle + capital(&own)? * size / 2.0).min(usual.0 - down * size).max(up * size);
        let mut side = 0.0f32;
        for letter in LETTERS.chars() {
            let ink = ink(&own, DWRITE_FONT_WEIGHT_SEMI_BOLD, letter.encode_utf8(&mut [0; 4]))?;
            side = side.max(-ink.left / EM).max((ink.right - ink.wide) / EM);
        }
        let side = if side * size < UNSEEN { 0.0 } else { side * size };
        Ok(Face { fit: Some(Fit { size, tall: usual.0, baseline, side }), ..own })
    }

    fn laid(&self, face: &Face, weight: DWRITE_FONT_WEIGHT, text: &str) -> Result<IDWriteTextLayout> {
        let (style, stretch) = (DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
        let text: Vec<u16> = text.encode_utf16().collect();
        // SAFETY: Valid arguments.
        unsafe {
            let format = self.dwrite.CreateTextFormat(
                &face.family,
                face.from.as_ref(),
                weight,
                style,
                stretch,
                EM,
                w!("vi-VN"),
            )?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            self.dwrite.CreateTextLayout(&text, &format, 0.0, 0.0)
        }
    }

    /// How tall a line is, and how far down in it the letters stand.
    fn line(&self, face: &Face) -> Result<(f32, f32)> {
        let layout = self.laid(face, DWRITE_FONT_WEIGHT_NORMAL, "x")?;
        let (mut line, mut count) = ([DWRITE_LINE_METRICS::default()], 0);
        // SAFETY: Valid outputs.
        unsafe { layout.GetLineMetrics(Some(&mut line), &mut count)? };
        Ok((line[0].height / EM, line[0].baseline / EM))
    }

    fn ink(&self, face: &Face, weight: DWRITE_FONT_WEIGHT, text: &str) -> Result<Ink> {
        let layout = self.laid(face, weight, text)?;
        let (mut about, mut line, mut count) = (DWRITE_TEXT_METRICS::default(), [DWRITE_LINE_METRICS::default()], 0);
        // SAFETY: Valid outputs. The box of the layout has no size, so that all ink is outside.
        unsafe {
            let over = layout.GetOverhangMetrics()?;
            layout.GetMetrics(&mut about)?;
            layout.GetLineMetrics(Some(&mut line), &mut count)?;
            let baseline = line[0].baseline;
            let (left, top) = (-over.left, -over.top - baseline);
            Ok(Ink { left, top, right: over.right, bottom: over.bottom - baseline, wide: about.width })
        }
    }
}

fn plain(font: &Font) -> Face {
    Face { family: HSTRING::from(font.family()), from: None, fit: None }
}
