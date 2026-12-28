//! What moves on the bar. Places are screen pixels, measured from the middle of the bar and
//! from its top while it rests; the springs run in units of 1/96 inch.

use dock_core::{
    config::Hover,
    geometry::{HEIGHT, MARGIN},
    options::{Marks, Options, Paint, Slider, Toggle},
    row::{End, ItemKey, PADDING, Row},
    spring::Spring,
};

/// The drop keeps this far from the bar's edge.
const INSET: f32 = 7.0;
/// Between the drops of two neighbouring cells.
const GAP: f32 = 2.0;
/// The edge that runs ahead, and the one that is pulled along: the difference stretches the
/// drop while it moves.
const LEADING: (f32, f32) = (520.0, 40.0);
const TRAILING: (f32, f32) = (190.0, 25.0);
const ICON: (f32, f32) = (420.0, 24.0);
const EVEN: (f32, f32) = (420.0, 34.0);
const FADE: (f32, f32) = (260.0, 32.0);
const PLACE: (f32, f32) = (230.0, 28.0);
const RISE: (f32, f32) = (150.0, 19.0);
/// How far its shadow reaches below the bar, and a little more.
const SHADOW: f32 = 46.0;
/// The edges of the drop and the bar itself swing no farther than this lets them, however much
/// bounce is wanted: they would leave the glass.
const STEADY: f32 = 0.75;
/// Sizes are kept as the side of an icon this large, so that their springs settle as finely as
/// the others.
const UNIT: f32 = 30.0;
/// Zoom: the largest size, how far from the pointer icons still grow, and how far below their
/// middle they grow from.
const ZOOMED: f32 = 1.5;
const ZOOM_REACH: f32 = 110.0;
const ZOOM_ROOT: f32 = 18.4;

const OPEN: [f32; 4] = [1.0, 1.0, 1.0, 0.66];
const ATTENTION: [f32; 4] = [0.941, 0.812, 0.478, 1.0];
/// How tall a line is, and how large a dot.
const LINE: f32 = 3.0;
const DOT: f32 = 5.0;

/// The drop of glass under the pointer.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Droplet {
    pub l: f32,
    pub t: f32,
    pub r: f32,
    pub b: f32,
    pub alpha: f32,
}

/// What an app's mark says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Open,
    Front,
    Attention,
}

impl Tone {
    /// How wide its mark is, and its colour. `None` if there is none.
    fn look(self, marks: Marks, accent: [f32; 4]) -> Option<(f32, [f32; 4])> {
        let colour = match self {
            Self::Open => OPEN,
            Self::Front => accent,
            Self::Attention => ATTENTION,
        };
        let width = match (marks, self) {
            (Marks::Dot, _) => DOT,
            (Marks::Line, Self::Open) => 6.0,
            // An app that calls is always heard.
            (Marks::Line, _) | (Marks::Off, Self::Attention) => 18.0,
            (Marks::Off, _) => return None,
        };
        Some((width, colour))
    }
}

/// The short line or the dot under an icon.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mark {
    pub width: f32,
    pub tall: f32,
    pub colour: [f32; 4],
    pub alpha: f32,
}

/// Where one item is right now.
#[derive(Clone, Copy, Debug)]
pub struct Placed<'a> {
    pub key: &'a ItemKey,
    /// Its middle.
    pub x: f32,
    /// How far below its place it is.
    pub y: f32,
    /// 1 at rest.
    pub size: f32,
    pub alpha: f32,
    /// How much of the bar it takes up.
    pub room: f32,
    /// How many windows lie behind the first, as far as that shows: 0 to 2.
    pub stack: f32,
    pub mark: Mark,
}

struct Item {
    key: ItemKey,
    width: Spring,
    /// How far it still is from the place it was moved to.
    shift: Spring,
    y: Spring,
    size: Spring,
    alpha: Spring,
    mark_width: Spring,
    mark_alpha: Spring,
    stack: Spring,
    /// From `colours.0` to `colours.1`.
    tint: Spring,
    colours: ([f32; 4], [f32; 4]),
    leaving: bool,
    /// Where it stood before the row changed.
    was: Option<f32>,
}

fn spring(x: f32, (k, c): (f32, f32)) -> Spring {
    Spring::new(x, k, c)
}

/// It starts at `x` and goes to `target`.
fn towards(target: f32, x: f32, how: (f32, f32)) -> Spring {
    Spring { target, ..spring(x, how) }
}

