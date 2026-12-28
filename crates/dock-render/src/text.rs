//! Turns text into pictures. Runs only when a text changes.

use std::collections::HashMap;

use dock_core::{options::Font, signs::Sign};
use dock_system::gpu::Pixels;
use windows::{
    Win32::{
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Imaging::*,
        },
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    },
    core::{Error, HSTRING, Interface, Result, w},
};
use windows_numerics::Vector2;

use crate::fonts::{Face, Fonts};

/// The colour of letters and signs. `Sprites::set_ink` puts that of the user in its place.
pub const INK: [f32; 4] = [0.957, 0.973, 0.969, 1.0];

/// One line in one look.
#[derive(Clone, Debug, PartialEq)]
pub struct TextLine {
    pub text: String,
    /// At 96 dpi.
    pub size: f32,
    /// 400 is regular, 600 is half bold.
    pub weight: u16,
    pub colour: [f32; 4],
    /// Whether it is a sign from the icon font of Windows.
    pub symbol: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Align {
    #[default]
    Left,
    Middle,
    Right,
}

/// Lines below each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextBlock {
    pub lines: Vec<TextLine>,
    pub align: Align,
    /// At 96 dpi. Longer lines end in an ellipsis.
    pub widest: Option<f32>,
    /// Stands there instead of the lines, in this colour.
    pub sign: Option<(Sign, [f32; 4])>,
    /// Written in this font instead of the one of the dock.
    pub font: Option<Font>,
}

/// So many texts are written on one paper, below each other.
const TOGETHER: usize = 24;
/// Larger paper, in pixels, is not kept.
const KEPT: u32 = 512 * 512;

/// So many ways to write are kept: about what the dock, a page of settings and Start need.
const FORMATS: usize = 64;
/// No line is as wide as that.
const WIDEST: f32 = 1.0e5;
/// How much smaller a line may become to fit.
const SMALLEST: f32 = 0.65;

pub(crate) struct Writer {
    d2d: ID2D1Factory,
    dwrite: IDWriteFactory,
    wic: IWICImagingFactory,
    pub font: Font,
    fonts: Fonts,
    /// By font (none is the icon font), size and weight. To make one takes longer than to
    /// lay out a line with it.
    formats: HashMap<(Option<Font>, u32, u16), Format>,
    /// All digits equally wide.
    even: IDWriteTypography,
    /// The same, and none closer to the next than to any other.
    apart: IDWriteTypography,
    /// Every picture is drawn here: to make one takes longer than to write on it.
    paper: Option<Paper>,
}

struct Paper {
    bitmap: IWICBitmap,
    target: ID2D1RenderTarget,
    ink: ID2D1SolidColorBrush,
    size: (u32, u32),
}

/// A text that is laid out: how large it is, and where its lines begin.
pub(crate) struct Laid {
    lines: Vec<(Line, [f32; 4], Vector2)>,
    pub size: (u32, u32),
}

/// How a font is written in one size and weight, in pixels.
#[derive(Clone)]
struct Format {
    format: IDWriteTextFormat,
    /// How much each digit needs to be as wide as the widest, if they have to be told.
    digits: Option<[f32; 10]>,
    /// Room on both sides for what reaches out of its place.
    side: f32,
}

struct Line {
    layout: IDWriteTextLayout,
    /// With the room on both sides.
    width: f32,
    side: f32,
    height: f32,
    baseline: f32,
}

