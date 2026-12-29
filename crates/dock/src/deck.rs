//! The windows as cards in the air. With Alt+Tab they fly out of their places, turn from one to the
//! next, and the chosen one flies back to where its window is, see `dock_core::cards`. With Win+Tab
//! all of them lie there at once, and all fly back, see `dock_core::views`.

use std::{
    rc::Rc,
    sync::mpsc::{Receiver, Sender, channel},
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    cards::{Head, LANDS, OPENS, PICKS, Pose, Round, SPREADS, TURNS, card, clear, head_of, soft, unit, way},
    config::{AltTab, WinTab},
    geometry::Rect,
    scenery::{Corner, Dyes, Look, Painter, Show, rounds},
    spring::Spring,
    switch::Way,
    views::{Own, View, beside},
};
use dock_render::{Card, CardStage, Drawn, FlightPicture, Names, Title, View as Drawing};
use dock_system::{
    actions::{is_maximised, pointer},
    gpu::Device,
    log,
    thumbnails::{Live, Place},
    window_list::seen_at,
    window_picture,
};
use windows::{Win32::Foundation::HWND, core::Result};

use crate::{
    bar::Frame,
    flights::Pane,
    news::{News, tell},
};

/// Springs here are made for lengths, so what goes from 0 to 1 goes to this instead.
const ALL: f32 = 100.0;
const CLOSES: (f32, f32) = (260.0, 29.0);
/// A card whose picture has just come is there after this long.
const COMES: f32 = 0.07;
/// The first picture comes sooner than this, or the cards are plain glass.
const PATIENCE: Duration = Duration::from_millis(250);
/// So many pixels the pictures of the first few have at most, those of all others together, and
/// that of the chosen one if its own is too small for it. However many windows there are, they
/// take no more memory than that.
const FIRST: usize = 3;
const EACH: f32 = 1e6;
const OTHERS: f32 = 3e6;
const SHARP: f32 = 1.4e6;
/// Of those that come one after the other, so many are read on both sides of the chosen one, and
/// kept a little longer than that.
const NEAR: f32 = 12.0;
const KEPT: f32 = 14.0;
/// Who stays that long on a window wants to see it well.
const STAYS: Duration = Duration::from_millis(90);
/// How large the chosen card is drawn at most, of what fits.
const LARGEST: f32 = 0.92;
/// Windows' own corners, and how far the glass below the chosen one reaches out.
const CORNER: f32 = 8.0;
const RIM: f32 = 13.0;
/// The last part of the way back the window itself is seen.
const LIVE: f32 = 0.16;
/// Less than this, of 1, is not seen any more.
const FAINT: f32 = 0.004;
/// The way back when all windows go at once.
const GATHERS: (f32, f32) = (210.0, 28.0);
/// How the space follows the pointer.
const LOOKS: (f32, f32) = (60.0, 15.0);
/// What moves by itself comes to rest once nobody has done anything for this long.
const RESTS: Duration = Duration::from_secs(8);
const FALLS_ASLEEP: f32 = 0.8;
/// How a card swings on its rope, and how far at most.
const SWINGS: (f32, f32) = (26.0, 1.5);
const WIDEST: f32 = 0.4;

/// The button that closes a window: half its size, of how high the line with the name is, and how
/// far around it a click still counts, at least this many points at 96 dpi.
const CROSS: f32 = 0.36;
const CROSS_HIT: f32 = 0.6;
const CROSS_LEAST: f32 = 9.0;

struct Held {
    window: WindowId,
    size: (f32, f32),
    picture: Option<FlightPicture>,
    /// It is read, or was.
    asked: bool,
    /// A better one, while it is the chosen one.
    sharp: Option<FlightPicture>,
    /// 0 to 1 once the picture has come.
    there: f32,
    /// Where its window is. `None` if it is minimised.
    home: Option<Rect>,
    /// It is maximised, and has no round corners.
    fills: bool,
    /// Where it was when the cards were dealt anew while they were still in the air.
    start: Option<Pose>,
    /// It is new among others in the air, and comes from this side.
    enters: f32,
    /// So many steps it still is from where it belongs, after another one went away.
    slip: Spring,
    /// How much it is the chosen one, up to `ALL`.
    pick: Spring,
    /// How far it swings, and how fast.
    swing: (f32, f32),
    /// So many windows are above it.
    below: usize,
    /// Its name is this one of these.
    name: Option<(Rc<Names>, usize)>,
    head: Head,
    corner: f32,
    /// Where it is now, without the line with its name and with it.
    whole: Pose,
    shown: Pose,
}

impl Held {
    /// It is there now, and so much of the line with its name.
    fn put(&mut self, pose: Pose, named: f32, scale: f32) {
        let tall = if self.name.is_some() { head_of(pose.h, scale) * named } else { 0.0 };
        (self.whole, self.shown, self.head.tall) = (pose, pose.with_head(tall), tall);
    }
}

