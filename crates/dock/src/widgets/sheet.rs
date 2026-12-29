//! What the pages of the widgets are made of: titles, buttons, sliders, lists, graphs and the
//! line one types into. Lengths are in units of 1/96 inch.

use std::{hash::Hash, rc::Rc};

use dock_core::{clock::weekday_short, row::ItemKey};
use dock_render::Align;
use dock_system::actions::open;

use super::{Known, PAST, percent};
use crate::{
    content::Content,
    page::{
        DEEP, FILL, Face, GROOVE, INK, LINE, Page, Part, PartId, SOFT, Slide, Then, Width, block, id, symbol, text,
    },
};

pub const WIDE: f32 = 320.0;
pub const L: f32 = 16.0;
pub const R: f32 = WIDE - L;
pub const ROW: f32 = 36.0;
/// A list gets no taller than this before it scrolls.
const TALLEST: f32 = 330.0;
const KNOB: f32 = 14.0;

/// How large and heavy letters are, and their colour.
pub type Pen = (f32, u16, [f32; 4]);

/// A round button: what names it, its sign, the words below, and what it does.
pub type Round = (&'static str, char, &'static str, fn(&mut Content));

/// Something that is set by dragging along a line.
pub struct Knob<S> {
    /// Names it.
    pub key: PartId,
    /// How far along it is, and how far a key moves it.
    pub at: f32,
    pub step: f32,
    pub sets: S,
}

/// A page, from the top down.
pub struct Sheet<'a> {
    pub content: &'a Content,
    pub known: &'a Known,
    pub width: Width<'a>,
    pub page: Page,
    pub y: f32,
    wide: f32,
}

impl<'a> Sheet<'a> {
    pub fn new(content: &'a Content, width: Width<'a>, y: f32) -> Self {
        Self { content, known: &content.shelf.known, width, page: Page::default(), y, wide: WIDE }
    }

    pub fn done(self, over: ItemKey, name: PartId) -> Page {
        Page { size: (self.wide, self.y + 8.0), over: Some(over), keeps: Some(name), ..self.page }
    }

    /// What `draw` puts stands beside all there is from `top` down: some things are easier to look
    /// over side by side than one below the other.
    pub fn beside(&mut self, top: f32, draw: impl FnOnce(&mut Self)) {
        self.column(1, top, draw);
        self.put("beside", [WIDE, top, WIDE + 1.0, self.y], block(0.0, LINE));
    }

    /// What `draw` puts stands `n` pages to the right, from `top` down.
    pub fn column(&mut self, n: usize, top: f32, draw: impl FnOnce(&mut Self)) {
        let (foot, first, by) = (self.y, self.page.parts.len(), n as f32 * WIDE);
        self.y = top;
        draw(self);
        self.page.shift(first, by);
        (self.y, self.wide) = (self.y.max(foot), self.wide.max(by + WIDE));
    }

    pub fn accent(&self, alpha: f32) -> [f32; 4] {
        let [r, g, b, _] = self.content.config.options.skin.accent.rgba();
        [r, g, b, alpha]
    }

    pub fn put(&mut self, what: impl Hash, rect: [f32; 4], face: Face) -> &mut Part {
        self.page.put(("widget page", what), rect, face)
    }

    fn words(&mut self, what: impl Hash, rect: [f32; 4], words: impl Into<String>, pen: Pen, align: Align) {
        self.put(what, rect, text(words, pen.0, pen.1, pen.2, rect[2] - rect[0], align));
    }

    pub fn left(&mut self, what: impl Hash, rect: [f32; 4], words: impl Into<String>, pen: Pen) {
        self.words(what, rect, words, pen, Align::Left);
    }

    pub fn middle(&mut self, what: impl Hash, rect: [f32; 4], words: impl Into<String>, pen: Pen) {
        self.words(what, rect, words, pen, Align::Middle);
    }

    pub fn right(&mut self, what: impl Hash, rect: [f32; 4], words: impl Into<String>, pen: Pen) {
        self.words(what, rect, words, pen, Align::Right);
    }

    /// Takes clicks on a whole row that begins here.
    pub fn area(&mut self, key: impl Hash, tall: f32, does: impl Fn(&mut Content) -> Then + 'static) -> &mut Part {
        let (t, b) = (self.y, self.y + tall);
        self.put((key, "row"), [L - 8.0, t, R + 8.0, b], Face::Area).does(does)
    }