impl Writer {
    /// The calling thread needs COM.
    pub fn new() -> Result<Self> {
        // SAFETY: Plain calls that make objects.
        unsafe {
            let dwrite: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let (even, apart) = (dwrite.CreateTypography()?, dwrite.CreateTypography()?);
            let digits = DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 };
            even.AddFontFeature(digits)?;
            apart.AddFontFeature(digits)?;
            apart.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_KERNING, parameter: 0 })?;
            Ok(Self {
                d2d: D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                fonts: Fonts::new(&dwrite),
                dwrite,
                wic: CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?,
                font: Font::default(),
                formats: HashMap::new(),
                even,
                apart,
                paper: None,
            })
        }
    }

    /// Fonts came or went: all of them are looked at anew.
    pub fn renew_fonts(&mut self) {
        self.fonts.renew();
        self.formats.clear();
    }

    /// Whether the font of the dock was not there and is now.
    pub fn font_came(&self) -> bool {
        self.fonts.came(&self.font)
    }

    /// Another number whenever a text may look different in the same font.
    pub fn turn(&self) -> u32 {
        self.fonts.turn
    }

    /// `scale` is 1 at 96 dpi. For a block without a sign.
    pub fn lay(&mut self, block: &TextBlock, scale: f32) -> Result<Laid> {
        let widest = block.widest.map_or(4096.0, |w| w * scale);
        let lines = block
            .lines
            .iter()
            .map(|line| self.line(line, block.font.as_ref(), widest, scale))
            .collect::<Result<Vec<_>>>()?;
        let width = lines.iter().fold(1.0f32, |w, line| w.max(line.width)).ceil();
        let mut y = 0.0;
        let lines = lines.into_iter().zip(&block.lines).map(|(line, about)| {
            let x = match block.align {
                Align::Left => 0.0,
                Align::Middle => (width - line.width) / 2.0,
                Align::Right => width - line.width,
            };
            // Letters stand on a whole pixel, or they would look soft.
            let at = Vector2 { X: (x + line.side).floor(), Y: (y + line.baseline).round() - line.baseline };
            y += line.height;
            (line, about.colour, at)
        });
        Ok(Laid { lines: lines.collect(), size: (width as u32, y.ceil().max(1.0) as u32) })
    }

    /// The pictures of these texts.
    pub fn write(&mut self, all: &[Laid]) -> Result<Vec<Pixels>> {
        let mut pictures = Vec::with_capacity(all.len());
        for some in all.chunks(TOGETHER) {
            let sizes: Vec<_> = some.iter().map(|laid| laid.size).collect();
            pictures.extend(self.pictures(&sizes, |paper, n, top| {
                for (line, colour, at) in &some[n].lines {
                    paper.write(line, Vector2 { X: at.X, Y: at.Y + top }, *colour);
                }
            })?);
        }
        Ok(pictures)
    }

    /// How wide a line is at 96 dpi, spaces at its end included.
    pub fn width(&mut self, line: &TextLine, scale: f32) -> Result<f32> {
        Ok(self.line(line, None, WIDEST, scale)?.width / scale)
    }

    /// Stands in for an icon: the first letter of `name` on a coloured tile that leaves as
    /// much room around it as icons do.
    pub fn letter(&mut self, name: &str, side: u32) -> Result<Pixels> {
        const TILES: [[f32; 3]; 6] = [
            [0.16, 0.42, 0.44],
            [0.45, 0.30, 0.20],
            [0.24, 0.34, 0.55],
            [0.42, 0.24, 0.40],
            [0.28, 0.42, 0.24],
            [0.38, 0.36, 0.22],
        ];
        let text: String = name.trim().chars().next().unwrap_or('?').to_uppercase().collect();
        let [r, g, b] = TILES[name.bytes().map(usize::from).sum::<usize>() % TILES.len()];
        let (full, edge) = (side as f32, side as f32 / 16.0);
        let about = TextLine { text, size: full * 0.5, weight: 600, colour: [1.0, 1.0, 1.0, 0.95], symbol: false };
        let line = self.line(&about, None, full, 1.0)?;
        let mut pictures = self.pictures(&[(side, side)], |paper, _, _| {
            let rect = D2D_RECT_F { left: edge, top: edge, right: full - edge, bottom: full - edge };
            let tile = D2D1_ROUNDED_RECT { rect, radiusX: full * 0.2, radiusY: full * 0.2 };
            // SAFETY: Only live objects between the target's begin and end.
            unsafe { paper.target.FillRoundedRectangle(&tile, paper.dipped([r, g, b, 1.0])) };
            let at = Vector2 { X: (full - line.width) / 2.0 + line.side, Y: ((full - line.height) / 2.0).round() };
            paper.write(&line, at, about.colour);
        })?;
        pictures.pop().ok_or_else(Error::empty)
    }

    /// Whatever `draw` puts on empty pictures of these sizes. It is told which one it is, and
    /// how far down that one begins.
    fn pictures(&mut self, sizes: &[(u32, u32)], draw: impl Fn(&Paper, usize, f32)) -> Result<Vec<Pixels>> {
        let (w, h) = sizes.iter().fold((0, 0), |(w, h), size| (size.0.max(w), size.1 + h));
        // Taken out, so that paper on which something went wrong is not used again.
        let paper = match self.paper.take() {
            Some(paper) if paper.size.0 >= w && paper.size.1 >= h => paper,
            old => {
                let (wide, tall) = old.map_or((512, 64), |paper| paper.size);
                self.paper(wide.max(w), tall.max(h))?
            }
        };
        let tops = sizes.iter().scan(0, |next, size| Some(std::mem::replace(next, *next + size.1)));
        // SAFETY: Only live objects.
        unsafe {
            paper.target.BeginDraw();
            for (n, ((w, h), top)) in sizes.iter().zip(tops.clone()).enumerate() {
                let (top, bottom) = (top as f32, (top + h) as f32);
                let room = D2D_RECT_F { left: 0.0, top, right: *w as f32, bottom };
                paper.target.PushAxisAlignedClip(&room, D2D1_ANTIALIAS_MODE_ALIASED);
                paper.target.Clear(None);
                draw(&paper, n, top);
                paper.target.PopAxisAlignedClip();
            }
            paper.target.EndDraw(None, None)?;
        }
        let mut pictures = Vec::with_capacity(sizes.len());
        for ((width, height), top) in sizes.iter().copied().zip(tops) {
            let mut bgra = vec![0; (width * height * 4) as usize];
            let from = WICRect { X: 0, Y: top as i32, Width: width as i32, Height: height as i32 };
            // SAFETY: `bgra` holds all rows of the part that is copied, which lies on the paper.
            unsafe { paper.bitmap.CopyPixels(&from, width * 4, &mut bgra)? };
            pictures.push(Pixels { width, height, bgra });
        }
        self.paper = Some(paper).filter(|paper| paper.size.0 * paper.size.1 <= KEPT);
        Ok(pictures)
    }

    fn paper(&self, w: u32, h: u32) -> Result<Paper> {
        let format = DXGI_FORMAT_B8G8R8A8_UNORM;
        let about = D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        // SAFETY: Plain calls on live objects.
        unsafe {
            let bitmap = self.wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnDemand)?;
            let target = self.d2d.CreateWicBitmapRenderTarget(&bitmap, &about)?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let ink = target.CreateSolidColorBrush(&D2D1_COLOR_F::default(), None)?;
            Ok(Paper { bitmap, target, ink, size: (w, h) })
        }
    }

    fn format(&mut self, line: &TextLine, font: Option<&Font>, scale: f32) -> Result<Format> {
        let (font, size) = ((!line.symbol).then(|| font.unwrap_or(&self.font).clone()), line.size * scale);
        let key = (font, size.to_bits(), line.weight);
        if let Some(known) = self.formats.get(&key) {
            return Ok(known.clone());
        }
        let signs = || Face { family: HSTRING::from("Segoe Fluent Icons"), from: None, fit: None };
        let face = key.0.as_ref().map_or_else(signs, |font| self.fonts.face(font));
        let (weight, style) = (DWRITE_FONT_WEIGHT(line.weight.into()), DWRITE_FONT_STYLE_NORMAL);
        let (stretch, own) = (DWRITE_FONT_STRETCH_NORMAL, size * face.fit.map_or(1.0, |fit| fit.size));
        // SAFETY: Valid arguments.
        let format = unsafe {
            let from = face.from.as_ref();
            let format = self.dwrite.CreateTextFormat(&face.family, from, weight, style, stretch, own, w!("vi-VN"))?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            if let Some(fit) = face.fit {
                let (tall, baseline) = (fit.tall * size, fit.baseline * size);
                format.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, tall, baseline)?;
            }
            let dots = self.dwrite.CreateEllipsisTrimmingSign(&format)?;
            let trimming = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() };
            format.SetTrimming(&trimming, &dots)?;
            format
        };
        let digits = if face.fit.is_some() { self.digits(&format)? } else { None };
        let format = Format { format, digits, side: face.fit.map_or(0.0, |fit| (fit.side * size).ceil()) };
        if self.formats.len() >= FORMATS {
            self.formats.clear();
        }
        self.formats.insert(key, format.clone());
        Ok(format)
    }

    /// How much each digit needs to be as wide as the widest. Many fonts have none that are.
    fn digits(&self, format: &IDWriteTextFormat) -> Result<Option<[f32; 10]>> {
        let text: Vec<u16> = "0123456789".encode_utf16().collect();
        let (mut each, mut count) = ([DWRITE_CLUSTER_METRICS::default(); 10], 0);
        // SAFETY: Valid arguments and outputs.
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&text, format, 1.0e5, 4096.0)?;
            layout.SetTypography(&self.apart, DWRITE_TEXT_RANGE { startPosition: 0, length: 10 })?;
            // Digits that melt together are none that can be told apart.
            layout.GetClusterMetrics(Some(&mut each), &mut count)?;
        }
        let most = each.iter().fold(0.0f32, |most, digit| most.max(digit.width));
        let lacks = each.map(|digit| most - digit.width);
        Ok((count == 10 && lacks.iter().any(|lack| *lack > 0.001)).then_some(lacks))
    }

    fn line(&mut self, line: &TextLine, font: Option<&Font>, widest: f32, scale: f32) -> Result<Line> {
        self.fitted(line, font, widest, scale).or_else(|_| {
            // Its file is damaged, or gone since. The dock goes on in the usual one.
            self.fonts.give_up(font.unwrap_or(&self.font).clone());
            self.formats.clear();
            self.fitted(line, font, widest, scale)
        })
    }

    /// A line that would end in dots in this font only becomes a little smaller instead.
    fn fitted(&mut self, line: &TextLine, font: Option<&Font>, widest: f32, scale: f32) -> Result<Line> {
        let usual = Font::default();
        if widest < WIDEST && !line.symbol && *font.unwrap_or(&self.font) != usual {
            let whole = self.lay_line(line, font, WIDEST, scale, 1.0)?;
            if whole.width > widest && self.lay_line(line, Some(&usual), WIDEST, scale, 1.0)?.width <= widest {
                // The room on both sides becomes smaller with it.
                let side = (whole.side * widest / whole.width).ceil();
                let by = (widest - 2.0 * side) / (whole.width - 2.0 * whole.side);
                // A little less, as what it takes is rounded.
                return self.lay_line(line, font, widest, scale, (by * 0.995).max(SMALLEST));
            }
        }
        self.lay_line(line, font, widest, scale, 1.0)
    }

    /// `by`: how much smaller than usual.
    fn lay_line(&mut self, line: &TextLine, font: Option<&Font>, widest: f32, scale: f32, by: f32) -> Result<Line> {
        let Format { format, digits, side } = self.format(line, font, scale)?;
        let text: Vec<u16> = line.text.encode_utf16().collect();
        // Pictures and the like come from another font.
        let side = if line.text.contains(char::is_alphanumeric) { (side * by).ceil() } else { 0.0 };
        let widest = (widest - 2.0 * side).max(1.0);
        // SAFETY: Valid arguments and outputs; a line of text has at least one line.
        unsafe {
            let layout = self.dwrite.CreateTextLayout(&text, &format, widest, 4096.0)?;
            if !line.symbol && line.text.contains(|c: char| c.is_ascii_digit()) {
                // Else what counts would twitch, and the bar with it.
                let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
                layout.SetTypography(if digits.is_some() { &self.apart } else { &self.even }, all)?;
                if let Some(lacks) = digits {
                    let layout: IDWriteTextLayout1 = layout.cast()?;
                    for (n, unit) in text.iter().enumerate() {
                        let Some(lack) = unit.checked_sub(48).and_then(|digit| lacks.get(usize::from(digit))) else {
                            continue;
                        };
                        let one = DWRITE_TEXT_RANGE { startPosition: n as u32, length: 1 };
                        layout.SetCharacterSpacing(by * lack / 2.0, by * lack / 2.0, 0.0, one)?;
                    }
                }
            }
            if by < 1.0 {
                let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
                layout.SetFontSize(format.GetFontSize() * by, all)?;
            }
            let mut about = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut about)?;
            let (mut first, mut count) = ([DWRITE_LINE_METRICS::default(); 4], 0);
            // A text of more lines than that is an error, but the first ones are there.
            let _ = layout.GetLineMetrics(Some(&mut first), &mut count);
            let width = about.widthIncludingTrailingWhitespace.min(widest) + 2.0 * side;
            Ok(Line { layout, width, side, height: about.height, baseline: first[0].baseline })
        }
    }
}

