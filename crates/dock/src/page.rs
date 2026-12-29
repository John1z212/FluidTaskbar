//! What a bubble holds: parts with a place, a face and what a click on them does. Lengths are
//! in units of 1/96 inch, measured from the page's corner.

use std::{
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    rc::Rc,
};

use dock_core::{WindowId, apps::AppKey, row::ItemKey, scenery::Show, signs::Sign, zones::Block};
use dock_render::{Align, SpriteKey, TextBlock, TextLine};

use crate::content::Content;

pub use dock_render::INK;

pub const SOFT: [f32; 4] = [INK[0], INK[1], INK[2], 0.77];
pub const LINE: [f32; 4] = [1.0, 1.0, 1.0, 0.14];
/// Letters on something bright.
pub const DEEP: [f32; 4] = [0.04, 0.07, 0.07, 1.0];
/// Something that stands out, and letters on it.
pub const BRASS: [f32; 4] = [0.886, 0.722, 0.420, 1.0];
pub const DARK: [f32; 4] = [0.2, 0.149, 0.039, 1.0];
/// What a button lies on, and the line a knob runs along.
pub const FILL: [f32; 4] = [1.0, 1.0, 1.0, 0.08];
pub const GROOVE: [f32; 4] = [1.0, 1.0, 1.0, 0.16];

/// Names a part of a page. A part with the same name on the next page flies from its old
/// place to the new one.
pub type PartId = u64;

pub fn id(what: impl Hash) -> PartId {
    let mut hasher = DefaultHasher::new();
    what.hash(&mut hasher);
    hasher.finish()
}

/// What becomes of the bubble once something was done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Then {
    /// It stays, and its page is made again.
    Stay,
    /// It closes, and the window that was in use gets the keyboard back.
    Close,
    /// It closes, and something else comes to the front by itself.
    Leave,
}

/// Measures a text of a size and weight, in units of 1/96 inch.
pub type Width<'a> = &'a mut dyn FnMut(&str, f32, u16) -> f32;
pub type Does = Rc<dyn Fn(&mut Content) -> Then>;
/// Hears how far along its way and how far down a slider is, from 0 to 1, and whether it was
/// let go of.
pub type Sets = Rc<dyn Fn(&mut Content, [f32; 2], bool)>;

#[derive(Clone, Debug, PartialEq)]
pub enum Face {
    /// Only takes clicks.
    Area,
    Icon(AppKey),
    Text(TextBlock),
    Block {
        radius: f32,
        colour: [f32; 4],
    },
    /// A drop of coloured glass, see `Look`.
    Drop {
        radius: f32,
        colour: [f32; 4],
    },
    /// The live picture of a window.
    Window(WindowId),
    /// A small screen that plays a way of Alt+Tab or Win+Tab.
    Sample(Show),
    /// A picture with round corners.
    Cover {
        key: SpriteKey,
        radius: f32,
    },
    /// A picture as it is, with a faint shadow, as an icon has.
    Picture(SpriteKey),
    /// A little glass tube, from empty at 0 to full at 1.
    Vial {
        level: f32,
        colour: [f32; 4],
    },
    /// See `Look`.
    Ring {
        level: f32,
        colour: [f32; 4],
        thick: f32,
    },
    /// See `Look`.
    Field {
        radius: f32,
        hue: [f32; 3],
    },
    Hues {
        radius: f32,
    },
}

/// What can be dragged from a page.
#[derive(Clone, Debug, PartialEq)]
pub enum Grip {
    /// The app or the small icon.
    Item(ItemKey),
    /// What stands on the dock, to another place in the list of it.
    Block(Block),
}

/// Something that is set by dragging from `from` to `to`.
#[derive(Clone)]
pub struct Slide {
    pub from: f32,
    pub to: f32,
    /// How far along it is, and how far a key moves it.
    pub at: f32,
    pub step: f32,
    /// From where to where it also goes down, and how far down it is.
    pub down: Option<(f32, f32, f32)>,
    pub sets: Sets,
}