/// What comes from the thread that reads pictures.
enum Come {
    Picture(WindowId, FlightPicture),
    Sharp(WindowId, FlightPicture),
    /// It has read all it was asked for.
    Done,
}

pub struct Deck {
    // Needs the pane, so it goes first.
    stage: CardStage,
    pane: Pane,
    /// What the pane covers.
    place: Rect,
    /// Where the cards are laid out.
    room: Rect,
    show: Show,
    dyes: Dyes,
    scale: f32,
    cards: Vec<Held>,
    /// Those of the page before, on their way out to the other side than `side`.
    gone: Vec<Held>,
    side: f32,
    /// The desktop, where it lies there, too.
    desktop: Option<(WindowId, Option<FlightPicture>)>,
    device: Device,
    /// Where the icons of the windows are.
    roots: Vec<Option<(f32, f32)>>,
    news: (Sender<Come>, Receiver<Come>),
    /// Pictures are read now, one thread at a time.
    busy: bool,
    /// The one a sharp picture was read of.
    looked: Option<WindowId>,
    /// Since when this one is chosen.
    stays: Instant,
    dealt: Instant,
    /// 0: every card is where its window is. `ALL`: the cards are laid out.
    open: Spring,
    /// From where they were to where they are laid out, both in the air.
    rise: Spring,
    turn: Spring,
    at: usize,
    /// In seconds, as long as anything lives. `awake`: how fast it goes by.
    time: f32,
    awake: f32,
    touched: Instant,
    /// Where the pointer is, from -1 to 1, and what the fisheye looks at, in points.
    pointer: [Spring; 2],
    eye: [Spring; 2],
    spin: f32,
    /// The one that flies to its place, if any, once nobody chooses any more.
    leaves: Option<Option<WindowId>>,
    drawn: bool,
    /// The live picture of that one.
    lent: Option<Live>,
    /// Others were in the air already, so nothing has to be waited for.
    again: bool,
    /// How much of the desktop was seen before anything was drawn.
    bare: f32,
    /// The card below the pointer, how much of its cross is there, and where the pointer was.
    hovered: Option<WindowId>,
    cross: f32,
    was_at: Option<(i32, i32)>,
    /// Where the pointer was when they came, as long as it has not moved.
    rests: Option<(i32, i32)>,
    /// The pointer went onto the cross or off it since the last frame.
    stale: bool,
    last: Option<Instant>,
}

/// What it needs to know to deal the cards.
pub struct Table<'a> {
    pub device: &'a Device,
    pub under: HWND,
    pub place: Rect,
    pub room: Rect,
    pub scale: f32,
    pub show: Show,
    pub dyes: Dyes,
    /// The window with the desktop on it.
    pub desktop: Option<WindowId>,
    /// The windows of the screen, the one on top first.
    pub order: &'a [WindowId],
    pub roots: Vec<Option<(f32, f32)>>,
    /// What the windows are called, in their order.
    pub names: Option<Names>,
}

