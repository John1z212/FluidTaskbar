//! The bubble of glass that flows out of the bar and holds a page: a menu, the windows of an
//! app, Start. Lengths are in units of 1/96 inch, measured from the middle of the bar and its
//! top at rest, like everything in `scene`.

use std::{cmp::Ordering, mem::take, path::PathBuf, rc::Rc};

use dock_core::{apps::AppKey, geometry::HEIGHT, row::ItemKey, spring::Spring, zones::Block};
use dock_render::{SpriteKey, TextBlock};

use crate::page::{Does, Face, Grip, Page, Part, PartId, Then, View};

/// How everything moves: stiffness and damping.
const PLACE: (f32, f32) = (230.0, 25.0);
const SIZE: (f32, f32) = (250.0, 26.0);
const ROUND: (f32, f32) = (250.0, 30.0);
const FADE: (f32, f32) = (400.0, 40.0);
/// What leaves is out of the way before the new page can be read.
const LEAVE: (f32, f32) = (1600.0, 80.0);
/// How far a card goes to the right while it fades, and how many seconds after the one before
/// it. More than `SLIDERS` are never in sight.
const SLIDE: (f32, f32) = (300.0, 34.0);
const SLIDE_BY: f32 = 60.0;
const SLIDE_AFTER: f32 = 0.045;
const SLIDERS: u32 = 6;
/// So long after the last one the bubble closes the gap.
const SLIDE_AWAY: f32 = 0.09;
const FLY: (f32, f32) = (260.0, 27.0);
/// Icons that change places set out this many seconds after each other.
const STAGGER: f32 = 0.016;
/// The hand may shake this far and it is still a click.
const SHAKE: f32 = 6.0;
/// A card pushed this far to the right goes.
const SWIPED: f32 = 70.0;
const CURSOR: (f32, f32) = (700.0, 48.0);
/// The corners of the highlight, unless the part has its own.
const CORNERS: f32 = 9.0;
const SCROLL: (f32, f32) = (320.0, 34.0);
/// How far one notch of the wheel goes.
const NOTCH: f32 = 96.0;
/// However much bounce is wanted, it is held back this much: text on glass that wobbles is
/// hard to read.
const STEADY: f32 = 0.8;
/// Between the bubble and the bar.
pub const GAP: f32 = 16.0;
/// Between the bubble and the edge of the screen.
pub const EDGE: f32 = 12.0;
const RADIUS: f32 = 20.0;
/// While it is still part of the bar: half its width and height, and its radius.
const SEED: (f32, f32) = (24.0, 18.0);
const SEED_RADIUS: f32 = 12.0;

/// The name of a text that has been laid out, and its size in pixels.
pub type Picture = (SpriteKey, (f32, f32));

struct Live {
    part: Part,
    picture: Option<Picture>,
    /// Its middle, from the middle of the bubble, and half its size.
    place: [Spring; 4],
    alpha: Spring,
    leaving: bool,
    /// It leaves to the right.
    sliding: bool,
    /// What of the bubble it could be seen in when it left, from the middle.
    clip: Option<[f32; 4]>,
    /// Seconds until it sets out.
    wait: f32,
}

/// Something held by the pointer, and where the button went down on it.
struct Held {
    what: Grip,
    from: (f32, f32),
    /// The middle of what it was taken by, from the middle of the bubble.
    middle: (f32, f32),
    dragging: bool,
}

impl Held {
    /// Whether this part of the page goes with the pointer.
    fn takes(&self, part: &Part) -> bool {
        match (&self.what, &part.face) {
            (Grip::Item(ItemKey::App(held)), Face::Icon(app)) => held == app,
            (Grip::Block(_), _) | (_, Face::Picture(_)) => part.drag.as_ref() == Some(&self.what),
            _ => false,
        }
    }
}

/// Where something is now, in pixels.
#[derive(Clone, Copy)]
pub struct Shown<'a> {
    pub part: &'a Part,
    pub picture: Option<Picture>,
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    pub alpha: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Enter,
}

pub struct Bubble {
    /// `None` while it is closed or on its way back. Its parts are in `parts`.
    page: Option<Page>,
    on: bool,
    /// Its middle, and half its size.
    place: [Spring; 4],
    radius: Spring,
    /// Those that leave come first, then the page in its order.
    parts: Vec<Live>,
    scroll: [Spring; 2],
    /// Left, top, right, bottom of the highlight, from the page's corner.
    cursor: [Spring; 4],
    cursor_alpha: Spring,
    /// Of the corners of the highlight.
    round: Spring,
    /// See `Page::lid`. It stays while the bubble closes.
    lid: Option<PartId>,
    chosen: Option<PartId>,
    pressed: Option<PartId>,
    held: Option<Held>,
    /// The number of the card that is pushed aside, where the button went down, and whether it
    /// has begun to move.
    swiped: Option<(u32, f32, bool)>,
    /// Files the button went down on, and where.
    carried: Option<(Vec<PathBuf>, (f32, f32))>,
    /// The slider that is dragged, and how far along and down it is, from 0 to 1.
    sliding: Option<(PartId, [f32; 2])>,
    pointer: Option<(f32, f32)>,
    /// Where it came from: out of the bar, or from the end of the screen.
    home: (f32, f32),
    /// Half its size there.
    seed: (f32, f32),
    /// It is the bar itself, grown: it stands on the bar's lower edge.
    grown: bool,
    /// The middle of the bar and half its width, and how far the bar has sunk out of sight.
    bar: (f32, f32, f32),
    scale: f32,
    calm: bool,
    /// How much the springs are held back.
    hold: f32,
    moving: bool,
    /// Seconds until it changes its size.
    wait: f32,
}

fn spring(x: f32, (k, c): (f32, f32)) -> Spring {
    Spring::new(x, k, c)
}