impl Paper {
    /// The ink in this colour.
    fn dipped(&self, [r, g, b, a]: [f32; 4]) -> &ID2D1SolidColorBrush {
        // SAFETY: A live object.
        unsafe { self.ink.SetColor(&D2D1_COLOR_F { r, g, b, a }) };
        &self.ink
    }

    fn write(&self, line: &Line, at: Vector2, colour: [f32; 4]) {
        let ink = self.dipped(colour);
        // SAFETY: Only live objects, between the target's begin and end.
        unsafe { self.target.DrawTextLayout(at, &line.layout, ink, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT) };
    }
}

#[cfg(test)]
mod tests {
    use dock_core::options::Usual;

    use super::*;
    use crate::{fonts::families, help::com};

    fn block(texts: &[&str], widest: Option<f32>) -> TextBlock {
        let line =
            |t: &&str| TextLine { text: t.to_string(), size: 13.0, weight: 600, colour: [1.0; 4], symbol: false };
        TextBlock { lines: texts.iter().map(line).collect(), align: Align::Right, widest, ..Default::default() }
    }

    fn drawn(writer: &mut Writer, scale: f32, block: &TextBlock) -> Pixels {
        let laid = writer.lay(block, scale).unwrap();
        writer.write(&[laid]).unwrap().remove(0)
    }