impl Item {
    fn new(key: ItemKey, width: f32) -> Self {
        Self {
            key,
            width: towards(width, 0.0, PLACE),
            shift: spring(0.0, EVEN),
            y: spring(0.0, ICON),
            size: towards(UNIT, UNIT / 2.0, ICON),
            alpha: towards(1.0, 0.0, FADE),
            mark_width: spring(0.0, EVEN),
            mark_alpha: spring(0.0, FADE),
            stack: spring(0.0, FADE),
            tint: spring(1.0, FADE),
            colours: (OPEN, OPEN),
            leaving: false,
            was: None,
        }
    }

    fn springs(&mut self) -> [&mut Spring; 9] {
        let Self { width, shift, y, size, alpha, mark_width, mark_alpha, stack, tint, .. } = self;
        [width, shift, y, size, alpha, mark_width, mark_alpha, stack, tint]
    }

    fn arrive(&mut self) {
        self.springs().into_iter().for_each(|s| s.snap(s.target));
    }

    fn is_icon(&self) -> bool {
        matches!(self.key, ItemKey::Start | ItemKey::Tray(_)) || self.key.app().is_some()
    }

    /// Whether it is this, or a window of this app.
    fn is(&self, key: &ItemKey) -> bool {
        self.key == *key || matches!(key, ItemKey::App(app) if self.key.app() == Some(app))
    }

    fn scale(&self) -> f32 {
        self.size.x / UNIT
    }

    fn colour(&self) -> [f32; 4] {
        let ((from, to), t) = (self.colours, self.tint.x.clamp(0.0, 1.0));
        std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t)
    }
}

/// Middles in units of 1/96 inch from the middle of the bar.
struct Stand<'a> {
    item: &'a Item,
    now: f32,
    rest: f32,
}

pub struct Scene {
    /// 1 at 96 dpi.
    pub scale: f32,
    /// Nothing is to move on its way.
    pub calm: bool,
    hover: Hover,
    /// How much the springs are held back.
    hold: f32,
    marks: Marks,
    accent: [f32; 4],
    /// Whether the zones are pieces of glass of their own.
    split: bool,
    /// How far below its place the bar waits.
    pub hidden: f32,
    /// How much wider zoomed icons are together.
    grown: f32,
    items: Vec<Item>,
    icon: Spring,
    rise: Spring,
    /// Where the pointer is.
    at: Option<f32>,
    /// What the pointer is on.
    over: Option<ItemKey>,
    pressed: bool,
    /// What the user drags, and where its middle is.
    held: Option<(ItemKey, f32)>,
    l: Spring,
    t: Spring,
    r: Spring,
    b: Spring,
    alpha: Spring,
}

impl Scene {
    /// An empty bar that rises into its place.
    pub fn new(scale: f32, hover: Hover, calm: bool) -> Self {
        let hidden = HEIGHT + MARGIN + SHADOW;
        Self {
            scale,
            calm,
            hover,
            hold: 1.0,
            marks: Marks::default(),
            accent: Paint::default().rgba(),
            split: false,
            hidden,
            grown: 0.0,
            items: Vec::new(),
            icon: spring(UNIT, PLACE),
            rise: towards(0.0, hidden, RISE),
            at: None,
            over: None,
            pressed: false,
            held: None,
            l: spring(0.0, LEADING),
            r: spring(0.0, LEADING),
            t: spring(0.0, EVEN),
            b: spring(0.0, EVEN),
            alpha: spring(0.0, FADE),
        }
    }

    /// The bar holds these now. What stays keeps moving as it was.
    pub fn set_row(&mut self, row: &Row) {
        self.icon.target = row.icon;
        if self.items.is_empty() {
            self.icon.snap(row.icon);
            self.items = row.cells.iter().map(|cell| Item::new(cell.key.clone(), cell.width)).collect();
            self.items.iter_mut().for_each(Item::arrive);
        } else {
            self.rearrange(|items| {
                let new = row.cells.iter().map(|cell| Item::new(cell.key.clone(), cell.width)).collect();
                // Behind the last one that was looked at.
                let mut place = 0;
                for mut item in std::mem::replace(items, new) {
                    if let Some(at) = items.iter().position(|new| new.key == item.key) {
                        (item.width.target, item.alpha.target, item.leaving) = (items[at].width.target, 1.0, false);
                        items[at] = item;
                        place = at + 1;
                    } else {
                        // What is gone fades where it stood.
                        (item.alpha.target, item.leaving) = (0.0, true);
                        items.insert(place, item);
                        place += 1;
                    }
                }
            });
        }
        self.aim();
        if self.hidden() {
            self.settle();
        }
    }

    /// Everything that stands somewhere else after `change` glides to its new place.
    fn rearrange(&mut self, change: impl FnOnce(&mut Vec<Item>)) {
        self.middles(|item, middle| item.was = Some(middle));
        change(&mut self.items);
        self.middles(|item, middle| {
            if let Some(was) = item.was.take() {
                item.shift.x += was - middle;
            }
        });
    }