impl Deck {
    /// Lays out these windows, of which the one `at` is chosen. `old` may still be in the air.
    /// `side`: from where come those that were not there before.
    pub fn deal(
        table: Table,
        windows: &[(WindowId, (f32, f32))],
        at: usize,
        side: f32,
        old: Option<Self>,
    ) -> Result<Self> {
        let Table { place, room, show, dyes, scale, .. } = table;
        let names = table.names.map(Rc::new);
        let fits = |deck: &Self| deck.place == place;
        let bare = old.as_ref().map(Self::backdrop);
        // What moves by itself goes on from where it was.
        let (time, spin, eye) =
            old.as_ref().map_or(Default::default(), |old| (old.time, old.spin, old.eye.map(|eye| eye.x)));
        let (mut known, stage) = match old.filter(fits) {
            Some(Self { cards, stage, pane, .. }) => (cards, Some((stage, pane))),
            None => (Vec::new(), None),
        };
        let again = stage.is_some();
        let bare = bare.unwrap_or(0.0);
        let (stage, pane) = match stage {
            Some(all) => all,
            None => {
                let pane = Pane::new()?;
                let stage = CardStage::new(table.device, pane.0, place)?;
                (stage, pane)
            }
        };
        pane.put(place, table.under)?;
        pane.catch(true);
        let cards = windows.iter().enumerate().map(|(n, &(window, size))| {
            let was = known.iter().position(|card| card.window == window).map(|at| known.swap_remove(at));
            let start = was.as_ref().filter(|was| was.there > 0.0).map(|was| was.whole);
            Held {
                window,
                size: card(size, room),
                there: if was.as_ref().is_some_and(|was| was.picture.is_some()) { 1.0 } else { 0.0 },
                enters: if start.is_none() { side } else { 0.0 },
                picture: was.and_then(|was| was.picture),
                // What it looks like may have changed since.
                asked: false,
                sharp: None,
                home: seen_at(window),
                fills: is_maximised(window),
                start,
                slip: Spring::new(0.0, TURNS.0, TURNS.1),
                pick: Spring::new(0.0, PICKS.0, PICKS.1),
                swing: (0.0, 0.0),
                below: table.order.iter().position(|other| *other == window).unwrap_or(table.order.len()),
                name: names.clone().map(|names| (names, n)),
                head: Head::default(),
                corner: 0.0,
                whole: Pose::default(),
                shown: Pose::default(),
            }
        });
        let mut cards: Vec<_> = cards.collect();
        known.retain(|card| side != 0.0 && card.there > 0.0);
        for card in &mut known {
            card.start = Some(card.whole);
        }
        let desktop = table.desktop.filter(|_| show == Show::All(WinTab::Desk));
        let (k, c) = if matches!(show, Show::All(_)) { SPREADS } else { OPENS };
        // They come down on their ropes, and swing a little.
        for (n, card) in cards.iter_mut().enumerate() {
            card.swing.1 = if n.is_multiple_of(2) { 1.1 } else { -1.1 };
        }
        let mut open = Spring::new(if again { ALL } else { 0.0 }, k, c);
        open.target = ALL;
        let mut rise = Spring::new(if again { 0.0 } else { ALL }, OPENS.0, OPENS.1);
        rise.target = ALL;
        // They are still on their way when the first step is made.
        let mut turn = Spring::new(at.saturating_sub(1) as f32 * ALL, TURNS.0, TURNS.1);
        turn.target = at as f32 * ALL;
        let mut deck = Self {
            stage,
            pane,
            place,
            room,
            show,
            dyes,
            scale,
            cards,
            gone: known,
            side,
            desktop: desktop.map(|desktop| (desktop, None)),
            roots: table.roots,
            device: table.device.clone(),
            news: channel(),
            busy: false,
            looked: None,
            stays: Instant::now(),
            dealt: Instant::now(),
            open,
            rise,
            turn,
            at,
            time,
            awake: 1.0,
            touched: Instant::now(),
            pointer: [Spring::new(0.0, LOOKS.0, LOOKS.1); 2],
            eye: eye.map(|eye| Spring::new(eye, SPREADS.0, SPREADS.1)),
            spin,
            leaves: None,
            drawn: false,
            lent: None,
            again,
            bare,
            hovered: None,
            cross: 0.0,
            was_at: None,
            rests: pointer(),
            stale: false,
            last: None,
        };
        deck.read();
        Ok(deck)
    }

    /// Begins to read the pictures that are wanted now and not there, those that are seen first
    /// before the others. Forgets those that are far away.
    fn read(&mut self) {
        if self.busy || self.leaves() {
            return;
        }
        let (count, at, turns) = (self.cards.len(), self.at, matches!(self.show, Show::Turns(_)));
        let far = |n: usize| if turns { way(at, n, count).abs() } else { 0.0 };
        for (n, card) in self.cards.iter_mut().enumerate().filter(|(n, _)| far(*n) > KEPT) {
            debug_assert!(n != at);
            (card.picture, card.sharp, card.asked, card.there) = (None, None, false, 0.0);
        }
        let mut near: Vec<_> = (0..count).filter(|n| far(*n) <= NEAR).collect();
        near.sort_by_key(|n| if turns { (far(*n) * 2.0) as usize } else { self.cards[*n].below });
        let others = OTHERS / near.len().saturating_sub(FIRST).max(1) as f32;
        let mut wants = Vec::new();
        for (rank, n) in near.into_iter().enumerate().filter(|(_, n)| !self.cards[*n].asked) {
            wants.push((
                self.cards[n].window,
                within(self.cards[n].size, if rank < FIRST { EACH } else { others.min(EACH) }),
            ));
        }
        // It is seen from far away, and darker.
        if let Some((desktop, None)) = &self.desktop
            && !self.drawn
        {
            wants.push((*desktop, within((self.place.width() as f32, self.place.height() as f32), EACH)));
        }
        let sharp = wants.is_empty();
        if sharp && self.wants_sharp() && self.stays.elapsed() >= STAYS {
            let card = &self.cards[at];
            self.looked = Some(card.window);
            wants.push((card.window, within(card.size, SHARP)));
        }
        if wants.is_empty() {
            return;
        }
        for card in self.cards.iter_mut().filter(|card| wants.iter().any(|(window, _)| *window == card.window)) {
            card.asked = true;
        }
        self.busy = true;
        let (device, all) = (self.device.clone(), Last(self.news.0.clone()));
        window_picture::read_all(wants, move |window, picture| {
            if let Ok(picture) = FlightPicture::new(&device, picture.size, picture.bgra) {
                let come = if sharp { Come::Sharp(window, picture) } else { Come::Picture(window, picture) };
                // Nobody waits for it any more if the cards have gone.
                if all.0.send(come).is_err() {
                    return false;
                }
                tell(News::Picture);
            }
            true
        });
    }