    #[test]
    fn an_app_without_an_icon_gets_its_first_letter() {
        com();
        let mut writer = Writer::new().unwrap();
        let at = |p: &Pixels, x: usize, y: usize| p.bgra[(y * p.width as usize + x) * 4 + 3];
        let zalo = writer.letter("zalo", 34).unwrap();
        assert_eq!((zalo.width, zalo.height), (34, 34));
        assert_eq!((at(&zalo, 0, 0), at(&zalo, 17, 5)), (0, 255));
        assert!(zalo.bgra.chunks(4).any(|p| p[..3].iter().all(|c| *c > 220)));
        assert_ne!(zalo, writer.letter("azlo", 34).unwrap());
        assert!(writer.letter("", 34).is_ok());
    }

    #[test]
    fn every_usual_font_is_there_and_can_write_vietnamese() {
        com();
        let mut writer = Writer::new().unwrap();
        let mut fonts = None;
        // SAFETY: Valid outputs.
        unsafe { writer.dwrite.GetSystemFontCollection(&mut fonts, false).unwrap() };
        let fonts = fonts.unwrap();
        let mut seen = Vec::new();
        for font in Usual::ALL.iter().map(|usual| Font::from(*usual)) {
            let (mut at, mut exists) = (0, false.into());
            // SAFETY: Valid outputs; the family is asked for only if it exists.
            unsafe {
                fonts.FindFamilyName(&HSTRING::from(font.family()), &mut at, &mut exists).unwrap();
                assert!(exists.as_bool(), "{font:?}");
                let family = fonts.GetFontFamily(at).unwrap();
                let (weight, stretch) = (DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL);
                let face = family.GetFirstMatchingFont(weight, stretch, DWRITE_FONT_STYLE_NORMAL).unwrap();
                let mut all = true;
                for letter in "ăâđêôơưĂÂĐÊÔƠƯạảãàáặẳẵằắậẩẫầấẹẻẽèéệểễềếịỉĩìíọỏõòóộổỗồốợởỡờớụủũùúựửữừứỵỷỹỳý".chars()
                {
                    all &= face.HasCharacter(letter as u32).unwrap().as_bool();
                }
                assert!(all, "{font:?}");
            }
            writer.font = font.clone();
            let picture = drawn(&mut writer, 1.0, &block(&["Tiếng Việt"], None));
            assert!(!seen.contains(&picture), "{font:?} looks like another one");
            seen.push(picture);
        }
    }