    pub fn title(&mut self, words: &str, more: &str) {
        let (t, b) = (self.y - 2.0, self.y + 24.0);
        let to = if more.is_empty() { R } else { R - 120.0 };
        self.left(("title", words), [L, t, to, b], words, (15.0, 600, INK));
        if !more.is_empty() {
            self.right(("title more", words), [R - 120.0, t, R, b], more, (12.0, 400, SOFT));
        }
        self.y = b + 6.0;
    }

    /// Only words, where there is nothing to list.
    pub fn nothing(&mut self, words: &[&str]) {
        for line in words {
            self.left(("nothing", line), [L, self.y, R, self.y + 20.0], *line, (13.0, 400, SOFT));
            self.y += 20.0;
        }
        self.y += 6.0;
    }

    /// A line of small print.
    pub fn small_print(&mut self, words: &str, colour: [f32; 4]) {
        self.left(("print", words), [L, self.y, R, self.y + 20.0], words, (12.0, 400, colour));
        self.y += 24.0;
    }

    pub fn line(&mut self, name: &str) {
        self.y += 6.0;
        self.put(("line", name), [L, self.y, R, self.y + 1.0], block(0.0, LINE));
        self.y += 7.0;
    }

    pub fn button(&mut self, sign: char, name: &str, does: impl Fn(&mut Content) -> Then + 'static) {
        let (t, b) = (self.y, self.y + ROW);
        self.put(("button", name), [L - 8.0, t, R + 8.0, b], Face::Area).does(does);
        self.put(("button sign", name), [L, t, L + 20.0, b], symbol(sign, 14.0, INK));
        self.left(("button name", name), [L + 32.0, t, R, b], name, (13.0, 400, INK));
        self.y = b;
    }

    /// A button for something Windows knows, such as a page of its settings.
    pub fn link(&mut self, sign: char, name: &str, target: &'static str) {
        self.button(sign, name, move |_| {
            open(target, |_| {});
            Then::Leave
        });
    }

    /// One of several, with a sign at the one that is chosen.
    pub fn choice(
        &mut self,
        key: impl Hash + Copy,
        name: &str,
        on: bool,
        does: impl Fn(&mut Content) -> Then + 'static,
    ) {
        let (t, b, accent) = (self.y, self.y + ROW, self.accent(1.0));
        self.area(key, ROW, does);
        if on {
            self.put((key, "on"), [L, t, L + 20.0, b], symbol('\u{E73E}', 13.0, accent));
        }
        self.left((key, "name"), [L + 32.0, t, R, b], name, (13.0, if on { 600 } else { 400 }, INK));
        self.y = b;
    }