    /// Whether the chosen card is larger than its picture, and nothing was done about that.
    fn wants_sharp(&self) -> bool {
        self.cards.get(self.at).is_some_and(|card| {
            let small = |picture: &FlightPicture| (picture.size.0 as f32) < 0.8 * card.shown.w.min(card.size.0);
            card.picture.as_ref().is_some_and(small) && self.looked != Some(card.window) && !self.leaves()
        })
    }

    /// Takes the pictures that have come. Returns whether there are any.
    fn take_pictures(&mut self) -> bool {
        let mut any = false;
        for come in self.news.1.try_iter() {
            any = true;
            match come {
                Come::Done => self.busy = false,
                Come::Picture(window, picture) => match &mut self.desktop {
                    Some((desktop, there)) if *desktop == window => *there = Some(picture),
                    _ => {
                        if let Some(card) = self.cards.iter_mut().find(|card| card.window == window) {
                            card.picture = Some(picture);
                        }
                    }
                },
                Come::Sharp(window, picture) => {
                    let mut picture = Some(picture);
                    for card in &mut self.cards {
                        card.sharp = picture.take_if(|_| card.window == window);
                    }
                }
            }
        }
        any
    }

    /// Whether there is a card for each of them.
    pub fn has(&self, windows: &[WindowId]) -> bool {
        windows.iter().all(|window| self.cards.iter().any(|card| card.window == *window))
    }

    /// Follows what is chosen, and leaves out the windows that are gone.
    pub fn follow(&mut self, windows: &[WindowId], at: usize) {
        let count = self.cards.len();
        if windows.len() < count {
            let before: Vec<_> = (0..count).map(|n| (self.cards[n].window, self.steps(n))).collect();
            // In the ways without steps the others go over to their new places.
            for card in &mut self.cards {
                card.start = Some(card.whole);
            }
            if matches!(self.show, Show::All(_)) {
                (self.rise.x, self.rise.v) = (0.0, 0.0);
                let mut kept = self.cards.iter().map(|card| windows.contains(&card.window));
                self.roots.retain(|_| kept.next().unwrap_or(true));
            }
            self.cards.retain(|card| windows.contains(&card.window));
            self.at = at;
            (self.touched, self.stays, self.looked) = (Instant::now(), Instant::now(), None);
            self.turn.snap(at as f32 * ALL);
            for n in 0..self.cards.len() {
                let was = before.iter().find(|(window, _)| *window == self.cards[n].window);
                self.cards[n].slip.snap(0.0);
                let now = self.steps(n);
                self.cards[n].slip.x = was.map_or(0.0, |(_, was)| (was - now) * ALL);
            }
        } else if at != self.at {
            self.turn.target += way(self.at, at, count) * ALL;
            self.at = at;
            (self.touched, self.stays, self.looked) = (Instant::now(), Instant::now(), None);
            if let Some(card) = self.cards.get_mut(at) {
                card.swing.1 += 0.9;
            }
        }
    }

    /// Nobody chooses any more: `window` flies to its place, or all of them go.
    pub fn leave(&mut self, window: Option<WindowId>) {
        self.pane.catch(false);
        self.leaves = Some(window);
        let (k, c) = if matches!(self.show, Show::All(_)) { GATHERS } else { CLOSES };
        (self.open.k, self.open.c, self.open.target) = (k, c, 0.0);
        for card in &mut self.cards {
            (card.home, card.fills) = (seen_at(card.window), is_maximised(card.window));
        }
        if let (Some(window), Show::Turns(_)) = (window, self.show) {
            // Without it the picture of the card is seen to the end.
            self.lent = Live::new(self.pane.0.0 as WindowId, window);
        }
    }

    pub fn leaves(&self) -> bool {
        self.leaves.is_some()
    }

    /// Whether the cards have begun to fly.
    pub fn is_out(&self) -> bool {
        self.open.x > ALL * 0.1
    }

    /// The part of the screen the card of this window takes up now.
    pub fn place_of(&self, window: WindowId) -> Option<Rect> {
        let pose = self.cards.iter().find(|card| card.window == window && card.there > 0.0)?.shown;
        Some(Rect::around(
            [pose.x - pose.w / 2.0, pose.y - pose.h / 2.0, pose.x + pose.w / 2.0, pose.y + pose.h / 2.0],
            0.0,
        ))
    }

