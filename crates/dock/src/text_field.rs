//! One line of text the user types into.

use std::mem::take;

use dock_render::Align;
use windows::Win32::UI::Input::KeyboardAndMouse::{VIRTUAL_KEY, VK_END, VK_HOME, VK_LEFT};

use crate::page::{INK, Page, SOFT, Width, block, symbol, text};

/// Longer than anybody types to find something.
const MOST: usize = 200;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextField {
    text: String,
    /// Where the next letter goes, in bytes.
    caret: usize,
    /// Everything is marked: the next letter takes its place.
    all: bool,
    /// The first half of a letter that Windows sends in two.
    half: Option<u16>,
    /// Only dots are to be seen of it.
    pub secret: bool,
}

impl TextField {
    /// All of the text is marked.
    pub fn marked(text: &str) -> Self {
        let mut field = Self::default();
        field.insert(text);
        field.all = true;
        field
    }

    /// For a password.
    pub fn secret() -> Self {
        Self { secret: true, ..Self::default() }
    }

    /// What is seen of a part of the text.
    fn seen(&self, part: &str) -> String {
        if self.secret { "•".repeat(part.chars().count()) } else { part.into() }
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Takes a unit of a `WM_CHAR` message, control characters among them. Returns whether the
    /// text changed.
    pub fn unit(&mut self, unit: u16) -> bool {
        match unit {
            1 => (self.caret, self.all) = (self.text.len(), true),
            8 => return self.cut(self.previous(), self.caret),
            // Ctrl and backspace: the last word.
            0x7F => {
                let words = self.text[..self.caret].trim_end();
                let word = words.char_indices().rev().find(|(_, c)| c.is_whitespace());
                return self.cut(word.map_or(0, |(i, c)| i + c.len_utf8()), self.caret);
            }
            0..0x20 => {}
            0xD800..0xDC00 => self.half = Some(unit),
            _ => {
                let units = self.half.take().into_iter().chain([unit]);
                return self.insert(&char::decode_utf16(units).filter_map(Result::ok).collect::<String>());
            }
        }
        false
    }

    pub fn insert(&mut self, text: &str) -> bool {
        let cut = self.all && self.cut(0, 0);
        let room = MOST - self.text.chars().count();
        let letters = text.chars().map(|c| if matches!(c, '\n' | '\t') { ' ' } else { c });
        let text: String = letters.filter(|c| !c.is_control()).take(room).collect();
        self.text.insert_str(self.caret, &text);
        self.caret += text.len();
        cut || !text.is_empty()
    }

    /// Takes away the letter after the caret.
    pub fn delete(&mut self) -> bool {
        self.cut(self.caret, self.next())
    }

    /// Moves the caret the way of an arrow, or to one end.
    pub fn go(&mut self, key: VIRTUAL_KEY) {
        let (all, end) = (take(&mut self.all), self.text.len());
        self.caret = match key {
            VK_HOME => 0,
            VK_END => end,
            VK_LEFT => {
                if all {
                    0
                } else {
                    self.previous()
                }
            }
            _ => {
                if all {
                    end
                } else {
                    self.next()
                }
            }
        };
    }

    /// Takes this part away, or everything if it is marked.
    fn cut(&mut self, from: usize, to: usize) -> bool {
        let (from, to) = if take(&mut self.all) { (0, self.text.len()) } else { (from, to) };
        self.text.replace_range(from..to, "");
        self.caret = from;
        from < to
    }

    /// Where the letter before the caret begins, its accents included.
    fn previous(&self) -> usize {
        self.text[..self.caret].char_indices().rev().find(|(_, c)| !is_part(*c)).map_or(0, |(i, _)| i)
    }

    /// Where the letter after the caret ends.
    fn next(&self) -> usize {
        let after = &self.text[self.caret..];
        self.caret + after.char_indices().skip(1).find(|(_, c)| !is_part(*c)).map_or(after.len(), |(i, _)| i)
    }

    /// Puts the whole field onto a page. `hint` stands there while it is empty.
    pub fn put(
        &self,
        page: &mut Page,
        [l, t, r, b]: [f32; 4],
        sign: char,
        hint: &str,
        caret: ([f32; 4], bool),
        width: Width,
    ) {
        page.put("field", [l, t, r, b], block(11.0, [0.0, 0.0, 0.0, 0.20]));
        page.put("field sign", [l + 10.0, t, l + 28.0, b], symbol(sign, 13.0, SOFT));
        let (from, most, empty) = (l + 38.0, r - l - 50.0, self.text.is_empty());
        let (words, colour) = if empty { (hint.into(), SOFT) } else { (self.seen(&self.text), INK) };
        let words = text(words, 14.0, 400, colour, most, Align::Left);
        page.put(("field text", empty), [from, t, r - 10.0, b], words);
        self.put_caret(page, caret, (from, (t + b) / 2.0), most, (14.0, 400), width);
    }

    /// Puts the caret onto a page while it is `on`, or the mark over all of the text, which
    /// begins at `l` and is `most` wide.
    pub fn put_caret(
        &self,
        page: &mut Page,
        (colour, on): ([f32; 4], bool),
        (l, middle): (f32, f32),
        most: f32,
        (size, weight): (f32, u16),
        width: Width,
    ) {
        let [r, g, b, _] = colour;
        if self.all && !self.text.is_empty() {
            let end = l + width(&self.seen(&self.text), size, weight).min(most);
            let mark = [l - 1.0, middle - 11.0, end + 1.0, middle + 11.0];
            page.put("marked", mark, block(3.0, [r, g, b, 0.32]));
        } else if on {
            let before = self.seen(&self.text[..self.caret]);
            let mut wide = width(&before, size, weight);
            if !before.is_empty() {
                // Letters that reach far aside have room on both sides, and the caret stands
                // before the one on the right.
                wide -= (width("0", size, weight) - width("00", size, weight) / 2.0).max(0.0);
            }
            let x = l + wide.min(most);
            let line = page.put("caret", [x, middle - 9.0, x + 1.5, middle + 9.0], block(0.75, colour));
            // It jumps with the letters instead of flying after them.
            line.jumps = true;
        }
    }
}

/// Accents and the like, which are characters of their own but no letters.
fn is_part(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}' | '\u{fe0f}' | '\u{200d}' | '\u{1f3fb}'..='\u{1f3ff}')
}
