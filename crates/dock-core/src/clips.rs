//! What was copied lately. It is never written down: it may be a secret after all.

use crate::kept::{Kept, put_first};

/// So many are kept, and so many bytes of them.
const MOST: usize = 30;
const BYTES: usize = 2 << 20;
/// So many letters show what one is about.
const SHOWN: usize = 300;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Clip {
    pub text: String,
    /// Whether this is only the beginning of what was copied.
    pub cut: bool,
}

/// The latest is the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clips(Vec<Kept<Clip>>);

impl Clips {
    pub fn list(&self) -> &[Kept<Clip>] {
        &self.0
    }

    pub fn get(&self, id: u32) -> Option<&str> {
        self.0.iter().find(|clip| clip.id == id).map(|clip| clip.text.as_str())
    }

    /// One that was there already comes to the front.
    pub fn add(&mut self, text: &str, cut: bool) {
        let text = text.replace("\r\n", "\n");
        if text.trim().is_empty() {
            return;
        }
        put_first(&mut self.0, Clip { text: text.clone(), cut }, MOST, |known| known.text == text);
        while self.0.len() > 1 && self.0.iter().map(|clip| clip.text.len()).sum::<usize>() > BYTES {
            self.0.pop();
        }
    }

    pub fn drop(&mut self, id: u32) {
        self.0.retain(|clip| clip.id != id);
    }

    pub fn clear(&mut self) {
        self.0.clear();
    }
}

/// The beginning of a text in one line.
pub fn beginning(text: &str) -> String {
    let start: String = text.trim_start().chars().take(SHOWN).collect();
    start.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_latest_is_first_and_nothing_is_there_twice() {
        let mut clips = Clips::default();
        ["a", "b\r\nc", " ", "a"].iter().for_each(|text| clips.add(text, false));
        let list: Vec<_> = clips.list().iter().map(|clip| (clip.id, &*clip.text)).collect();
        let [(a, "a"), (b, "b\nc")] = list[..] else { panic!("{list:?}") };
        assert!(a < b, "it kept its number");
        clips.drop(a);
        clips.drop(a);
        assert_eq!((clips.get(a), clips.get(b)), (None, Some("b\nc")));
        clips.add("a", true);
        assert!(clips.list()[0].cut);
        assert!(clips.list()[0].id > b, "a number is never used again");
        clips.clear();
        assert!(clips.list().is_empty());
    }

    #[test]
    fn it_never_gets_large() {
        let mut clips = Clips::default();
        (0..50).for_each(|n| clips.add(&n.to_string(), false));
        assert_eq!((clips.list().len(), clips.list()[0].text.as_str()), (MOST, "49"));
        (0..30).for_each(|n| clips.add(&format!("{n}{}", "x".repeat(100_000)), true));
        assert!(clips.list().iter().map(|clip| clip.text.len()).sum::<usize>() <= BYTES);
        clips.add(&"y".repeat(3 << 20), false);
        assert_eq!(clips.list().len(), 1, "the latest stays in any case");
    }

    #[test]
    fn a_beginning_is_one_line() {
        assert_eq!(beginning("  fn a() {\n\t1\n}"), "fn a() { 1 }");
        assert_eq!(beginning(&"é".repeat(1000)).chars().count(), SHOWN);
    }
}