    /// The window whose card is seen at this point.
    pub fn window_at(&self, (x, y): (i32, i32)) -> Option<WindowId> {
        let at = (x as f32 + 0.5, y as f32 + 0.5);
        let hit = |card: &&Held| card.shown.alpha > 0.3 && card.shown.is_at(unit(self.room), at);
        let top = |a: &&Held, b: &&Held| a.shown.depth.total_cmp(&b.shown.depth);
        self.cards.iter().filter(hit).max_by(top).map(|card| card.window)
    }

    /// The window beside the chosen one, this way.
    pub fn beside(&self, way: Way) -> Option<WindowId> {
        // Where they belong, not where they happen to be.
        let size = |card: &Held| card.size;
        let laid: Vec<_> = match self.show {
            Show::All(_) => {
                let view = View { time: 0.0, pointer: (0.0, 0.0), open: 1.0, ..self.view() };
                self.cards.iter().enumerate().map(|(n, card)| view.lay(n, Own::default(), size(card))).collect()
            }
            Show::Turns(_) => return None,
        };
        beside(&laid, self.at, way).map(|n| self.cards[n].window)
    }

    /// The pointer moved there. Returns the window it chooses by that.
    pub fn look(&mut self, (x, y): (i32, i32)) -> Option<WindowId> {
        // Windows also says so when only what is below the pointer changed.
        let was = self.was_at.replace((x, y)).or(self.rests.take());
        if was.is_none_or(|was| was == (x, y)) {
            return None;
        }
        self.stale |= was.is_some_and(|was| self.is_on_cross(was)) != self.is_on_cross((x, y));
        // The way to its cross may lead over another card.
        if !self.is_on_cross((x, y)) {
            self.hovered = self.window_at((x, y));
        }
        // Of those that go by one after the other only a click chooses one.
        let Show::All(style) = self.show else { return None };
        let share =
            |at: i32, from: i32, long: i32| ((at - from) as f32 / long.max(1) as f32 * 2.0 - 1.0).clamp(-1.0, 1.0);
        let to = [share(x, self.place.l, self.place.width()), share(y, self.place.t, self.place.height())];
        let moved = to[0] - self.pointer[0].target / ALL;
        for (spring, to) in self.pointer.iter_mut().zip(to) {
            spring.target = to * ALL;
        }
        if style == WinTab::Line {
            // It brushes past the windows.
            for card in &mut self.cards {
                let near = ((x as f32 - card.shown.x) / card.shown.w.max(1.0)).powi(2)
                    + ((y as f32 - card.shown.y) / card.shown.h.max(1.0)).powi(2);
                card.swing.1 -= (moved * 5.0).clamp(-0.5, 0.5) * (-near * 1.6).exp();
            }
        }
        self.touched = Instant::now();
        // The planets would come and go below the pointer.
        self.hovered.filter(|_| style != WinTab::Planets && self.is_out())
    }

    /// Where the cross of the card below the pointer is, and how high the line it is in.
    fn cross_at(&self) -> Option<((f32, f32), f32)> {
        let card = self.cards.iter().find(|card| Some(card.window) == self.hovered)?;
        let at = (card.head.cross, (card.head.tall - card.shown.h) / 2.0);
        (card.shown.alpha > 0.3 && card.head.tall > 0.0)
            .then(|| (card.shown.seen_at(unit(self.room), at), card.head.tall))
    }

    fn is_on_cross(&self, (x, y): (i32, i32)) -> bool {
        let near = |((cx, cy), tall): ((f32, f32), f32)| {
            (x as f32 - cx).hypot(y as f32 - cy) <= (CROSS_HIT * tall).max(CROSS_LEAST * self.scale)
        };
        self.cross_at().is_some_and(near)
    }

    /// The window whose cross is there.
    pub fn crossed_at(&self, at: (i32, i32)) -> Option<WindowId> {
        self.hovered.filter(|_| self.is_on_cross(at))
    }

    /// Whether the desktop behind the cards is to be seen, and how much of it.
    pub fn backdrop(&self) -> f32 {
        let open = self.open.x / ALL;
        let there = clear(open / if self.leaves() { LIVE } else { 0.06 });
        if !matches!(self.show, Show::All(_)) {
            0.0
        } else if self.drawn {
            there.max(if self.leaves() { 0.0 } else { self.bare })
        } else {
            self.bare
        }
    }

    /// Whether anything still moves, or is waited for.
    pub fn moves(&self) -> bool {
        let still = |spring: &Spring| spring.x == spring.target && spring.v == 0.0;
        !self.drawn
            || self.stale
            || self.leaves.is_some()
            || ![&self.open, &self.rise, &self.turn].into_iter().chain(&self.pointer).chain(&self.eye).all(still)
            || self.cards.iter().any(|card| {
                !still(&card.slip)
                    || !still(&card.pick)
                    || card.picture.is_some() && card.there < 1.0
                    || card.swing.1 != 0.0
            })
            || self.show.lives() && self.awake > 0.0
            || self.cross != self.cross_to()
            || self.wants_sharp()
    }

