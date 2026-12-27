//! Small brass marks that tell of something new: a number on an icon, a dot at the clock.
//! They pop up and shrink away.

use std::collections::HashMap;

use dock_core::{row::ItemKey, spring::Spring};
use dock_render::{Align, Look, Quad, SpriteKey, TextBlock, TextLine};

use crate::page::{BRASS, DARK};

/// How hard one more pushes a badge that is already there.
const PUSH: f32 = 7.0;
/// How tall a number is, and how large a dot, at 96 dpi.
const TALL: f32 = 16.0;
const DOT: f32 = 7.0;

struct Badge {
    count: usize,
    text: Option<(SpriteKey, (f32, f32))>,
    size: Spring,
}

#[derive(Default)]
pub struct Badges(HashMap<ItemKey, Badge>);

impl Badges {
    /// Shows these numbers from now on, and none elsewhere. At the clock a number is only a
    /// dot. `picture` draws a text.
    pub fn set(
        &mut self,
        counts: &HashMap<ItemKey, usize>,
        mut picture: impl FnMut(&TextBlock) -> Option<(SpriteKey, (f32, f32))>,
    ) {
        for (key, badge) in &mut self.0 {
            if !counts.contains_key(key) {
                (badge.count, badge.size.target) = (0, 0.0);
            }
        }
        for (key, &count) in counts.iter().filter(|(_, count)| **count > 0) {
            // A little past its size and back.
            let new = || Badge { count: 0, text: None, size: Spring::new(0.0, 420.0, 24.0) };
            let badge = self.0.entry(key.clone()).or_insert_with(new);
            if badge.count == count {
                continue;
            }
            badge.size.target = 1.0;
            if count > badge.count && badge.size.x > 0.5 {
                badge.size.v = PUSH;
            }
            badge.count = count;
            if *key != ItemKey::Clock {
                let text = if count > 9 { "9+".into() } else { count.to_string() };
                let line = TextLine { text, size: 10.0, weight: 700, colour: DARK, symbol: false };
                badge.text = picture(&TextBlock { lines: vec![line], align: Align::Middle, ..Default::default() });
            }
        }
    }

    /// Moves everything on by `dt` seconds. Returns whether anything still moves.
    pub fn step(&mut self, dt: f32, calm: bool) -> bool {
        let mut moving = false;
        for badge in self.0.values_mut() {
            if calm {
                badge.size.snap(badge.size.target);
            } else {
                moving |= badge.size.step(dt);
            }
        }
        self.0.retain(|_, badge| badge.size.target > 0.0 || badge.size.x > 0.0);
        moving
    }

    /// Draws the one of `key` around this point, all in pixels.
    pub fn put(&self, quads: &mut Vec<Quad>, key: &ItemKey, (x, y): (f32, f32), scale: f32, alpha: f32) {
        let badge = match key {
            ItemKey::Window(app, _) => {
                self.0.iter().find(|(known, _)| known.app() == Some(app)).map(|(_, badge)| badge)
            }
            _ => self.0.get(key),
        };
        let Some(badge) = badge else { return };
        let size = badge.size.x.max(0.0);
        let mut put = |(w, h): (f32, f32), look| {
            let (w, h) = (w * size / 2.0, h * size / 2.0);
            quads.push(Quad { rect: [x - w, y - h, x + w, y + h], clip: None, alpha: alpha * size.min(1.0), look });
        };
        let block = |tall: f32| Look::Block { radius: tall / 2.0 * size, colour: BRASS };
        let Some((text, (w, h))) = badge.text else { return put((DOT * scale, DOT * scale), block(DOT * scale)) };
        let tall = TALL * scale;
        put((tall.max(w + 9.0 * scale), tall), block(tall));
        put((w, h), Look::Text(text));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock_core::apps::AppKey;

    #[test]
    fn a_number_pops_up_and_shrinks_away() {
        let (mut badges, app) = (Badges::default(), ItemKey::App(AppKey::new(None, "a")));
        let drawn = |text: &TextBlock| Some((SpriteKey::of(&text.lines[0].text), (6.0, 12.0)));
        let rest = |badges: &mut Badges| assert!((0..1000).any(|_| !badges.step(1.0 / 144.0, false)));
        let quads = |badges: &Badges, key| {
            let mut quads = Vec::new();
            badges.put(&mut quads, key, (100.0, 50.0), 1.0, 1.0);
            quads
        };
        badges.set(&HashMap::from([(app.clone(), 10), (ItemKey::Clock, 10)]), drawn);
        rest(&mut badges);
        assert_eq!(quads(&badges, &app)[1].look, Look::Text(SpriteKey::of(&"9+".to_string())));
        assert_eq!(quads(&badges, &ItemKey::Clock).len(), 1, "the clock has a dot");
        badges.set(&HashMap::from([(app.clone(), 11)]), drawn);
        assert!(badges.step(0.01, false) && !quads(&badges, &ItemKey::Clock).is_empty(), "it is not cut off");
        rest(&mut badges);
        badges.set(&HashMap::from([(app.clone(), 11)]), drawn);
        assert!(!badges.step(0.01, false) && quads(&badges, &ItemKey::Clock).is_empty());
    }
}
