//! The colour of the glass on its way from one to the next: another song, another setting.

use dock_core::{
    options::{Slider, Toggle},
    scenery::Dyes,
    spring::Spring,
    stain::{Stain, stain},
};

use crate::content::Content;

/// Slower than anything one touches: nobody asked for it a moment ago.
const FLOW: (f32, f32) = (26.0, 10.5);
/// A spring rests within a fiftieth, which would show on a whole dock.
const FINE: f32 = 10.0;
/// How strong a cover colours the glass if nothing else is set.
const COVERED: f32 = 0.6;

#[derive(Default)]
pub struct Dye(Option<[Spring; 4]>);

impl Dye {
    /// Where it is now.
    pub fn now(&self) -> Stain {
        self.0.map_or([0.0; 4], |all| all.map(|part| (part.x / FINE).clamp(0.0, 1.0)))
    }

    /// Whether it is somewhere else, or on its way there.
    pub fn is_due(&self, to: Stain) -> bool {
        self.0.is_none_or(|all| (0..4).any(|n| all[n].target != self.aim(to)[n]))
    }

    /// Glass that loses its colour does not take on another one before.
    fn aim(&self, to: Stain) -> Stain {
        let to = to.map(|part| part * FINE);
        match self.0 {
            Some([r, g, b, _]) if to[3] == 0.0 => [r.target, g.target, b.target, 0.0],
            _ => to,
        }
    }

    /// Moves it on by `dt` seconds towards `to`. Returns whether it still moves.
    pub fn step(&mut self, to: Stain, dt: f32, calm: bool) -> bool {
        let to = self.aim(to);
        let all = self.0.get_or_insert_with(|| to.map(|part| Spring::new(part, FLOW.0, FLOW.1)));
        // Out of clear glass it comes in its own colour at once.
        let clear = all[3].x <= 0.0 && all[3].target <= 0.0;
        let mut moving = false;
        for (n, (part, to)) in all.iter_mut().zip(to).enumerate() {
            if calm || clear && n < 3 {
                part.snap(to);
            } else {
                part.target = to;
                moving |= part.step(dt);
            }
        }
        moving
    }
}

impl Content {
    pub fn step_dye(&mut self, dt: f32, calm: bool) -> bool {
        let to = self.stain();
        self.dye.step(to, dt, calm)
    }

    /// The colour the glass is to have: that of what plays, if the user wants that, or its own.
    pub fn stain(&self) -> Stain {
        let options = &self.config.options;
        let own = options[Slider::Stain];
        let track = self.shelf.known.track.as_ref().filter(|track| options[Toggle::Cover] && track.playing);
        match track.and_then(|track| track.cover.as_ref()) {
            Some(cover) => stain(cover.dye, if own > 0.0 { own } else { COVERED }),
            None => stain(options.skin.tint.dye(), own),
        }
    }

    /// What colours the things around the cards of Alt+Tab and Win+Tab. Clear glass has a colour, too.
    pub fn dyes(&self) -> Dyes {
        let [r, g, b, _] = self.stain();
        Dyes { glass: [r, g, b], accent: self.config.options.skin.accent.mixed() }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: Stain = [0.8, 0.0, 0.0, 0.6];
    const BLUE: Stain = [0.0, 0.0, 0.8, 0.6];

    #[test]
    fn a_cover_colours_the_glass_only_while_it_plays_and_the_user_wants_it() {
        let (mut content, _) = crate::panels::tests::content();
        let pixels = std::sync::Arc::new(dock_system::gpu::Pixels { width: 1, height: 1, bgra: vec![0; 4] });
        let cover = dock_system::music::Cover { print: 1, pixels, tone: [0.0; 3], dye: [0.8, 0.1, 0.1] };
        let track = |playing| {
            let cover = Some(cover.clone());
            Some(dock_system::music::Track { playing, cover, ..crate::fits::track() })
        };
        content.shelf.known.track = track(true);
        assert_eq!(content.stain()[3], 0.0);
        content.config.options[Toggle::Cover] = true;
        let [r, g, _, a] = content.stain();
        assert!(r > 0.7 && g < 0.2 && a > 0.5);
        content.config.options.set(Slider::Stain, 0.3);
        assert!(content.stain()[3] < 0.3);
        content.shelf.known.track = track(false);
        assert_ne!(content.stain()[0], r);
    }

    #[test]
    fn a_colour_flows_over_into_the_next_and_goes_as_it_was() {
        let mut dye = Dye::default();
        assert!(dye.is_due([0.1, 0.1, 0.1, 0.0]));
        assert!(!dye.step([0.1, 0.1, 0.1, 0.0], 0.01, false));
        assert_eq!(dye.now()[3], 0.0);
        dye.step(RED, 0.01, false);
        assert_eq!(dye.now()[..3], RED[..3]);
        while dye.step(RED, 0.01, false) {}
        assert_eq!(dye.now(), RED);
        assert!(!dye.is_due(RED) && dye.is_due(BLUE));
        (0..20).for_each(|_| _ = dye.step(BLUE, 0.01, false));
        let [r, _, b, _] = dye.now();
        assert!((0.05..0.75).contains(&r) && (0.05..0.75).contains(&b), "{r} {b}");
        while dye.step([0.3, 0.3, 0.3, 0.0], 0.01, false) {}
        assert_eq!(dye.now(), [0.0, 0.0, 0.8, 0.0]);
        assert!(!dye.is_due([0.3, 0.3, 0.3, 0.0]));
        dye.step(RED, 0.01, true);
        assert_eq!(dye.now(), RED);
    }
}