    fn cross_to(&self) -> f32 {
        if self.cross_at().is_some() && !self.leaves() { 1.0 } else { 0.0 }
    }

    fn round(&self) -> Round {
        let style = if let Show::Turns(style) = self.show { style } else { AltTab::Fan };
        Round { style, count: self.cards.len(), turn: self.turn.x / ALL, time: self.time, room: self.room }
    }

    fn view(&self) -> View {
        let part = |spring: &Spring| spring.x / ALL;
        View {
            style: if let Show::All(style) = self.show { style } else { WinTab::Windows },
            count: self.cards.len(),
            room: self.room,
            time: self.time,
            pointer: (part(&self.pointer[0]), part(&self.pointer[1])),
            eye: (self.eye[0].x, self.eye[1].x),
            spin: self.spin,
            open: part(&self.open),
        }
    }

    fn steps(&self, n: usize) -> f32 {
        self.round().steps(n) + self.cards[n].slip.x / ALL
    }

    fn own(&self, n: usize) -> Own {
        Own { pick: self.cards[n].pick.x / ALL, swing: self.cards[n].swing.0 }
    }

    fn pose(&self, n: usize) -> Pose {
        let card = &self.cards[n];
        let laid = match self.show {
            Show::Turns(_) => self.round().lay(self.steps(n), card.size),
            Show::All(_) => self.view().lay(n, self.own(n), card.size),
        };
        let rise = self.rise.x / ALL;
        let laid = match card.start {
            Some(start) => start.mix(laid, rise),
            None if card.enters != 0.0 => {
                let x = laid.x + card.enters * (1.0 - rise) * self.room.width() as f32 * 0.3;
                Pose { x, alpha: laid.alpha * clear(rise), ..laid }
            }
            None => laid,
        };
        let open = self.open.x / ALL;
        // One without a place comes out of the depth and goes back there.
        let home = card.home.filter(|home| home.intersects(self.place)).map_or_else(
            || Pose { w: laid.w * 0.6, h: laid.h * 0.6, alpha: 0.0, near: 0.0, ..laid },
            |home| Pose { depth: laid.depth, ..Pose::flat(home) },
        );
        let mut pose = home.mix(laid, open);
        if matches!(self.show, Show::All(_)) {
            // On the way they lie on top of each other as their windows do.
            if open < 0.96 {
                pose.depth = -(card.below as f32);
            }
            if self.leaves.is_some_and(|window| window == Some(card.window)) {
                pose.depth = f32::MAX;
            }
            pose.alpha *= card.there * if self.leaves() { clear(open / LIVE) } else { 1.0 };
            return pose;
        }
        let fades = match self.leaves {
            None => clear(open * 5.0),
            Some(window) if window == Some(card.window) => {
                pose.depth = f32::MAX;
                1.0
            }
            Some(_) => clear(open * 1.6 - 0.4),
        };
        pose.alpha *= fades * card.there;
        pose
    }