    #[test]
    fn a_space_at_the_end_moves_the_caret() {
        com();
        let mut writer = Writer::new().unwrap();
        let mut width = |text| writer.width(&block(&[text], None).lines[0], 1.5).unwrap();
        assert!(width("đường ") > width("đường") + 1.0 && width("") == 0.0);
    }

    /// Else the bar would get wider and narrower with every second.
    #[test]
    fn all_times_are_equally_wide() {
        com();
        let mut writer = Writer::new().unwrap();
        for font in families().unwrap().into_iter().map(|family| family.font) {
            writer.font = font.clone();
            let mut width = |text| writer.width(&block(&[text], None).lines[0], 1.0).unwrap();
            let (thin, fat) = (width("11:11:11"), width("08:48:06"));
            assert!((thin - fat).abs() < 0.01, "{font:?}: {thin} {fat}");
        }
    }

    /// Else its picture would cut letters off, or push the lines around it away.
    #[test]
    fn every_font_stays_in_the_place_of_the_usual_one() {
        com();
        let mut writer = Writer::new().unwrap();
        let (mut wrong, all) = (Vec::new(), families().unwrap());
        for text in ["fjgQyÇ", "ẾỖẤỰ gạch", "Jfy|", "Thứ Hai, 28/12", "12:48"] {
            for (weight, scale) in [(400, 1.0), (600, 1.25), (700, 2.0)] {
                let mut block = block(&[text], None);
                block.lines[0].weight = weight;
                writer.font = Font::default();
                let usual = writer.lay(&block, scale).unwrap().size.1;
                for font in all.iter().map(|family| &family.font).filter(|font| font.usual().is_none()) {
                    writer.font = font.clone();
                    let laid = writer.lay(&block, scale).unwrap();
                    if laid.size.1 != usual {
                        wrong.push(format!("{font:?} \"{text}\" {weight}: {} tall, not {usual}", laid.size.1));
                    }
                    // SAFETY: A live object.
                    let over = unsafe { laid.lines[0].0.layout.GetOverhangMetrics() }.unwrap();
                    // SAFETY: A live object.
                    let (wide, tall) =
                        unsafe { (laid.lines[0].0.layout.GetMaxWidth(), laid.lines[0].0.layout.GetMaxHeight()) };
                    let at = laid.lines[0].2;
                    let ink = [
                        at.X - over.left,
                        at.Y - over.top,
                        at.X + wide + over.right - laid.size.0 as f32,
                        at.Y + tall + over.bottom - laid.size.1 as f32,
                    ];
                    // Less than half a pixel is only the soft rim of a letter.
                    if ink[0] < -0.6 || ink[1] < -0.6 || ink[2] > 0.6 || ink[3] > 0.6 {
                        wrong.push(format!("{font:?} \"{text}\" {weight} at {scale}: {ink:.1?}"));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    fn comic_sans() -> Font {
        Font::new("Comic Sans MS").unwrap()
    }

    #[test]
    fn a_font_that_cannot_be_written_gives_way_to_the_usual_one() {
        com();
        let mut writer = Writer::new().unwrap();
        let about = block(&["Tiếng Việt 12"], None);
        let usual = drawn(&mut writer, 1.0, &about);
        writer.font = comic_sans();
        let comic = drawn(&mut writer, 1.0, &about);
        assert_ne!(comic, usual);
        writer.fonts.give_up(comic_sans());
        writer.formats.clear();
        assert_eq!(drawn(&mut writer, 1.0, &about), usual);
        // It is looked for again once Windows has other fonts.
        let turn = writer.turn();
        writer.renew_fonts();
        assert_eq!(drawn(&mut writer, 1.0, &about), comic);
        assert_ne!(writer.turn(), turn);
    }

    #[test]
    fn a_font_that_is_not_there_is_waited_for() {
        com();
        let mut writer = Writer::new().unwrap();
        let about = block(&["Tiếng Việt 12"], None);
        let usual = drawn(&mut writer, 1.0, &about);
        writer.font = Font::new("No Such Font").unwrap();
        assert_eq!(drawn(&mut writer, 1.0, &about), usual);
        assert!(writer.fonts.lost.contains(&writer.font) && !writer.font_came());
        // As if it had not been there at the start.
        writer.font = comic_sans();
        assert!(!writer.font_came());
        writer.fonts.lost.insert(comic_sans());
        assert!(writer.font_came());
        writer.renew_fonts();
        assert!(!writer.font_came());
    }

    /// Else changing the font would cut words off.
    #[test]
    fn a_line_that_fits_in_the_usual_font_fits_in_every_other() {
        com();
        let mut writer = Writer::new().unwrap();
        for text in ["Chụp màn hình", "888 GB trống", "RAM", "20:29"] {
            let about = block(&[text], None);
            writer.font = Font::default();
            let room = writer.width(&about.lines[0], 1.0).unwrap().ceil();
            for font in families().unwrap().into_iter().map(|family| family.font) {
                writer.font = font.clone();
                let line = writer.line(&about.lines[0], None, room, 1.0).unwrap();
                let (mut lines, mut count) = ([DWRITE_LINE_METRICS::default()], 0);
                // SAFETY: Valid outputs.
                unsafe { line.layout.GetLineMetrics(Some(&mut lines), &mut count).unwrap() };
                assert!(!lines[0].isTrimmed.as_bool() && line.width <= room, "{font:?} \"{text}\"");
            }
        }
    }

    #[test]
    fn text_becomes_a_picture_that_fits_it() {
        com();
        let mut writer = Writer::new().unwrap();
        let one = drawn(&mut writer, 1.0, &block(&["Tiếng Việt"], None));
        assert!(one.bgra.iter().any(|b| *b > 200));
        assert!((50..90).contains(&one.width) && (15..22).contains(&one.height), "{}x{}", one.width, one.height);
        let two = drawn(&mut writer, 1.0, &block(&["Tiếng Việt", "24/12"], None));
        assert!(two.width == one.width && two.height > one.height * 2 - 2);
        let cut = drawn(&mut writer, 1.0, &block(&["Một tên cửa sổ rất dài"], Some(60.0)));
        assert_eq!(cut.width.min(60), cut.width);
        assert_eq!(drawn(&mut writer, 1.0, &block(&[""], None)).width, 1);
        // Nothing of the others is left on the paper.
        assert_eq!(drawn(&mut writer, 1.0, &block(&["Tiếng Việt"], None)), one);
        assert_eq!(drawn(&mut writer, 9.0, &block(&["Tiếng Việt"], None)).bgra[3], 0);
    }
}