    /// Goes through all items with their middles, not moved to whole pixels.
    fn middles(&mut self, mut each: impl FnMut(&mut Item, f32)) {
        let mut x = -self.width() / 2.0;
        let (hover, grown) = (self.hover, self.grown);
        for item in &mut self.items {
            let room = room(item, hover, grown);
            x += room;
            each(item, x - room / 2.0 + item.shift.x);
        }
    }

    pub fn set_mark(&mut self, key: &ItemKey, tone: Option<Tone>) {
        let Some(item) = self.items.iter_mut().find(|item| item.key == *key) else { return };
        let Some((width, colour)) = tone.and_then(|tone| tone.look(self.marks, self.accent)) else {
            item.mark_alpha.target = 0.0;
            return;
        };
        if item.mark_alpha.x < 0.05 {
            // It grows out of a point in its own colour.
            item.mark_width.snap(0.0);
            item.colours = (colour, colour);
        } else if item.colours.1 != colour {
            item.colours = (item.colour(), colour);
            item.tint = towards(1.0, 0.0, FADE);
        }
        (item.mark_width.target, item.mark_alpha.target) = (width, 1.0);
    }

    /// How many windows an app has. More than one lie behind each other, as cards do.
    pub fn set_stack(&mut self, key: &ItemKey, windows: usize) {
        if let Some(item) = self.items.iter_mut().find(|item| item.key == *key) {
            item.stack.target = windows.saturating_sub(1).min(2) as f32;
        }
    }

    /// Takes over what the user set. The marks change with the next `set_mark`.
    pub fn set_options(&mut self, options: &Options) {
        (self.hold, self.marks, self.accent) = (options.damping(), options.marks, options.skin.accent.rgba());
        self.split = options[Toggle::Wide] && options[Toggle::Split];
        let hidden = HEIGHT + options[Slider::Edge] + SHADOW;
        if self.rise.target == self.hidden {
            self.rise.snap(hidden);
        }
        self.hidden = hidden;
    }

    /// The pointer is at this place, or not on the bar. Returns whether that sets anything in
    /// motion.
    pub fn pointer(&mut self, at: Option<f32>) -> bool {
        let moved = std::mem::replace(&mut self.at, at) != at;
        if self.held.is_some() {
            return false;
        }
        let over = match at.and_then(|x| self.under(x)) {
            // On the line between two items the drop stays where it is.
            Some(ItemKey::Line(_)) => self.over.as_ref(),
            Some(ItemKey::Gap(_)) => None,
            on => on,
        };
        if over == self.over.as_ref() {
            return moved && self.hover == Hover::Zoom;
        }
        self.over = over.cloned();
        self.aim();
        true
    }

    /// The button went down or up. Returns whether that shows.
    pub fn press(&mut self, down: bool) -> bool {
        let changed = std::mem::replace(&mut self.pressed, down) != down;
        if changed {
            self.aim();
        }
        changed
    }

    /// Answers a click.
    pub fn bounce(&mut self, key: &ItemKey) {
        let speed = if self.hover == Hover::Zoom { 320.0 } else { 260.0 };
        if let Some(item) = self.items.iter_mut().find(|item| item.is(key)).filter(|_| !self.calm) {
            item.y.v -= speed;
        }
    }

    /// Something has just fallen onto an icon.
    pub fn nudge(&mut self, key: &ItemKey) {
        if let Some(item) = self.items.iter_mut().find(|item| item.is(key)).filter(|_| !self.calm) {
            (item.y.v, item.size.v) = (item.y.v + 90.0, item.size.v + 95.0);
        }
    }

    /// The user holds the icon of an app or a window with its middle at `x`. Returns which place
    /// among them it would drop into; the others make room for it there.
    pub fn drag(&mut self, key: &ItemKey, x: f32) -> usize {
        let is_app = |item: &Item| item.key.app().is_some() && !item.leaving;
        let apps = self.walk().filter(|stand| is_app(stand.item));
        let mut apps: Vec<_> = apps.map(|stand| (&stand.item.key, stand.rest, stand.item.width.target)).collect();
        let from = apps.iter().position(|(app, ..)| *app == key);
        let first = apps.first().map(|(_, rest, wide)| rest - wide / 2.0);
        let (Some(from), Some(mut left)) = (from, first) else {
            (self.over, self.held) = (None, Some((key.clone(), x)));
            return 0;
        };
        apps.remove(from);
        // It goes behind all those it would then not lie on.
        let passed = apps.iter().take_while(|(_, _, wide)| {
            left += wide;
            x / self.scale >= left
        });
        let place = passed.count();
        (self.over, self.held) = (None, Some((key.clone(), x)));
        if place != from {
            self.rearrange(|items| {
                let at = |n: usize| {
                    let apps = items.iter().enumerate().filter(|(_, item)| is_app(item));
                    apps.map(|(i, _)| i).nth(n).unwrap_or(0)
                };
                let (from, to) = (at(from), at(place));
                let item = items.remove(from);
                items.insert(to, item);
            });
        }
        self.aim();
        place
    }