    /// Moves everything on and draws it. `None` once it is over. `speed`: 1 is usual, and the cards
    /// are `fast` times as fast as that.
    pub fn step(&mut self, now: Instant, beat: Duration, (speed, fast): (f32, f32), calm: bool) -> Option<Frame> {
        let fresh = self.take_pictures() || !self.drawn;
        self.read();
        let nothing = Some(Frame { interval: None, drawn: Drawn { gpu_ms: None, shown: None } });
        let there = |card: &Held| card.picture.is_some();
        // All of them leave their places at once, so they wait for each other. Of some windows there
        // is no picture.
        let some = match self.show {
            Show::Turns(_) => self.cards.iter().any(there),
            Show::All(_) => {
                !self.busy
                    || self.cards.iter().all(there) && self.desktop.as_ref().is_none_or(|(_, there)| there.is_some())
            }
        };
        let late = self.dealt.elapsed() > PATIENCE;
        if !some && !late && !self.again && self.leaves.is_none() {
            return nothing;
        }
        if !fresh && !self.moves() {
            self.last = None;
            return nothing;
        }
        let interval = self.last.replace(now).map(|last| now - last);
        let dt = interval.unwrap_or(beat).as_secs_f32() * speed;
        self.live(dt, fast, calm);
        for spring in [&mut self.open, &mut self.rise, &mut self.turn] {
            if calm {
                spring.snap(spring.target);
            } else {
                spring.step_fast(dt, fast);
            }
        }
        for card in &mut self.cards {
            card.slip.step_fast(dt, fast);
            if card.picture.is_some() || late || !self.busy && matches!(self.show, Show::All(_)) {
                // Lying where their windows are, all at once, they need not fade in.
                let first = !self.drawn && !self.again && matches!(self.show, Show::All(_));
                card.there = if calm || first { 1.0 } else { (card.there + dt * fast / COMES).min(1.0) };
            }
        }
        // Where all fade away, nobody sees the very last of it.
        let last = if matches!(self.show, Show::All(_)) { LIVE * ALL * FAINT } else { 0.0 };
        if self.leaves.is_some() && self.open.x <= last {
            return None;
        }
        let (open, unit, scale) = ((self.open.x / ALL).clamp(0.0, 1.0), unit(self.room), self.scale);
        let Look { round, dark, wet, mirrored } = self.show.look();
        // On the way to its place it becomes the window alone.
        let named = soft(clear((open - 0.2) / 0.6));
        for n in 0..self.cards.len() {
            let pose = self.pose(n);
            self.cards[n].put(pose, named, scale);
        }
        // They go by below a pointer that rests.
        if let (Show::Turns(_), Some(at)) = (self.show, self.was_at.filter(|at| !self.is_on_cross(*at))) {
            self.hovered = self.window_at(at);
        }
        let rise = clear(self.rise.x / ALL);
        if rise > 0.6 || self.leaves() {
            self.gone.clear();
        }
        for card in &mut self.gone {
            let Some(was) = card.start else { continue };
            let x = was.x - self.side * rise * self.room.width() as f32 * 0.3;
            let pose = Pose { x, alpha: was.alpha * (1.0 - rise / 0.6), near: 0.0, depth: was.depth - 1e6, ..was };
            card.put(pose, named, scale);
        }
        for card in self.cards.iter_mut().chain(&mut self.gone) {
            let (pose, own) = (card.shown, if card.fills { 0.0 } else { CORNER * scale });
            let rounder = (round * unit * rounds(&pose, card.size.0, wet)).min(pose.w.min(pose.h) * 0.49);
            card.corner = own + (rounder - own) * open;
            let closes = if Some(card.window) == self.hovered { self.cross } else { 0.0 };
            card.head = Head::of(pose.w, card.corner, card.head.tall, closes);
        }
        let (below, above) = self.scenery(clear(self.open.x / ALL * 1.3 - 0.3));
        let mut order: Vec<&Held> = self.cards.iter().chain(&self.gone).filter(|card| card.shown.alpha > 0.0).collect();
        order.sort_by(|a, b| a.shown.depth.total_cmp(&b.shown.depth));
        let desk = self.desktop.as_ref().and_then(|(_, picture)| {
            let whole = Pose { depth: -1e9, ..Pose::flat(self.place) };
            let to = self.view().desk((self.place.width() as f32, self.place.height() as f32))?;
            let fades = if self.leaves() { clear(open / LIVE) } else { 1.0 };
            Some(Card {
                pose: Pose { alpha: fades, ..whole.mix(to, self.open.x / ALL) },
                picture: Some(picture.as_ref()?),
                corner: 34.0 * unit * open,
                rim: 0.0,
                dark: 0.25 * open,
                wet: 0.0,
                mirrored: false,
                title: None,
            })
        });
        let looks = order.into_iter().map(|card| {
            let pose = card.shown;
            Card {
                pose,
                picture: card.sharp.as_ref().or(card.picture.as_ref()),
                corner: card.corner,
                rim: RIM * unit * pose.near * open,
                dark: dark * (1.0 - pose.near) * open,
                // The chosen one can be seen without anything over it.
                wet: if wet { open * (1.0 - 0.75 * pose.near) } else { 0.0 },
                mirrored: mirrored && open > 0.5,
                title: card.name.as_ref().map(|(names, at)| Title { head: card.head, names, at: *at }),
            }
        });
        let all: Vec<_> = desk.into_iter().chain(looks).collect();
        // Each lies on its window by then, and one window covers the other.
        let as_one = self.leaves() && matches!(self.show, Show::All(_)) && open < LIVE;
        let view = Drawing { below: &below, cards: &all, above: &above, unit, scale, clip: None, as_one };
        let gpu_ms = self.stage.show(&[view], beat);
        let gpu_ms = gpu_ms.inspect_err(|e| log!("switch: the cards could not be drawn: {e}")).ok()?;
        (self.drawn, self.stale) = (true, false);
        if let (Some(Some(window)), Show::Turns(_)) = (self.leaves, self.show) {
            self.see(window, open);
        }
        Some(Frame { interval, drawn: Drawn { gpu_ms, shown: None } })
    }