#[derive(Clone)]
pub struct Part {
    pub id: PartId,
    /// Left, top, right, bottom.
    pub rect: [f32; 4],
    pub face: Face,
    pub click: Option<Does>,
    pub right: Option<Does>,
    /// The letter on the keyboard that clicks it, a small one.
    pub letter: Option<char>,
    /// Which of the page's `views` it moves with.
    pub scrolls: Option<usize>,
    pub drag: Option<Grip>,
    /// The files that can be dragged to another program from here.
    pub carries: Option<Vec<PathBuf>>,
    pub slide: Option<Slide>,
    /// Whether it is in its new place at once.
    pub jumps: bool,
    /// Whether it slides out to the right when it is taken from a page that `keeps`. Those
    /// with a lower number go first.
    pub slides: Option<u32>,
    /// What it does once it was pushed to the right. All with the same `slides` go along.
    pub swipe: Option<Does>,
    /// It takes clicks, and nothing shows that.
    pub quiet: bool,
    /// Where it grows out of. It is there at once then, and does not fade in.
    pub grows_from: Option<[f32; 4]>,
}

impl Part {
    pub fn new(id: PartId, rect: [f32; 4], face: Face) -> Self {
        Self {
            id,
            rect,
            face,
            click: None,
            right: None,
            letter: None,
            scrolls: None,
            drag: None,
            carries: None,
            slide: None,
            jumps: false,
            slides: None,
            swipe: None,
            quiet: false,
            grows_from: None,
        }
    }

    pub fn does(&mut self, what: impl Fn(&mut Content) -> Then + 'static) -> &mut Self {
        self.click = Some(Rc::new(what));
        self
    }

    pub fn more(&mut self, what: impl Fn(&mut Content) -> Then + 'static) -> &mut Self {
        self.right = Some(Rc::new(what));
        self
    }

    pub fn letter(&mut self, letter: Option<char>) -> &mut Self {
        self.letter = letter;
        self
    }

    /// Whether it can be chosen.
    pub fn acts(&self) -> bool {
        self.click.is_some() || self.slide.is_some()
    }

    /// No longer does anything.
    pub fn numb(&mut self) {
        (self.click, self.right, self.drag, self.carries, self.slide) = (None, None, None, None, None);
    }
}

/// Where something can be seen that scrolls, and how tall all of it is.
pub type View = ([f32; 4], f32);

#[derive(Default)]
pub struct Page {
    pub size: (f32, f32),
    /// The item it stands above. `None`: the middle of the screen.
    pub over: Option<ItemKey>,
    /// Whether it stands at the right end of the screen instead, and comes from there.
    pub aside: bool,
    pub parts: Vec<Part>,
    /// The parts of the page that scroll, each on its own.
    pub views: [Option<View>; 2],
    /// Whether it is the bar itself that grows, and holds the page above what stands on it.
    pub grows: bool,
    /// What is chosen from the start.
    pub first: Option<PartId>,
    /// Names the page. The next one of this name is the same one with something added or
    /// taken away, and stays scrolled as it is.
    pub keeps: Option<PartId>,
    /// The last part of the bed of a menu that lies over the page: what is chosen lights up above
    /// it, and what comes after it is seen only as far as it has grown.
    pub lid: Option<PartId>,
}

impl Page {
    pub fn put(&mut self, name: impl Hash, rect: [f32; 4], face: Face) -> &mut Part {
        let at = self.parts.len();
        self.parts.push(Part::new(id(name), rect, face));
        &mut self.parts[at]
    }

    /// Moves the parts from the `from`th on to the right.
    pub fn shift(&mut self, from: usize, by: f32) {
        for part in &mut self.parts[from..] {
            (part.rect[0], part.rect[2]) = (part.rect[0] + by, part.rect[2] + by);
        }
    }

    /// Has the parts from the `from`th on scroll in `rect`, together `tall`.
    pub fn scroll(&mut self, which: usize, from: usize, rect: [f32; 4], tall: f32) {
        self.parts[from..].iter_mut().for_each(|part| part.scrolls = Some(which));
        self.views[which] = Some((rect, tall));
    }
}

pub fn text(text: impl Into<String>, size: f32, weight: u16, colour: [f32; 4], widest: f32, align: Align) -> Face {
    let line = TextLine { text: text.into(), size, weight, colour, symbol: false };
    Face::Text(TextBlock { lines: vec![line], align, widest: Some(widest), ..Default::default() })
}

pub fn symbol(which: char, size: f32, colour: [f32; 4]) -> Face {
    let line = TextLine { text: which.into(), size, weight: 400, colour, symbol: true };
    Face::Text(TextBlock { lines: vec![line], align: Align::Middle, ..Default::default() })
}

/// One of the signs that the dock draws itself.
pub fn drawn(sign: Sign, colour: [f32; 4]) -> Face {
    Face::Text(TextBlock { align: Align::Middle, sign: Some((sign, colour)), ..Default::default() })
}

pub fn block(radius: f32, colour: [f32; 4]) -> Face {
    Face::Block { radius, colour }
}