    /// The user holds this with its middle at `x`.
    pub fn hold(&mut self, key: &ItemKey, x: f32) {
        (self.over, self.held) = (None, Some((key.clone(), x)));
        self.aim();
    }

    /// Lets go of what is dragged: it glides into its place.
    pub fn release(&mut self) {
        let Some((key, x)) = self.held.take() else { return };
        let x = x / self.scale;
        self.middles(|item, middle| {
            if item.key == key {
                (item.shift.x, item.shift.v) = (item.shift.x + x - middle, 0.0);
            }
        });
        self.aim();
    }

    /// Slides the bar up into its place, or down out of sight.
    pub fn show(&mut self, on: bool) {
        self.rise.target = if on { 0.0 } else { self.hidden };
    }

    /// Brings everything on the bar to its place. Nobody sees the way, and nothing moves on
    /// until the bar is back.
    pub fn settle(&mut self) {
        self.items.retain(|item| !item.leaving);
        self.icon.snap(self.icon.target);
        self.items.iter_mut().for_each(Item::arrive);
        self.aim();
    }

    /// Whether the bar has slid out of sight.
    pub fn hidden(&self) -> bool {
        // The rest of the way, and the last of its shadow, are below the screen.
        self.rise.x > self.hidden - 4.0
    }

    /// What the pointer is on.
    pub fn over(&self) -> Option<&ItemKey> {
        self.over.as_ref()
    }

    /// Where an item stands at rest, from the middle of the bar at 96 dpi.
    pub fn middle_of(&self, key: &ItemKey) -> Option<f32> {
        self.walk().find(|stand| stand.item.is(key) && !stand.item.leaving).map(|stand| stand.rest)
    }

    /// Which zone something held at `x` pixels belongs to: the first, the middle or the last one.
    pub fn zone_at(&self, x: f32) -> usize {
        let (x, half) = (x / self.scale, self.rest_width() / 2.0);
        let between = |end| self.middle_of(&ItemKey::Gap(end)).or_else(|| self.middle_of(&ItemKey::Line(end)));
        let (left, right) = (between(End::Left), between(End::Right));
        // Without a middle there is one line, and the middle is right there.
        let alone = 8.0 * f32::from(right.is_none() && self.middle_of(&ItemKey::Line(End::Left)).is_some());
        if x < left.unwrap_or(-half) - alone {
            0
        } else if x > right.or(left.filter(|_| alone > 0.0)).unwrap_or(half) + alone {
            2
        } else {
            1
        }
    }

    /// How far icons rise out of the bar, at 96 dpi.
    pub fn room_above(&self) -> f32 {
        match self.hover {
            Hover::Lift => 8.0,
            Hover::Zoom => 22.0,
            Hover::Drop | Hover::Off => 0.0,
        }
    }

    pub fn set_hover(&mut self, hover: Hover) {
        self.hover = hover;
        self.aim();
    }

    /// What is at this place, be it the line between two items or free space.
    pub fn under(&self, x: f32) -> Option<&ItemKey> {
        let mut last = None;
        for Stand { item, now, .. } in self.walk().filter(|stand| !stand.item.leaving) {
            last = Some(&item.key);
            if x < (now + self.room(item) / 2.0) * self.scale {
                break;
            }
        }
        last
    }