    /// Moves on what moves by itself, and what follows the pointer and the chosen one.
    fn live(&mut self, dt: f32, fast: f32, calm: bool) {
        let asleep = calm || self.touched.elapsed() > RESTS;
        let to = if asleep { 0.0 } else { 1.0 };
        let step = dt / FALLS_ASLEEP;
        self.awake = if calm { 0.0 } else { self.awake + (to - self.awake).clamp(-step, step) };
        self.time += dt * self.awake;
        let (to, step) = (self.cross_to(), if calm { 1.0 } else { dt / 0.12 });
        self.cross += (to - self.cross).clamp(-step, step);
        let Show::All(style) = self.show else { return };
        self.spin += dt * 0.13 * self.awake;
        let chosen = self.cards.get(self.at).map(|card| card.shown).filter(|_| self.open.x > ALL * 0.9);
        if let Some(chosen) = chosen.filter(|_| style == WinTab::Lens) {
            let (unit, [l, t, r, b]) = (unit(self.room), self.room.edges());
            self.eye[0].target = (chosen.x - (l + r) / 2.0) / unit;
            self.eye[1].target = (chosen.y - (t + b) / 2.0) / unit;
        }
        let (k, c) = if style == WinTab::Planets { LANDS } else { PICKS };
        let leaves = self.leaves();
        // Or its cross would swing away from below the pointer.
        let held = self.hovered.filter(|_| !leaves && self.was_at.is_some_and(|at| self.is_on_cross(at)));
        for (n, card) in self.cards.iter_mut().enumerate() {
            (card.pick.k, card.pick.c) = (k, c);
            card.pick.target = if n == self.at && !leaves { ALL } else { 0.0 };
            if held == Some(card.window) {
                card.swing.1 = 0.0;
            } else if style == WinTab::Line && !calm {
                let (at, speed) = &mut card.swing;
                *speed += (-SWINGS.0 * *at - SWINGS.1 * *speed) * dt;
                *at = (*at + *speed * dt).clamp(-WIDEST, WIDEST);
                if at.abs() < 0.0005 && speed.abs() < 0.002 {
                    (*at, *speed) = (0.0, 0.0);
                }
            } else {
                card.swing = (0.0, 0.0);
            }
        }
        for spring in
            self.pointer.iter_mut().chain(&mut self.eye).chain(self.cards.iter_mut().map(|card| &mut card.pick))
        {
            if calm {
                spring.snap(spring.target);
            } else {
                spring.step_fast(dt, fast);
            }
        }
    }

    /// What there is around the cards: below them, and above.
    fn scenery(&self, there: f32) -> (Vec<Corner>, Vec<Corner>) {
        let painter = || Painter::new(self.room, self.place, there).dyed(self.dyes);
        let (mut below, mut above) = (painter(), painter());
        if there > 0.0 {
            match self.show {
                Show::Turns(_) => self.round().scenery(self.turn.v / ALL, &mut below),
                Show::All(_) => {
                    let cards: Vec<_> = (0..self.cards.len()).map(|n| (self.cards[n].shown, self.own(n))).collect();
                    self.view().scenery(&cards, &self.roots, &mut below, &mut above);
                }
            }
            if let Some((at, tall)) = self.cross_at() {
                // Red is red on any dock.
                above.dyes = None;
                above.cross(
                    at,
                    CROSS * tall / unit(self.room),
                    self.cross,
                    self.was_at.is_some_and(|at| self.is_on_cross(at)),
                );
            }
        }
        (below.corners, above.corners)
    }

    /// Near its place the picture gives way to the window itself, which is sharper and goes on.
    fn see(&mut self, window: WindowId, open: f32) {
        let Some(pose) = self.cards.iter().find(|card| card.window == window).map(|card| card.shown) else { return };
        if open < LIVE {
            let (x, y) = (pose.x - self.place.l as f32, pose.y - self.place.t as f32);
            let edges = [x - pose.w / 2.0, y - pose.h / 2.0, x + pose.w / 2.0, y + pose.h / 2.0].map(f32::round);
            let [l, t, r, b] = edges.map(|edge| edge as i32);
            let rect = Rect { l, t, r, b };
            let alpha = (1.0 - open / LIVE) * 1.4;
            let place = Place { alpha: alpha.min(1.0), ..Place::whole(window, rect) };
            self.lent.iter().for_each(|lent| lent.put(place));
        }
    }

    pub fn hide(&self) {
        self.pane.hide();
    }
}

/// Tells when it goes that the pictures have all been read, or that there is no thread for it.
struct Last(Sender<Come>);

impl Drop for Last {
    fn drop(&mut self) {
        let _ = self.0.send(Come::Done);
        tell(News::Picture);
    }
}

/// How large a picture of this card is read if it has so many pixels at most.
fn within((w, h): (f32, f32), most: f32) -> (i32, i32) {
    let less = (most / (w * h).max(1.0)).sqrt().min(LARGEST);
    ((w * less).round() as i32, (h * less).round() as i32)
}