    /// Choices of the same kind beside each other.
    pub fn tiles<T: Copy + 'static>(&mut self, all: &[(&str, T)], does: fn(&mut Content, T)) {
        const GAP: f32 = 8.0;
        let wide = (R - L + GAP) / all.len() as f32 - GAP;
        for (n, (name, what)) in all.iter().enumerate() {
            let (l, what) = (L + n as f32 * (wide + GAP), *what);
            let rect = [l, self.y, l + wide, self.y + 38.0];
            self.put(("choice", name), rect, block(11.0, FILL)).does(move |content| {
                does(content, what);
                Then::Stay
            });
            self.put(("choice name", name), rect, text(*name, 13.0, 600, INK, wide - 4.0, Align::Middle));
        }
        self.y += 46.0;
    }

    /// What `draw` lists scrolls once it is too tall.
    pub fn list(&mut self, draw: impl FnOnce(&mut Self)) {
        self.list_within(TALLEST, draw);
    }

    /// No taller than `most`, nor than the screen has room for.
    pub fn list_within(&mut self, most: f32, draw: impl FnOnce(&mut Self)) {
        let (first, top) = (self.page.parts.len(), self.y);
        draw(self);
        let tall = self.y - top;
        let most = most.min(self.content.panels.tall - top - 24.0).max(90.0);
        if tall > most {
            self.y = top + most;
            self.page.scroll(0, first, [L - 8.0, top, R + 8.0, self.y], tall);
        }
    }

    /// A cross at the end of a row that takes it away.
    pub fn cross(&mut self, key: impl Hash + Copy, (t, b): (f32, f32), drops: impl Fn(&mut Content) + 'static) {
        let middle = (t + b) / 2.0;
        let rect = [R - 24.0, middle - 14.0, R + 4.0, middle + 14.0];
        self.put((key, "drop"), rect, Face::Area).does(move |content| {
            drops(content);
            Then::Stay
        });
        self.put((key, "drop sign"), rect, symbol('\u{E711}', 9.0, SOFT));
    }

    /// A sign beside what was copied a moment ago.
    pub fn copied(&mut self, key: impl Hash + Copy, (t, b): (f32, f32)) {
        if self.known.copied == Some(id(key)) {
            let accent = self.accent(1.0);
            self.put((key, "copied"), [R - 46.0, t, R - 26.0, b], symbol('\u{E73E}', 13.0, accent));
        }
    }

    /// The line one drags along, from `from` to `to`. `shown`: how far along it looks.
    pub fn track<S: Fn(&mut Content, f32, bool) + 'static>(
        &mut self,
        knob: Knob<S>,
        shown: f32,
        (from, to): (f32, f32),
        middle: f32,
        colour: [f32; 4],
        moves: bool,
    ) {
        let Knob { key, at, step, sets } = knob;
        let first = self.page.parts.len();
        let x = from + (to - from) * shown.clamp(0.0, 1.0);
        if moves {
            let area = [from - 10.0, middle - 13.0, to + 10.0, middle + 13.0];
            let sets = move |content: &mut Content, [along, _]: [f32; 2], done: bool| {
                content.shelf.held = (!done).then_some((key, along));
                sets(content, along, done);
            };
            self.put((key, "row"), area, Face::Area).slide =
                Some(Slide { from, to, at, step, down: None, sets: Rc::new(sets) });
        }
        self.put((key, "groove"), [from - 2.0, middle - 2.0, to + 2.0, middle + 2.0], block(2.0, GROOVE));
        self.put((key, "way"), [from - 2.0, middle - 2.0, x, middle + 2.0], block(2.0, colour));
        if moves {
            let half = KNOB / 2.0;
            self.put((key, "knob"), [x - half, middle - half, x + half, middle + half], block(half, INK));
        }
        self.page.parts[first..].iter_mut().for_each(|part| part.jumps = true);
    }

    /// Where a slider is now, which is known `at` this place.
    pub fn held(&self, key: PartId, at: f32) -> f32 {
        self.content.shelf.held.filter(|(held, _)| *held == key).map_or(at, |(_, along)| along)
    }

    /// A slider with a sign before it and its value behind it. `along`: where it looks to be.
    pub fn level<S: Fn(&mut Content, f32, bool) + 'static>(&mut self, knob: Knob<S>, sign: char, along: f32) {
        let (t, b, key, accent) = (self.y, self.y + ROW, knob.key, self.accent(1.0));
        let shown = self.held(key, along);
        self.put((key, "sign"), [L, t, L + 20.0, b], symbol(sign, 15.0, INK));
        self.track(knob, shown, (L + 40.0, R - 52.0), (t + b) / 2.0, accent, true);
        self.right((key, "value"), [R - 44.0, t, R, b], percent(shown), (13.0, 600, INK));
        self.y = b;
    }

    /// Columns for the last minute, from the oldest to the latest. `count`: how many readings
    /// there have been.
    pub fn graph(&mut self, key: impl Hash + Copy, past: impl DoubleEndedIterator<Item = f32>, count: u64, hot: f32) {
        let foot = self.y + 46.0;
        self.put((key, "foot"), [L, foot + 1.0, R, foot + 2.0], block(0.0, LINE));
        self.bars(key, [L, self.y, R, foot], past, count, hot);
        self.y = foot + 12.0;
    }

    /// The columns of a graph alone, in this place.
    pub fn bars(
        &mut self,
        key: impl Hash + Copy,
        [l, t, r, foot]: [f32; 4],
        past: impl DoubleEndedIterator<Item = f32>,
        count: u64,
        hot: f32,
    ) {
        let (step, end) = ((r - l) / PAST as f32, r);
        for (age, value) in past.rev().take(PAST).enumerate() {
            let (r, value) = (end - age as f32 * step, value.clamp(0.0, 1.0));
            let [a, b, c, _] = if value > hot { super::HOT } else { self.accent(1.0) };
            // The past pales a little.
            let alpha = 0.95 - 0.5 * age as f32 / PAST as f32;
            let rect = [r - step + 2.0, foot - (value * (foot - t)).max(2.0), r, foot];
            // Each reading keeps its name and moves on to the left.
            self.put((key, "column", count - age as u64), rect, block(2.0, [a, b, c, alpha]));
        }
    }

    /// A week of columns from the oldest day to today, each `tall` between 0 and 1.
    pub fn week(&mut self, key: &str, tall: impl Fn(i64) -> f32) {
        const TALL: f32 = 64.0;
        let (step, foot, today) = ((R - L) / 7.0, self.y + TALL, self.known.today());
        for (n, day) in (today - 6..=today).enumerate() {
            let (l, now) = (L + n as f32 * step, day == today);
            let bed = block(4.0, self.accent(if now { 1.0 } else { 0.42 }));
            self.put((key, day), [l + 5.0, foot - (tall(day) * TALL).max(3.0), l + step - 5.0, foot], bed);
            let pen = if now { (11.0, 600, INK) } else { (11.0, 400, SOFT) };
            // The first day since 1970 was a Thursday.
            let name = weekday_short((day + 4).rem_euclid(7) as u8);
            self.middle((key, "name", day), [l, foot + 4.0, l + step, foot + 20.0], name, pen);
        }
        self.y = foot + 28.0;
    }

    /// A name, what it comes to, and a bar as long as its part of the whole.
    pub fn gauge(&mut self, key: impl Hash + Copy, name: &str, says: String, full: f32, colour: [f32; 4]) {
        let t = self.y;
        self.left((key, "name"), [L, t, R - 104.0, t + 20.0], name, (13.0, 400, INK));
        self.right((key, "says"), [R - 100.0, t, R, t + 20.0], says, (13.0, 600, INK));
        self.put((key, "groove"), [L, t + 23.0, R, t + 27.0], block(2.0, GROOVE));
        let to = L + ((R - L) * full.clamp(0.0, 1.0)).max(4.0);
        self.put((key, "full"), [L, t + 23.0, to, t + 27.0], block(2.0, colour));
        self.y = t + 35.0;
    }

    /// Two short texts at the ends of a line.
    pub fn pair(&mut self, name: &str, says: &str) {
        let (t, b) = (self.y, self.y + 26.0);
        self.left(("pair", name), [L, t, R - 112.0, b], name, (13.0, 400, INK));
        self.right(("pair says", name), [R - 110.0, t, R, b], says, (13.0, 600, INK));
        self.y = b;
    }

    /// Where the user types.
    pub fn field(&mut self, sign: char, hint: &str, (t, b): (f32, f32)) {
        let (content, at) = (self.content, [L, t, R, b]);
        content.shelf.field.put(&mut self.page, at, sign, hint, content.caret(), self.width);
    }

    /// Where the user types something to be kept.
    pub fn entry(&mut self, sign: char, hint: &str) {
        self.field(sign, hint, (self.y, self.y + 38.0));
        self.y += 46.0;
    }

    /// How something is typed, or that it was typed in another way.
    pub fn example(&mut self, words: &str) {
        self.small_print(words, if self.content.shelf.wrong { super::HOT } else { SOFT });
    }

    /// A large text in the middle.
    pub fn big(&mut self, words: impl Into<String>, size: f32, colour: [f32; 4]) {
        self.middle("big", [L, self.y, R, self.y + 60.0], words, (size, 300, colour));
        self.y += 60.0;
    }

    /// Round buttons beside each other with their names below; the one in the middle stands out.
    pub fn rounds(&mut self, all: [Round; 3]) {
        let middle = self.y + 25.0;
        for (n, (name, sign, _, does)) in all.into_iter().enumerate() {
            let (main, x) = (n == 1, WIDE / 2.0 + (n as f32 - 1.0) * 66.0);
            let half = if main { 23.0 } else { 20.0 };
            let rect = [x - half, middle - half, x + half, middle + half];
            self.put(("round", name), rect, block(half, if main { INK } else { FILL })).does(move |content| {
                does(content);
                Then::Stay
            });
            let (size, ink) = if main { (17.0, DEEP) } else { (14.0, INK) };
            self.put(("round sign", name), rect, symbol(sign, size, ink));
        }
        self.y = middle + 31.0;
        for (n, (_, _, below, _)) in all.into_iter().enumerate() {
            let x = WIDE / 2.0 + (n as f32 - 1.0) * 72.0;
            self.middle(
                ("below", n, below),
                [x - 36.0, self.y - 4.0, x + 36.0, self.y + 12.0],
                below,
                (11.0, 400, SOFT),
            );
        }
        self.y += 14.0;
    }
}