    /// Moves everything on by `dt` seconds. Returns whether anything still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        self.zoom();
        let (calm, hold) = (self.calm, self.hold);
        let mut moving = false;
        let mut step = |s: &mut Spring, hold: f32| {
            if calm {
                s.snap(s.target);
            } else {
                moving |= s.step_held(dt, hold);
            }
        };
        let Self { icon, rise, l, t, r, b, alpha, .. } = self;
        [icon, rise, l, t, r, b, alpha].into_iter().for_each(|s| step(s, hold.max(STEADY)));
        for item in &mut self.items {
            item.springs().into_iter().for_each(|s| step(s, hold));
            if item.leaving && item.alpha.x < 0.05 && item.width.target > 0.0 {
                item.width.target = 0.0;
                step(&mut item.width, hold);
            }
        }
        let growing = self.items.iter().filter(|item| self.hover == Hover::Zoom && item.is_icon());
        self.grown = growing.map(|item| item.width.x.max(0.0) * (item.scale() - 1.0).max(0.0)).sum();
        let count = self.items.len();
        self.items.retain(|i| !i.leaving || i.alpha.x > 0.0 || i.width.x > 0.0 || i.width.v != 0.0);
        moving || (count != self.items.len() && !calm)
    }

    /// Left, top, right, bottom.
    pub fn bar(&self) -> [f32; 4] {
        let (now, rest) = (self.width() + 2.0 * PADDING, self.rest_width());
        let (l, y) = (snap(-rest / 2.0 * self.scale), self.rise.x * self.scale);
        let r = l + (rest * self.scale).round();
        let grown = (now - rest) / 2.0 * self.scale;
        [l - grown, y, r + grown, y + (HEIGHT * self.scale).round()]
    }

    /// The middle and half the width of the widest piece of the bar, and how far it has sunk, at
    /// 96 dpi.
    pub fn widest(&self) -> (f32, f32, f32) {
        let (pieces, count) = self.pieces(false);
        let whole = self.bar();
        let widest = pieces[..count].iter().max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])));
        let [l, r] = widest.filter(|_| count > 1).copied().unwrap_or([whole[0], whole[2]]);
        ((l + r) / 2.0 / self.scale, (r - l) / 2.0 / self.scale, self.rise.x)
    }

    /// The pieces of the bar from left to right, as they are now or at rest, and how many. In
    /// pixels from the middle.
    pub fn pieces(&self, rest: bool) -> ([[f32; 2]; 3], usize) {
        let ([l, _, r, _], half) = (self.bar(), (self.rest_width() * self.scale).round() / 2.0);
        let whole = if rest { [-half, half] } else { [l, r] };
        let (mut all, mut count, mut from) = ([whole; 3], 0, whole[0]);
        let gaps = self.walk().filter(|stand| self.split && matches!(stand.item.key, ItemKey::Gap(_)));
        for Stand { item, now, rest: at } in gaps {
            let (middle, wide) = if rest { (at, item.width.target) } else { (now, self.room(item)) };
            let half = (wide / 2.0 - PADDING) * self.scale;
            if half <= 0.0 || count == 2 {
                continue;
            }
            let (end, next) = (middle * self.scale - half, middle * self.scale + half);
            // Nothing stands before the first gap, or between both.
            if end - from > 2.0 * PADDING * self.scale + 1.0 {
                all[count] = [from, end];
                count += 1;
            }
            from = next;
        }
        if whole[1] - from > 2.0 * PADDING * self.scale + 1.0 || count == 0 {
            all[count] = [from, whole[1]];
            count += 1;
        }
        (all, count)
    }

    pub fn is_split(&self) -> bool {
        self.split
    }

    /// The side of an icon of size 1.
    pub fn icon(&self) -> f32 {
        let side = self.icon.x * self.scale;
        if self.icon.x == self.icon.target { side.round() } else { side }
    }

    pub fn drop(&self) -> Droplet {
        let [l, t, r, b] = [self.l.x, self.t.x, self.r.x, self.b.x].map(|v| v * self.scale);
        Droplet { l, t, r, b, alpha: self.alpha.x.clamp(0.0, 1.0) }
    }

    /// Everything on the bar; what is dragged comes last, above the others.
    pub fn items(&self) -> impl Iterator<Item = Placed<'_>> {
        let held = |item: &Item| self.held.as_ref().filter(|(key, _)| *key == item.key).map(|(_, x)| *x);
        let others = self.walk().filter(move |stand| held(stand.item).is_none());
        let above = self.walk().filter(move |stand| held(stand.item).is_some());
        others.chain(above).map(move |Stand { item, now, .. }| {
            let size = item.scale();
            let root = if self.hover == Hover::Zoom && item.is_icon() { ZOOM_ROOT * (1.0 - size) } else { 0.0 };
            Placed {
                key: &item.key,
                x: held(item).unwrap_or(now * self.scale),
                y: (item.y.x + root) * self.scale,
                size,
                alpha: item.alpha.x.clamp(0.0, 1.0),
                room: self.room(item) * self.scale,
                stack: item.stack.x.clamp(0.0, 2.0),
                mark: Mark {
                    tall: if self.marks == Marks::Dot { DOT } else { LINE } * self.scale,
                    width: item.mark_width.x.max(0.0) * self.scale,
                    colour: item.colour(),
                    alpha: item.mark_alpha.x.clamp(0.0, 1.0),
                },
            }
        })
    }

    /// At rest an icon's edges lie between two pixels, or it would look soft.
    fn walk(&self) -> impl Iterator<Item = Stand<'_>> {
        let side = (self.icon.target * self.scale).round() / 2.0;
        let (mut now, mut rest) = (-self.width() / 2.0, PADDING - self.rest_width() / 2.0);
        self.items.iter().map(move |item| {
            let (room, cell) = (self.room(item), item.width.target);
            (now, rest) = (now + room, rest + cell);
            let exact = rest - cell / 2.0;
            let snapped = (snap(exact * self.scale - side) + side) / self.scale;
            Stand { item, now: now - room / 2.0 + item.shift.x + snapped - exact, rest: snapped }
        })
    }

    fn width(&self) -> f32 {
        self.items.iter().map(|item| self.room(item)).sum()
    }

    fn rest_width(&self) -> f32 {
        self.items.iter().map(|item| item.width.target).sum::<f32>() + 2.0 * PADDING
    }

    fn room(&self, item: &Item) -> f32 {
        room(item, self.hover, self.grown)
    }

    /// Icons near the pointer grow.
    fn zoom(&mut self) {
        let Some(x) = self.at.filter(|_| self.hover == Hover::Zoom && self.held.is_none()) else { return };
        for i in 0..self.items.len() {
            let Some(rest) = self.walk().nth(i).filter(|stand| stand.item.is_icon()).map(|stand| stand.rest) else {
                continue;
            };
            let q = ((x / self.scale - rest).abs() / ZOOM_REACH).min(1.0);
            let grown = (ZOOMED - 1.0) * (1.0 - 3.0 * q * q + 2.0 * q * q * q);
            self.items[i].size.target = UNIT * (1.0 + grown);
        }
    }

    /// Sends everything where the pointer wants it.
    fn aim(&mut self) {
        let held = self.held.as_ref().map(|(key, _)| key);
        for item in &mut self.items {
            let over = self.over.as_ref() == Some(&item.key) && item.is_icon() && !item.leaving;
            let (y, size) = match self.hover {
                _ if held == Some(&item.key) => (-4.0, 1.1),
                Hover::Lift if over && self.pressed => (-3.0, 1.02),
                Hover::Lift if over => (-9.0, 1.12),
                Hover::Drop | Hover::Off if over && self.pressed => (0.0, 0.93),
                _ => (0.0, 1.0),
            };
            (item.y.target, item.size.target) = (y, size * UNIT);
        }
        let cell = self.walk().find(|stand| self.over.as_ref() == Some(&stand.item.key) && !stand.item.leaving);
        let Some((middle, wide)) = cell.map(|stand| (stand.rest, stand.item.width.target)) else {
            self.alpha.target = 0.0;
            return;
        };
        let inset = if self.pressed { 3.0 } else { 0.0 };
        let half = (wide - GAP) / 2.0 - inset;
        let (l, r) = (middle - half, middle + half);
        let (left, right) = if self.alpha.x < 0.05 {
            // Nothing to slide from: it grows out of the middle of the cell.
            [&mut self.l, &mut self.r].into_iter().for_each(|edge| edge.snap(middle));
            [&mut self.t, &mut self.b].into_iter().for_each(|edge| edge.snap(HEIGHT / 2.0));
            (LEADING, LEADING)
        } else if l > self.l.target {
            (TRAILING, LEADING)
        } else {
            (LEADING, TRAILING)
        };
        for (edge, target, (k, c)) in [(&mut self.l, l, left), (&mut self.r, r, right)] {
            (edge.target, edge.k, edge.c) = (target, k, c);
        }
        (self.t.target, self.b.target) = (INSET + inset, HEIGHT - INSET - inset);
        self.alpha.target = match self.hover {
            Hover::Drop => 1.0,
            Hover::Lift => 0.55,
            Hover::Zoom | Hover::Off => 0.0,
        };
    }
}