fn aim(springs: &mut [Spring; 4], to: [f32; 4]) {
    springs.iter_mut().zip(to).for_each(|(spring, to)| spring.target = to);
}

fn snap(springs: &mut [Spring; 4], to: [f32; 4]) {
    springs.iter_mut().zip(to).for_each(|(spring, to)| spring.snap(to));
}

fn inside([l, t, r, b]: [f32; 4], (x, y): (f32, f32)) -> bool {
    (l..r).contains(&x) && (t..b).contains(&y)
}

/// Where both are.
fn both(a: [f32; 4], b: [f32; 4]) -> [f32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

/// Cuts nothing.
const EVERYWHERE: [f32; 4] = [f32::MIN, f32::MIN, f32::MAX, f32::MAX];

/// The four edges around a middle.
fn around(x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
    [x - w, y - h, x + w, y + h]
}

impl Default for Bubble {
    fn default() -> Self {
        Self {
            page: None,
            on: false,
            place: [spring(0.0, PLACE), spring(HEIGHT / 2.0, PLACE), spring(SEED.0, SIZE), spring(SEED.1, SIZE)],
            radius: spring(SEED_RADIUS, ROUND),
            parts: Vec::new(),
            scroll: [spring(0.0, SCROLL); 2],
            cursor: [spring(0.0, CURSOR); 4],
            cursor_alpha: spring(0.0, FADE),
            round: spring(CORNERS, CURSOR),
            lid: None,
            chosen: None,
            pressed: None,
            held: None,
            swiped: None,
            carried: None,
            sliding: None,
            pointer: None,
            home: (0.0, HEIGHT / 2.0),
            seed: SEED,
            grown: false,
            bar: (0.0, SEED.0, 0.0),
            scale: 1.0,
            calm: false,
            hold: 1.0,
            moving: false,
            wait: 0.0,
        }
    }
}

impl Bubble {
    /// `hold`: how much the springs are held back.
    pub fn set_look(&mut self, scale: f32, calm: bool, hold: f32) {
        (self.scale, self.calm, self.hold) = (scale, calm, hold.max(STEADY));
    }

    /// Where the bar is now: its middle, half its width, and how far it has sunk.
    pub fn stand_on(&mut self, bar: (f32, f32, f32)) {
        self.bar = bar;
    }

    /// Whether it is the bar itself that has grown, and how far, from 0 to 1.
    pub fn grown(&self) -> Option<f32> {
        (self.on && self.grown).then(|| ((self.place[3].x - self.seed.1) / GAP).clamp(0.0, 1.0))
    }

    /// Whether a page is shown and not on its way back.
    pub fn is_open(&self) -> bool {
        self.page.is_some()
    }

    /// Whether anything of it can be seen.
    pub fn is_on(&self) -> bool {
        self.on
    }

    pub fn is_moving(&self) -> bool {
        self.moving
    }

    /// The parts of the page that is shown.
    fn here(&self) -> impl DoubleEndedIterator<Item = &Live> {
        self.parts.iter().filter(|live| !live.leaving)
    }

    /// Shows `page` over the place `home` on a screen that reaches `side` to the left and
    /// right. `picture` lays out a text.
    pub fn show(&mut self, mut page: Page, home: f32, side: f32, picture: impl FnMut(&TextBlock) -> Option<Picture>) {
        let (wide, tall) = (page.size.0 / 2.0, page.size.1 / 2.0);
        let most = (side - EDGE - wide).max(0.0);
        // Out of another bubble it does not grow: that one was not the bar.
        self.grown = page.grows && (self.grown || !self.on);
        (self.home, self.seed) = if page.aside {
            ((side + 2.0 * SEED.0, -GAP - tall), SEED)
        } else if page.grows {
            ((self.bar.0, HEIGHT / 2.0), (self.bar.1, HEIGHT / 2.0))
        } else {
            ((home, HEIGHT / 2.0), SEED)
        };
        if !self.on {
            snap(&mut self.place, [self.home.0, self.home.1, self.seed.0, self.seed.1]);
            self.radius.snap(SEED_RADIUS);
            self.parts.clear();
            self.cursor_alpha.snap(0.0);
        }
        let middle = match page.over {
            _ if page.aside => most,
            _ if page.grows => self.bar.0,
            Some(_) => home,
            None => 0.0,
        };
        let y = if page.grows { HEIGHT - tall } else { -GAP - tall };
        aim(&mut self.place, [middle.clamp(-most, most), y, wide, tall]);
        self.radius.target = RADIUS;

        let keeps = page.keeps.is_some() && self.page.as_ref().is_some_and(|old| old.keeps == page.keeps);
        // What of the old page was in sight: cards out of it need no time to leave.
        let old = self.page.as_ref().and_then(|old| Some((old.views[0]?.0, old.size)));
        let sight = old.map_or((0.0, 0.0), |(v, _)| (v[1] + self.scroll[0].x, v[3] + self.scroll[0].x));
        let seen = old.map(|([l, t, r, b], (w, h))| [l - w / 2.0, t - h / 2.0, r - w / 2.0, b - h / 2.0]);
        if keeps {
            self.shorten(&page);
        } else if self.page.as_ref().is_none_or(|old| old.views != page.views) {
            self.scroll.iter_mut().for_each(|scroll| scroll.snap(0.0));
        }
        self.take_over(take(&mut page.parts), (wide, tall), picture);
        self.send_off(keeps, sight, seen.filter(|_| keeps), page.views[0].is_some());

        if std::mem::replace(&mut self.lid, page.lid) != page.lid {
            // It must not be seen on its way from below the menu, or back.
            self.cursor_alpha.snap(0.0);
        }
        let first = page.first;
        // What was chosen since stays chosen.
        let moved = self.chosen != self.page.as_ref().and_then(|page| page.first);
        self.page = Some(page);
        let find = |id: PartId| self.here().find(|live| live.part.id == id).map(|live| &live.part);
        let acts = |id: &PartId| find(*id).is_some_and(Part::acts);
        let chosen = self.chosen.filter(|id| moved && acts(id)).or(first.filter(acts));
        // A caret that blinks must not take away what the pointer holds.
        let pressed = self.pressed.filter(|id| find(*id).is_some());
        let sliding = self.sliding.filter(|(id, _)| find(*id).is_some_and(|part| part.slide.is_some()));
        let holds = |held: &Held| self.here().any(|live| live.part.drag.as_ref() == Some(&held.what));
        let lost = self.held.as_ref().is_some_and(|held| !holds(held));
        (self.chosen, self.pressed, self.sliding) = (chosen, pressed, sliding);
        self.held.take_if(|_| lost);
        // What is held stays under the pointer, wherever it belongs now.
        self.drag();
        (self.on, self.moving) = (true, true);
        self.aim();
        // What was chosen with the keys stays chosen under a pointer that rests.
        if self.chosen.is_none() {
            self.point();
        }
    }

    /// The same page has less to scroll now: what is in sight stays where it is.
    fn shorten(&mut self, page: &Page) {
        for (n, (scroll, view)) in self.scroll.iter_mut().zip(page.views).enumerate() {
            let most = view.map_or(0.0, |([_, t, _, b], tall)| (tall - (b - t)).max(0.0));
            if scroll.target > most {
                let by = most - scroll.x;
                scroll.snap(most);
                for live in self.parts.iter_mut().filter(|live| live.part.scrolls == Some(n)) {
                    let y = &mut live.place[1];
                    (y.x, y.target) = (y.x + by, y.target + by);
                }
            }
        }
    }

    /// Takes over the parts of a new page. Those known by their name go to their new place.
    fn take_over(
        &mut self,
        parts: Vec<Part>,
        (wide, tall): (f32, f32),
        mut picture: impl FnMut(&TextBlock) -> Option<Picture>,
    ) {
        let mut old: Vec<_> =
            take(&mut self.parts).into_iter().map(|live| Some(Live { leaving: true, ..live })).collect();
        // Most stand in the same order as before: the next one is looked for first.
        let (count, mut next, mut new) = (old.len(), 0, Vec::with_capacity(parts.len()));
        let mut flying = 0;
        for part in parts {
            let place =
                |[l, t, r, b]: [f32; 4]| [(l + r) / 2.0 - wide, (t + b) / 2.0 - tall, (r - l) / 2.0, (b - t) / 2.0];
            let to = place(part.rect);
            let same = |at: &usize| old[*at].as_ref().is_some_and(|live| live.part.id == part.id);
            let known = (next..count).chain(0..next).find(same);
            next = known.map_or(next, |at| at + 1);
            let known = known.and_then(|at| old[at].take());
            // One that is seen must not go out while it says something else. New ones come
            // with `fill`.
            let text = match &part.face {
                Face::Text(block) if known.as_ref().is_some_and(|live| live.picture.is_some()) => picture(block),
                _ => None,
            };
            let mut live = if let Some(mut live) = known {
                let moves = (live.place[0].target, live.place[1].target) != (to[0], to[1]);
                if moves && matches!(part.face, Face::Icon(_)) {
                    // One after the other.
                    live.wait = flying as f32 * STAGGER;
                    flying += 1;
                }
                Live { part, picture: text, leaving: false, sliding: false, clip: None, ..live }
            } else {
                let (from, alpha) = part.grows_from.map_or((to, 0.0), |from| (place(from), 1.0));
                Live {
                    part,
                    picture: text,
                    place: from.map(|from| spring(from, FLY)),
                    alpha: spring(alpha, FADE),
                    leaving: false,
                    sliding: false,
                    clip: None,
                    wait: 0.0,
                }
            };
            aim(&mut live.place, to);
            (live.alpha.target, live.alpha.k, live.alpha.c) = (1.0, FADE.0, FADE.1);
            if live.part.jumps {
                snap(&mut live.place, to);
            }
            new.push(live);
        }
        self.parts = old.into_iter().flatten().chain(new).collect();
    }

    /// Has what is not on the new page fade, or slide out one after the other. The bubble
    /// gets smaller only once the last card is on its way.
    fn send_off(&mut self, keeps: bool, (above, below): (f32, f32), seen: Option<[f32; 4]>, scrolls: bool) {
        let leaves = |live: &Live| live.leaving && !live.sliding;
        let in_sight = self.parts.iter().filter(|live| leaves(live) && live.part.rect[3] > above);
        let first = in_sight.filter_map(|live| live.part.slides).min().unwrap_or_default();
        self.wait = 0.0;
        for live in self.parts.iter_mut().filter(|live| leaves(live)) {
            let slides = live.part.slides.filter(|_| keeps);
            let (k, c) = if slides.is_some() { SLIDE } else { LEAVE };
            (live.alpha.target, live.alpha.k, live.alpha.c) = (0.0, k, c);
            let Some(nth) = slides else { continue };
            (live.sliding, live.clip) = (true, seen);
            live.place[0].target += SLIDE_BY;
            live.wait = nth.saturating_sub(first).min(SLIDERS) as f32 * SLIDE_AFTER;
            if !scrolls && live.part.rect[1] < below {
                self.wait = self.wait.max(live.wait + SLIDE_AWAY);
            }
        }
        let wait = self.wait;
        self.parts.iter_mut().filter(|live| !live.leaving).for_each(|live| live.wait = live.wait.max(wait));
    }

    /// Flows back into the bar.
    pub fn close(&mut self) {
        if self.page.take().is_none() {
            return;
        }
        aim(&mut self.place, [self.home.0, self.home.1, self.seed.0, self.seed.1]);
        self.radius.target = SEED_RADIUS;
        self.parts.iter_mut().for_each(|live| (live.leaving, live.alpha.target) = (true, 0.0));
        self.cursor_alpha.target = 0.0;
        self.wait = 0.0;
        (self.chosen, self.pressed, self.pointer, self.sliding, self.swiped) = (None, None, None, None, None);
        self.moving = true;
    }

    /// This part goes its own way from here.
    pub fn lift(&mut self, id: PartId) {
        self.parts.iter_mut().filter(|live| live.part.id == id).for_each(|live| live.alpha.snap(0.0));
    }

    /// Lets go of every picture: the graphics device is a new one.
    pub fn gone(&mut self) {
        *self = Self { scale: self.scale, calm: self.calm, hold: self.hold, ..Self::default() };
    }

    /// Moves everything on by `dt` seconds. Returns whether anything still moves.
    pub fn step(&mut self, dt: f32) -> bool {
        if !self.on {
            return false;
        }
        let (calm, hold) = (self.calm, self.hold);
        let mut moving = false;
        let mut go = |s: &mut Spring| {
            if calm {
                s.snap(s.target);
            } else {
                moving |= s.step_held(dt, hold);
            }
        };
        self.scroll.iter_mut().for_each(&mut go);
        go(&mut self.cursor_alpha);
        go(&mut self.round);
        self.cursor.iter_mut().for_each(&mut go);
        let mut waiting = self.wait > 0.0 && !calm;
        if waiting {
            self.wait -= dt;
        } else {
            self.place.iter_mut().chain([&mut self.radius]).for_each(&mut go);
        }
        let held = self.held.as_ref().filter(|held| held.dragging);
        let swiped = self.swiped;
        let aside = |part: &Part| swiped.is_some_and(|(card, _, moves)| moves && part.slides == Some(card));
        for live in &mut self.parts {
            if live.wait > 0.0 && !calm {
                (live.wait, waiting) = (live.wait - dt, true);
            } else if !held.is_some_and(|held| held.takes(&live.part)) && (live.leaving || !aside(&live.part)) {
                live.place.iter_mut().chain([&mut live.alpha]).for_each(&mut go);
            }
        }
        self.parts.retain(|live| !live.leaving || live.alpha.x > 0.004);
        if self.grown {
            // Whatever its height is on the way, it stands on the bar's lower edge.
            (self.place[1].x, self.place[1].v) = (HEIGHT - self.place[3].x + self.bar.2, 0.0);
        }
        let [x, y, w, h] = self.place;
        let back = if self.grown {
            // It becomes the bar again, which nobody may see.
            h.x - self.seed.1 < 0.3 && w.x - self.seed.0 < 0.5
        } else {
            (y.x - self.home.1).abs() < 7.0 && (x.x - x.target).abs() < 60.0 && (h.x - self.seed.1).abs() < 5.0
        };
        if self.page.is_none() && back {
            (self.on, self.moving, self.grown) = (false, false, false);
            self.parts.clear();
            return false;
        }
        self.moving = moving || waiting;
        self.moving
    }

    /// Left, top, right, bottom and radius, in pixels.
    pub fn shape(&self) -> Option<([f32; 4], f32)> {
        self.on.then(|| {
            let [x, y, w, h] = self.place.map(|spring| spring.x);
            let rect = around(x, y, w.max(1.0), h.max(1.0)).map(|v| v * self.scale);
            (if self.moving { rect } else { rect.map(f32::round) }, self.radius.x.max(0.0) * self.scale)
        })
    }

    /// Where it comes to rest, in pixels.
    pub fn stands_at(&self) -> Option<[f32; 4]> {
        let [x, y, w, h] = self.place.map(|spring| spring.target);
        self.page.as_ref().map(|_| around(x, y, w, h).map(|v| (v * self.scale).round()))
    }

    /// Half the size of the page. It stays in the middle of the bubble while that changes its
    /// size.
    fn half(&self) -> (f32, f32) {
        self.page.as_ref().map_or((self.place[2].x, self.place[3].x), |page| (page.size.0 / 2.0, page.size.1 / 2.0))
    }

    /// The page's corner now, in pixels.
    fn corner(&self) -> (f32, f32) {
        let half = self.half();
        let corner = ((self.place[0].x - half.0) * self.scale, (self.place[1].x - half.1) * self.scale);
        if self.moving { corner } else { (corner.0.round(), corner.1.round()) }
    }

    /// The highlight under what is chosen: where it is, what it is cut to, how clear.
    pub fn highlight(&self) -> Option<([f32; 4], [f32; 4], f32)> {
        let alpha = self.cursor_alpha.x.clamp(0.0, 1.0);
        let (l, t) = self.corner();
        let [a, b, c, d] = self.cursor.map(|edge| edge.x * self.scale);
        let clip = both(self.free()?, self.lid_at().map_or(EVERYWHERE, |(_, rect)| rect));
        (alpha > 0.0).then_some(([l + a, t + b, l + c, t + d], clip, alpha))
    }

    /// The number of the bed of a menu among the parts, and where it is now, in pixels.
    fn lid_at(&self) -> Option<(usize, [f32; 4])> {
        let at = self.parts.iter().position(|live| Some(live.part.id) == self.lid)?;
        let ((l, t), half, s) = (self.corner(), self.half(), self.scale);
        let [x, y, w, h] = self.parts[at].place.map(|spring| spring.x);
        Some((at, around(l + (half.0 + x) * s, t + (half.1 + y) * s, w.max(0.0) * s, h.max(0.0) * s)))
    }

    /// The part right above which the highlight lies. `None`: it is below all of them.
    pub fn lid(&self) -> Option<PartId> {
        self.lid
    }

    /// The drop of glass around what is chosen while the bar is grown: where it is, and how
    /// clear. It is not there before it has come out from behind the bar.
    pub fn droplet(&self) -> Option<([f32; 4], f32)> {
        let (rect @ [_, t, _, b], clip, alpha) = self.highlight()?;
        let share = (b.min(clip[3]) - t.max(clip[1])) / (b - t).max(1.0);
        Some((rect, alpha * ((share - 0.85) / 0.15).clamp(0.0, 1.0)))
    }

    /// Where its page can be seen, in pixels: not over what stands on the bar.
    fn free(&self) -> Option<[f32; 4]> {
        let ([l, t, r, b], _) = self.shape()?;
        Some([l, t, r, if self.grown { b.min(self.bar.2 * self.scale) } else { b }])
    }

    /// How round it is, at 96 dpi.
    pub fn roundness(&self) -> f32 {
        self.round.x
    }

    /// Everything on the page that is in sight, in the order it is drawn.
    pub fn parts(&self) -> impl Iterator<Item = Shown<'_>> {
        let whole = self.free().unwrap_or_default();
        let ((l, t), half, s) = (self.corner(), self.half(), self.scale);
        let views = self
            .views()
            .map(|view| view.map(|([a, b, c, d], _)| both([l + a * s, t + b * s, l + c * s, t + d * s], whole)));
        let held = self.held.as_ref().filter(|held| held.dragging);
        let middle = (self.place[0].x, self.place[1].x);
        let lid = self.lid_at();
        self.parts.iter().enumerate().filter_map(move |(n, live)| {
            let up = self.up(&live.part);
            let [x, y, w, h] = live.place.map(|spring| spring.x);
            let (w, h) = (w.max(0.0) * s, h.max(0.0) * s);
            let rect = around(l + (half.0 + x) * s, t + (half.1 + y - up) * s, w, h);
            let free = held.is_some_and(|held| held.takes(&live.part));
            let clip = if let Some([a, b, c, d]) = live.clip {
                let (x, y) = middle;
                both([x + a, y + b, x + c, y + d].map(|v| v * s), whole)
            } else {
                live.part.scrolls.filter(|_| !free).and_then(|n| views[n]).unwrap_or(whole)
            };
            let clip = lid.filter(|(lid, _)| n > *lid).map_or(clip, |(_, bed)| both(clip, bed));
            let seen = rect[1] < clip[3] && rect[3] > clip[1];
            let alpha = live.alpha.x.clamp(0.0, 1.0);
            seen.then_some(Shown { part: &live.part, picture: live.picture, rect, clip, alpha })
        })
    }

    /// Every text that has been laid out, seen or not.
    pub fn texts(&self) -> impl Iterator<Item = &TextBlock> {
        self.parts.iter().filter(|live| live.picture.is_some()).filter_map(|live| match &live.part.face {
            Face::Text(block) => Some(block),
            _ => None,
        })
    }

    /// Has the texts laid out that are new or have come into view since, for as long as there
    /// is `time`, so that no frame takes long. Returns whether there are more.
    pub fn fill(&mut self, time: impl Fn() -> bool, mut picture: impl FnMut(&TextBlock) -> Option<Picture>) -> bool {
        let Some(page) = &self.page else { return false };
        // A little ahead of what can be seen.
        let seen = |n: usize| {
            let (top, bottom) = page.views[n].map_or((0.0, page.size.1), |([_, t, _, b], _)| (t, b));
            let (ahead, scroll) = ((bottom - top) / 3.0, &self.scroll[n]);
            (top - ahead + scroll.x.min(scroll.target), bottom + ahead + scroll.x.max(scroll.target))
        };
        let seen = [seen(0), seen(1)];
        for live in self.parts.iter_mut().filter(|live| !live.leaving && live.picture.is_none()) {
            let Face::Text(block) = &live.part.face else { continue };
            let [_, t, _, b] = live.part.rect;
            if live.part.scrolls.is_some_and(|n| b < seen[n].0 || t > seen[n].1) {
                continue;
            }
            if !time() {
                return true;
            }
            live.picture = picture(block);
            live.alpha.snap(0.0);
            live.alpha.target = 1.0;
        }
        false
    }

    /// The icon of an app has just been loaded: it fades in.
    pub fn appear(&mut self, app: &AppKey) {
        for live in self.parts.iter_mut().filter(|live| matches!(&live.part.face, Face::Icon(shown) if shown == app)) {
            live.alpha.snap(0.0);
            live.alpha.target = if live.leaving { 0.0 } else { 1.0 };
            self.moving = true;
        }
    }

    /// The apps whose icons are on the page, or will be with a little scrolling.
    pub fn icons(&self) -> impl Iterator<Item = &AppKey> {
        let views = self.views();
        self.here().filter_map(move |live| {
            let (Face::Icon(app), [_, t, _, b]) = (&live.part.face, live.part.rect) else { return None };
            let near = |n: usize| {
                let Some(([_, top, _, bottom], _)) = views[n] else { return true };
                let (ahead, up) = ((bottom - top) / 2.0, self.scroll[n].target);
                b - up > top - ahead && t - up < bottom + ahead
            };
            live.part.scrolls.is_none_or(near).then_some(app)
        })
    }

    /// The part at this place on the page that does something.
    fn at(&self, (x, y): (f32, f32)) -> Option<&Part> {
        let views = self.page.as_ref()?.views;
        let seen = |part: &Part| {
            let view = part.scrolls.and_then(|n| views[n]);
            view.is_none_or(|(view, _)| inside(view, (x, y))) && inside(part.rect, (x, y + self.up_to(part)))
        };
        let parts = self.here().rev().map(|live| &live.part);
        parts.filter(|part| part.acts() || part.right.is_some()).find(|part| seen(part))
    }

    /// Whether the pointer is on this part, or on another that lies on it.
    pub fn is_over(&self, id: PartId) -> bool {
        let on = |at| self.here().any(|live| live.part.id == id && inside(live.part.rect, at));
        self.pointer.is_some_and(on)
    }

    fn under_pointer(&self) -> Option<&Part> {
        self.at(self.pointer?)
    }

    /// The pointer is at this place, in pixels from the page's corner at rest, or not on the
    /// bubble. Returns whether that shows.
    pub fn pointer(&mut self, at: Option<(f32, f32)>) -> bool {
        let at = at.map(|(x, y)| (x / self.scale, y / self.scale));
        if std::mem::replace(&mut self.pointer, at) == at {
            return false;
        }
        if let (Some((id, _)), Some(at)) = (self.sliding, at) {
            self.sliding = self.way(id, at).map(|along| (id, along));
            return true;
        }
        self.drag() | self.swipe() | self.point()
    }

    /// How far along and down the way of this slider a place is.
    fn way(&self, id: PartId, (x, y): (f32, f32)) -> Option<[f32; 2]> {
        let part = &self.here().find(|live| live.part.id == id)?.part;
        let (slide, up) = (part.slide.as_ref()?, self.up_to(part));
        let along = |at: f32, from: f32, to: f32| ((at - from) / (to - from)).clamp(0.0, 1.0);
        let down = slide.down.map_or(0.0, |(from, to, _)| along(y + up, from, to));
        Some([along(x, slide.from, slide.to), down])
    }

    /// The slider that is held, and how far along it is.
    pub fn sliding(&self) -> Option<(PartId, [f32; 2])> {
        self.sliding
    }

    /// What the slider that is held asks for now.
    pub fn slid(&self) -> Option<Does> {
        self.sliding.and_then(|(id, along)| self.sets(id, along, false))
    }

    fn sets(&self, id: PartId, along: [f32; 2], done: bool) -> Option<Does> {
        let sets = self.here().find(|live| live.part.id == id)?.part.slide.as_ref()?.sets.clone();
        Some(Rc::new(move |content| {
            sets(content, along, done);
            Then::Stay
        }))
    }

    /// Lets go of a slider. It stays where it is.
    fn end_slide(&mut self) -> Option<Does> {
        self.sliding.take().and_then(|(id, along)| self.sets(id, along, true))
    }

    /// The files the user has begun to carry away.
    pub fn take_carried(&mut self) -> Option<Vec<PathBuf>> {
        let ((x, y), (_, from)) = (self.pointer?, self.carried.as_ref()?);
        if (x - from.0).hypot(y - from.1) <= SHAKE {
            return None;
        }
        self.pressed = None;
        self.carried.take().map(|(files, _)| files)
    }

    /// The block of the dock that is dragged, and where its middle is on the page, scrolled
    /// or not.
    pub fn dragged_block(&self) -> Option<(Block, (f32, f32))> {
        let held = self.held.as_ref().filter(|held| held.dragging)?;
        let (Grip::Block(block), Some((x, y)), half) = (&held.what, self.pointer, self.half()) else { return None };
        let middle = (held.middle.0 + half.0 - held.from.0 + x, held.middle.1 + half.1 - held.from.1 + y);
        Some((*block, middle))
    }

    /// Takes the held icon along. Returns whether there is one.
    fn drag(&mut self) -> bool {
        let (wide, tall) = self.half();
        let (Some(held), Some((x, y))) = (&mut self.held, self.pointer.filter(|_| self.page.is_some())) else {
            return false;
        };
        held.dragging |= (x - held.from.0).hypot(y - held.from.1) > SHAKE;
        if !held.dragging {
            return false;
        }
        let is_it = |live: &Live| !live.leaving && held.takes(&live.part);
        // Above everything else.
        self.parts.sort_by_key(is_it);
        // Something made of several parts keeps together, and stays where it was taken.
        let whole = self.parts.iter().filter(|live| is_it(live)).find(|live| live.part.click.is_some());
        let whole = whole.filter(|_| matches!(held.what, Grip::Block(_)));
        let whole = whole.map(|live| (live.place[0].target, live.place[1].target));
        for live in self.parts.iter_mut().filter(|live| is_it(live)) {
            let up = live.part.scrolls.map_or(0.0, |n| self.scroll[n].x);
            let mut to = (x - wide, y + up - tall);
            if let Some(whole) = whole {
                let grip = (held.middle.0 - (held.from.0 - wide), held.middle.1 - (held.from.1 + up - tall));
                to.0 += grip.0 + live.place[0].target - whole.0;
                to.1 += grip.1 + live.place[1].target - whole.1;
            }
            // Keeps where it belongs as its target, to go back there.
            for (spring, at) in live.place.iter_mut().zip([to.0, to.1]) {
                (spring.x, spring.v) = (at, 0.0);
            }
        }
        self.moving = true;
        true
    }

    /// Pushes the held card aside, but only to the right. Returns whether it moves.
    fn swipe(&mut self) -> bool {
        let (Some((card, from, moves)), Some((x, _))) = (&mut self.swiped, self.pointer) else { return false };
        *moves |= x - *from > SHAKE;
        if *moves {
            self.pressed = None;
            for live in self.parts.iter_mut().filter(|live| !live.leaving && live.part.slides == Some(*card)) {
                (live.place[0].x, live.place[0].v) = (live.place[0].target + (x - *from).max(0.0), 0.0);
            }
            self.moving = true;
        }
        *moves
    }

    /// The pointer was taken away: what is held goes back, but for a slider. Returns what that
    /// asks for.
    pub fn let_go(&mut self) -> Option<Does> {
        self.moving |= self.held.take().is_some_and(|held| held.dragging);
        self.moving |= self.swiped.take().is_some_and(|(_, _, moves)| moves);
        (self.pressed, self.carried) = (None, None);
        self.end_slide()
    }

    /// Chooses what is under the pointer. Off the bubble the choice stays.
    fn point(&mut self) -> bool {
        let Some(over) = self.under_pointer().filter(|part| !part.quiet).map(|part| part.id) else { return false };
        let new = self.chosen.replace(over) != Some(over);
        if new {
            self.aim();
        }
        new
    }

    /// A button went down or came up at the pointer. Returns what that asks for.
    pub fn press(&mut self, down: bool, right: bool) -> Option<Does> {
        if !down {
            return self.release(right);
        }
        let (Some(part), Some(at)) = (self.under_pointer(), self.pointer) else {
            (self.pressed, self.carried, self.held, self.swiped) = (None, None, None, None);
            return None;
        };
        let id = part.id;
        if part.slide.is_some() && !right {
            self.sliding = self.way(id, at).map(|along| (id, along));
            return self.slid();
        }
        let carried = part.carries.clone().filter(|_| !right).map(|files| (files, at));
        let (half, [l, t, r, b]) = (self.half(), part.rect);
        let middle = ((l + r) / 2.0 - half.0, (t + b) / 2.0 - half.1);
        let held = part.drag.clone().filter(|_| !right);
        let held = held.map(|what| Held { what, from: at, middle, dragging: false });
        let swiped = part.swipe.as_ref().and(part.slides).filter(|_| !right).map(|card| (card, at.0, false));
        (self.pressed, self.carried, self.held, self.swiped) = (Some(id), carried, held, swiped);
        None
    }

    fn release(&mut self, right: bool) -> Option<Does> {
        self.carried = None;
        if self.sliding.is_some() {
            // The other button means nothing meanwhile.
            return if right { None } else { self.end_slide() };
        }
        if let Some((card, from, true)) = self.swiped.take() {
            self.moving = true;
            let far = self.pointer.is_some_and(|(x, _)| x - from > SWIPED);
            let card = self.here().map(|live| &live.part).filter(|part| part.slides == Some(card));
            return card.filter(|_| far).find_map(|part| part.swipe.clone());
        }
        let pressed = self.pressed.take();
        if let (Some(held), Some(at)) = (self.held.take().filter(|held| held.dragging), self.pointer) {
            self.moving = true;
            let up = self.scroll[0].target;
            let below = self.page.as_ref().is_some_and(|page| at.1 > page.size.1);
            return Some(Rc::new(move |content| match &held.what {
                Grip::Item(ItemKey::App(app)) => content.drop_in_start(app, at, up),
                Grip::Item(ItemKey::Tray(key)) if below => content.keep_small(*key, true),
                _ => Then::Stay,
            }));
        }
        let part = self.under_pointer().filter(|part| pressed == Some(part.id))?;
        if right { part.right.clone() } else { part.click.clone() }
    }

    /// Turns the wheel by `notches`, up is positive. Returns whether that shows.
    pub fn wheel(&mut self, notches: f32) -> bool {
        // The one under the pointer, or else the first there is.
        let views = self.views();
        let under = |view: &Option<View>| view.is_some_and(|(rect, _)| self.pointer.is_some_and(|at| inside(rect, at)));
        let which = views.iter().position(under).or_else(|| views.iter().position(Option::is_some));
        which.is_some_and(|n| self.scroll_to(n, self.scroll[n].target - notches * NOTCH))
    }

    fn views(&self) -> [Option<View>; 2] {
        self.page.as_ref().map_or([None; 2], |page| page.views)
    }

    /// How far a part is scrolled up now, and how far it will be.
    fn up(&self, part: &Part) -> f32 {
        part.scrolls.map_or(0.0, |n| self.scroll[n].x)
    }

    fn up_to(&self, part: &Part) -> f32 {
        part.scrolls.map_or(0.0, |n| self.scroll[n].target)
    }

    fn scroll_to(&mut self, which: usize, to: f32) -> bool {
        let Some(([_, t, _, b], tall)) = self.views()[which] else { return false };
        let to = to.clamp(0.0, (tall - (b - t)).max(0.0));
        let new = self.scroll[which].target != to;
        if new {
            (self.scroll[which].target, self.moving) = (to, true);
            self.point();
            self.aim();
        }
        new
    }

    /// Chooses what the page says comes first.
    pub fn choose_first(&mut self) {
        self.chosen = self.page.as_ref().and_then(|page| page.first);
        self.aim();
    }

    /// Whether letters click something here.
    pub fn takes_letters(&self) -> bool {
        self.page.is_some() && self.here().any(|live| live.part.letter.is_some())
    }

    /// What this letter clicks, large or small.
    pub fn letter(&self, letter: char) -> Option<Does> {
        self.page.as_ref()?;
        // Telex makes this one of a W before anybody else gets it.
        let letter = letter.to_lowercase().next().map(|small| if small == 'ư' { 'w' } else { small });
        self.here().find(|live| live.part.letter.is_some() && live.part.letter == letter)?.part.click.clone()
    }

    /// What the right button does to what is chosen.
    pub fn menu_key(&self) -> Option<Does> {
        self.page.as_ref()?;
        self.here().find(|live| Some(live.part.id) == self.chosen)?.part.right.clone()
    }

    /// Chooses another part, or returns what the chosen one stands for.
    pub fn key(&mut self, key: Key) -> Option<Does> {
        self.page.as_ref()?;
        let parts: Vec<&Part> = self.here().map(|live| &live.part).filter(|part| part.acts() && !part.quiet).collect();
        let now = parts.iter().find(|part| Some(part.id) == self.chosen);
        let sideways = matches!(key, Key::Left | Key::Right);
        if key == Key::Enter {
            return now.and_then(|part| part.click.clone());
        }
        if let Some((part, slide)) = now.and_then(|part| Some((part, part.slide.as_ref()?))).filter(|_| sideways) {
            let by = if key == Key::Left { -slide.step } else { slide.step };
            // shortcut: the keys go along, but not down; give them a way once somebody asks.
            let down = slide.down.map_or(0.0, |(.., at)| at);
            return self.sets(part.id, [(slide.at + by).clamp(0.0, 1.0), down], true);
        }
        // Along the way of the key, and across it.
        let way = |p: &Part| {
            let (x, y) = ((p.rect[0] + p.rect[2]) / 2.0, (p.rect[1] + p.rect[3]) / 2.0);
            match key {
                Key::Up => (-y, x),
                Key::Left => (-x, y),
                Key::Right => (x, y),
                Key::Down | Key::Enter => (y, x),
            }
        };
        let next = if let Some((along, across)) = now.map(|part| way(part)) {
            let cost = |p: &&&Part| (way(p).0, (way(p).1 - across).abs());
            let order = |a: &&&Part, b: &&&Part| cost(a).partial_cmp(&cost(b)).unwrap_or(Ordering::Equal);
            let level = || parts.iter().filter(|p| !sideways || (way(p).1 - across).abs() < 8.0);
            // Past the last one it goes on with the first.
            level().filter(|p| way(p).0 > along + 1.0).min_by(order).or_else(|| level().min_by(order))
        } else {
            parts.iter().find(|part| part.scrolls.is_some()).or(parts.first())
        };
        let (id, rect, scrolls) = next.map(|part| (part.id, part.rect, part.scrolls))?;
        (self.chosen, self.pointer) = (Some(id), None);
        if let Some((n, ([_, t, _, b], _))) = scrolls.and_then(|n| Some((n, self.views()[n]?))) {
            // Brings it into view.
            let (top, bottom) = (rect[1] - t, rect[3] - b);
            self.scroll_to(n, self.scroll[n].target.clamp(bottom.min(top), top));
        }
        self.aim();
        None
    }

    /// Sends the highlight to what is chosen.
    fn aim(&mut self) {
        let chosen = self.here().find(|live| self.page.is_some() && Some(live.part.id) == self.chosen);
        // A drop lights up in its own shape.
        let round = |face: &Face| if let Face::Drop { radius, .. } = face { *radius } else { CORNERS };
        let chosen = chosen.map(|live| (live.part.rect, self.up_to(&live.part), round(&live.part.face)));
        let Some(([l, t, r, b], up, round)) = chosen else {
            self.cursor_alpha.target = 0.0;
            return;
        };
        let to = [l, t - up, r, b - up];
        if self.cursor_alpha.x < 0.05 {
            snap(&mut self.cursor, to);
            self.round.snap(round);
        }
        aim(&mut self.cursor, to);
        self.round.target = round;
        self.cursor_alpha.target = 1.0;
        self.moving = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::id;

    #[test]
    fn the_bar_itself_grows_and_is_the_bar_again() {
        let mut bubble = Bubble::default();
        bubble.stand_on((10.0, 200.0, 0.0));
        let mut page = Page { size: (600.0, 300.0), grows: true, first: Some(id(1)), ..Page::default() };
        page.put(1, [8.0, 8.0, 200.0, 240.0], Face::Area).does(|_| Then::Stay);
        bubble.show(page, 0.0, 900.0, |_| None);
        let shape = |bubble: &Bubble| bubble.shape().unwrap().0;
        assert_eq!(shape(&bubble), [-190.0, 0.0, 210.0, HEIGHT], "nothing jumps");
        assert_eq!(bubble.grown(), Some(0.0));
        while bubble.step(0.006) {
            assert!((shape(&bubble)[3] - HEIGHT).abs() < 0.01, "it never leaves the edge");
            assert!(bubble.parts().all(|part| part.clip[3] <= 0.0), "nothing covers the icons");
        }
        assert_eq!(shape(&bubble), [-290.0, HEIGHT - 300.0, 310.0, HEIGHT]);
        let (drop, alpha) = bubble.droplet().unwrap();
        assert_eq!((drop, alpha > 0.999), ([-282.0, HEIGHT - 292.0, -90.0, HEIGHT - 60.0], true));
        bubble.close();
        let mut last = shape(&bubble);
        while bubble.step(0.006) {
            last = shape(&bubble);
        }
        assert!(!bubble.is_on());
        let bar = [-190.0, 0.0, 210.0, HEIGHT];
        assert!(last.iter().zip(bar).all(|(a, b)| (a - b).abs() < 2.0), "{last:?}");
    }

    #[test]
    fn two_lists_of_a_page_scroll_each_on_its_own() {
        let mut page = Page { size: (400.0, 200.0), ..Page::default() };
        for (list, l) in [(0usize, 0.0), (1, 200.0)] {
            let first = page.parts.len();
            for n in 0..10usize {
                let t = n as f32 * 40.0;
                page.put((list, n), [l, t, l + 200.0, t + 40.0], Face::Area).does(|_| Then::Stay);
            }
            page.scroll(list, first, [l, 0.0, l + 200.0, 200.0], 400.0);
        }
        let mut bubble = Bubble::default();
        bubble.show(page, 0.0, 900.0, |_| None);
        let under = |bubble: &mut Bubble, x: f32| {
            bubble.pointer(Some((x, 20.0)));
            bubble.under_pointer().map(|part| part.id)
        };
        assert_eq!(
            [under(&mut bubble, 300.0), under(&mut bubble, 100.0)],
            [Some(id((1usize, 0usize))), Some(id((0usize, 0usize)))]
        );
        // The wheel turns the one under the pointer, to its end and no further.
        under(&mut bubble, 300.0);
        assert!(bubble.wheel(-100.0) && !bubble.wheel(-1.0));
        assert_eq!(
            [under(&mut bubble, 300.0), under(&mut bubble, 100.0)],
            [Some(id((1usize, 5usize))), Some(id((0usize, 0usize)))]
        );
        assert!(bubble.wheel(-100.0));
        assert_eq!(
            [under(&mut bubble, 300.0), under(&mut bubble, 100.0)],
            [Some(id((1usize, 5usize))), Some(id((0usize, 5usize)))]
        );
    }
}