/// How much of the bar an item takes up, with all icons together `grown` by so much.
fn room(item: &Item, hover: Hover, grown: f32) -> f32 {
    if let ItemKey::Gap(_) = item.key {
        // The bar cannot get wider: the free space makes room for what grows.
        return (item.width.x - grown / 2.0).max(0.0);
    }
    let larger = if hover == Hover::Zoom && item.is_icon() { item.scale().max(1.0) } else { 1.0 };
    item.width.x.max(0.0) * larger
}

/// The nearest whole pixel; halves go left, on both sides of the middle.
fn snap(x: f32) -> f32 {
    (x - 0.5).ceil()
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock_core::{
        apps::AppKey,
        row::{End, Fit, Part, row},
    };

    const DT: f32 = 1.0 / 144.0;

    fn app(name: &str) -> ItemKey {
        ItemKey::App(AppKey::new(None, name))
    }

    fn set(s: &mut Scene, names: &str, wide: bool) {
        let apps: Vec<_> = names.split_whitespace().map(|name| AppKey::new(None, name)).collect();
        let fit = Fit { icon: 30.0, room: 48.0, most: 1892.0, wide, split: false };
        s.set_row(&row([&[], &[Part::Start, Part::Apps], &[Part::Clock(76.0)]], &apps, fit));
    }

    /// Apps a to l at rest; every cell is 48 wide.
    fn scene(hover: Hover) -> Scene {
        let mut s = Scene::new(1.0, hover, false);
        set(&mut s, "a b c d e f g h i j k l", false);
        rest(&mut s);
        s
    }

    fn run(s: &mut Scene, secs: f32) -> bool {
        (0..(secs / DT) as u32).fold(true, |_, _| s.step(DT))
    }

    #[track_caller]
    fn rest(s: &mut Scene) {
        assert!(!run(s, 3.0), "it does not come to rest");
    }

    fn placed<'a>(s: &'a Scene, key: &ItemKey) -> Placed<'a> {
        s.items().find(|item| item.key == key).unwrap()
    }

    fn over(s: &mut Scene, name: &str) {
        let x = placed(s, &app(name)).x;
        s.pointer(Some(x));
    }

    #[test]
    fn an_app_with_several_windows_looks_like_a_stack() {
        let mut s = scene(Hover::Zoom);
        // More than three look the same, and none is no less than one.
        for (windows, behind) in [(1, 0.0), (2, 1.0), (3, 2.0), (9, 2.0), (0, 0.0)] {
            s.set_stack(&app("b"), windows);
            rest(&mut s);
            assert!((placed(&s, &app("b")).stack - behind).abs() < 0.01, "{windows}");
            assert_eq!(placed(&s, &app("a")).stack, 0.0);
        }
    }

    #[test]
    fn the_bar_rises_into_place_and_waits_below_it() {
        let mut s = Scene::new(1.0, Hover::Drop, false);
        set(&mut s, "a b c d e", false);
        assert_eq!(s.bar()[1], 120.0);
        rest(&mut s);
        assert_eq!(s.bar(), [-198.0, 0.0, 197.0, 60.0]);
        let mut higher = Options::default();
        higher.set(Slider::Edge, 32.0);
        s.set_options(&higher);
        s.show(false);
        rest(&mut s);
        assert!(s.hidden() && s.bar()[1] > HEIGHT + 2.0 * 32.0);
    }

    #[test]
    fn icons_rest_on_whole_pixels() {
        for scale in [1.0, 1.25, 1.5] {
            let mut s = Scene::new(scale, Hover::Drop, false);
            set(&mut s, "a b c d e", false);
            rest(&mut s);
            for item in s.items().filter(|item| matches!(item.key, ItemKey::App(_))) {
                let edge = item.x - s.icon() / 2.0;
                assert!((edge - edge.round()).abs() < 1e-3, "{} at {scale}", item.x);
            }
        }
    }

    #[test]
    fn every_hover_effect_does_its_own_and_ends() {
        for (hover, y, size, drop) in [
            (Hover::Drop, 0.0, 1.0, 1.0),
            (Hover::Lift, -9.0, 1.12, 0.55),
            (Hover::Zoom, -9.2, 1.5, 0.0),
            (Hover::Off, 0.0, 1.0, 0.0),
        ] {
            let mut s = scene(hover);
            over(&mut s, "f");
            rest(&mut s);
            let icon = placed(&s, &app("f"));
            assert!((icon.y - y).abs() < 0.1 && (icon.size - size).abs() < 0.01, "{hover:?} {icon:?}");
            assert_eq!((s.drop().alpha, s.under(icon.x)), (drop, Some(&app("f"))));
            s.pointer(None);
            rest(&mut s);
            assert!(s.items().all(|item| (item.y, item.size) == (0.0, 1.0)) && s.drop().alpha == 0.0, "{hover:?}");
        }
    }

    #[test]
    fn an_app_grows_in_and_fades_out() {
        let mut s = scene(Hover::Drop);
        let (before, width) = (placed(&s, &app("a")).x, s.bar()[2] - s.bar()[0]);
        set(&mut s, "a b c new d e f g h i j k l", false);
        s.step(DT);
        assert!((placed(&s, &app("a")).x - before).abs() < 1.0 && placed(&s, &app("new")).alpha < 0.2);
        rest(&mut s);
        assert!((placed(&s, &app("a")).x - before + 24.0).abs() < 0.01 && placed(&s, &app("new")).alpha == 1.0);
        set(&mut s, "a b c d e f g h i j k l", false);
        run(&mut s, 0.05);
        assert!((s.bar()[2] - s.bar()[0] - width - 48.0).abs() < 0.01, "it fades before its place closes");
        // One that comes back meanwhile stays.
        set(&mut s, "a b c new d e f g h i j k l", false);
        rest(&mut s);
        assert_eq!((s.items().count(), placed(&s, &app("new")).alpha), (16, 1.0));
    }

    #[test]
    fn dragging_swaps_places_and_stays_among_the_apps() {
        let mut s = scene(Hover::Drop);
        let (a, b) = (placed(&s, &app("a")).x, placed(&s, &app("b")).x);
        assert_eq!((s.drag(&app("a"), a + 20.0), placed(&s, &app("a")).x), (0, a + 20.0));
        assert_eq!(s.drag(&app("a"), a + 28.0), 1);
        s.release();
        assert!((placed(&s, &app("a")).x - a - 28.0).abs() < 2.0, "it glides from where it was let go");
        rest(&mut s);
        assert_eq!((placed(&s, &app("a")).x, placed(&s, &app("b")).x), (b, a));
        assert_eq!((s.drag(&app("c"), 5000.0), s.drag(&app("c"), -5000.0)), (11, 0));
        assert_eq!(s.items().next().unwrap().key, &ItemKey::Start);
    }

    #[test]
    fn what_nobody_sees_is_done_at_once() {
        let mut s = Scene::new(1.0, Hover::Lift, true);
        set(&mut s, "a b c", false);
        assert!(!s.step(DT) && s.bar()[1] == 0.0);
        set(&mut s, "a c", false);
        assert!(!s.step(DT) && s.items().count() == 5);
        let mut s = scene(Hover::Drop);
        s.show(false);
        rest(&mut s);
        set(&mut s, "a new", false);
        assert!(s.items().count() == 5 && s.items().all(|item| item.alpha == 1.0));
    }

    #[test]
    fn a_mark_tells_the_state_and_a_click_makes_the_icon_hop() {
        let (mut s, mut options) = (scene(Hover::Drop), Options::default());
        for (marks, tone, want) in [
            (Marks::Line, Some(Tone::Front), (18.0, 3.0, 1.0)),
            (Marks::Line, Some(Tone::Open), (6.0, 3.0, 1.0)),
            (Marks::Dot, Some(Tone::Open), (5.0, 5.0, 1.0)),
            (Marks::Off, Some(Tone::Attention), (18.0, 3.0, 1.0)),
            (Marks::Off, Some(Tone::Front), (18.0, 3.0, 0.0)),
            (Marks::Line, None, (0.0, 3.0, 0.0)),
        ] {
            options.marks = marks;
            s.set_options(&options);
            s.set_mark(&app("a"), tone);
            s.bounce(&app("a"));
            run(&mut s, 0.06);
            assert!(placed(&s, &app("a")).y < -5.0);
            rest(&mut s);
            let mark = placed(&s, &app("a")).mark;
            assert_eq!((mark.tall, mark.alpha), (want.1, want.2), "{marks:?} {tone:?}");
            assert!(mark.alpha == 0.0 || mark.width == want.0, "{marks:?} {tone:?}");
        }
    }

    #[test]
    fn the_drop_runs_ahead_and_stays_in_the_bar() {
        let mut s = scene(Hover::Drop);
        let mut bouncy = Options::default();
        bouncy.set(Slider::Bounce, 2.0);
        s.set_options(&bouncy);
        over(&mut s, "a");
        rest(&mut s);
        let x = placed(&s, &app("a")).x;
        assert_eq!(s.drop(), Droplet { l: x - 23.0, t: 7.0, r: x + 23.0, b: 53.0, alpha: 1.0 });
        assert!(!s.pointer(Some(x + 3.0)) && !s.step(DT), "within a cell nothing wakes");
        over(&mut s, "l");
        run(&mut s, 0.06);
        assert!(s.drop().r - s.drop().l > 90.0, "its edges run apart");
        for _ in 0..300 {
            s.step(DT);
            let (drop, bar) = (s.drop(), s.bar());
            assert!(drop.l > bar[0] && drop.r < bar[2] && drop.t > 0.0 && drop.b < HEIGHT);
        }
        // On the line it stays where it is.
        let line = placed(&s, &ItemKey::Line(End::Right)).x;
        assert!(s.under(line) == Some(&ItemKey::Line(End::Right)) && !s.pointer(Some(line)));
    }

    #[test]
    fn a_wide_bar_keeps_its_ends_and_free_space_means_nothing() {
        let mut s = Scene::new(1.0, Hover::Zoom, false);
        set(&mut s, "a b c d e f", true);
        rest(&mut s);
        assert_eq!((s.bar()[0], s.bar()[2]), (-946.0, 946.0));
        s.pointer(Some(0.0));
        rest(&mut s);
        assert!(s.items().any(|item| item.size > 1.4) && (s.bar()[0] + 946.0).abs() < 0.5, "{:?}", s.bar());
        s.pointer(Some(-800.0));
        assert_eq!((s.over.as_ref(), s.under(-800.0)), (None, Some(&ItemKey::Gap(End::Left))));
    }
}
