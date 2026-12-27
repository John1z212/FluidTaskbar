//! A mouse button held down on an item: a click, or the beginning of dragging it.

use dock_core::{geometry::HEIGHT, row::ItemKey};

/// The hand may shake this far, at 96 dpi, and it is still a click.
const SHAKE: f32 = 6.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
}

/// A button went down or up on the bar.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub button: Button,
    pub down: bool,
    /// `None` if Windows took the pointer away.
    pub at: Option<(f32, f32)>,
}

pub struct Grip {
    pub button: Button,
    pub key: ItemKey,
    from: (f32, f32),
    pub dragging: bool,
    /// An icon takes all of the apps along.
    pub whole: bool,
}

/// What letting go of the button means.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LetGo {
    Click,
    /// It stays where it was dragged to.
    Drop,
    /// It goes back to where it came from.
    Back,
    /// It was carried off the bar: what has to stand there goes back.
    Off,
    Nothing,
}

impl Grip {
    /// `from` counts from the top of the bar, in pixels.
    pub fn new(button: Button, key: ItemKey, from: (f32, f32), whole: bool) -> Self {
        Self { button, key, from, dragging: false, whole }
    }

    /// The pointer moved. Returns whether the item is dragged now.
    pub fn moved(&mut self, (x, y): (f32, f32), scale: f32) -> bool {
        let far = (x - self.from.0).hypot(y - self.from.1) > SHAKE * scale;
        self.dragging |= far && self.button == Button::Left && !matches!(self.key, ItemKey::Line(_) | ItemKey::Gap(_));
        self.dragging
    }

    /// The button came up with the pointer at this place, over this item.
    pub fn let_go(&self, at: Option<(f32, f32)>, over: Option<&ItemKey>, scale: f32) -> LetGo {
        // As far from the bar as the bar is high.
        let near = |(_, y): (f32, f32)| (-HEIGHT * scale..2.0 * HEIGHT * scale).contains(&y);
        match at {
            Some(at) if self.dragging => {
                if near(at) {
                    LetGo::Drop
                } else {
                    LetGo::Off
                }
            }
            _ if self.dragging => LetGo::Back,
            Some(_) if over == Some(&self.key) => LetGo::Click,
            _ => LetGo::Nothing,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dock_core::apps::AppKey;

    fn app() -> ItemKey {
        ItemKey::App(AppKey::new(None, "a.exe"))
    }

    fn grip(button: Button, key: ItemKey) -> Grip {
        Grip::new(button, key, (100.0, 30.0), false)
    }

    #[test]
    fn a_small_shake_is_a_click() {
        let mut held = grip(Button::Left, app());
        assert!(!held.moved((104.0, 33.0), 1.0));
        assert_eq!(held.let_go(Some((104.0, 33.0)), Some(&app()), 1.0), LetGo::Click);
        // The same way over a screen with more pixels.
        assert!(!held.moved((109.0, 33.0), 2.0));
    }

    #[test]
    fn farther_than_that_drags_and_going_back_does_not_undo_it() {
        let mut held = grip(Button::Left, app());
        assert!(held.moved((107.0, 30.0), 1.0));
        assert!(held.moved((100.0, 30.0), 1.0));
        assert_eq!(held.let_go(Some((100.0, 30.0)), Some(&app()), 1.0), LetGo::Drop);
    }

    #[test]
    fn letting_go_outside_puts_it_back() {
        let mut held = grip(Button::Left, app());
        held.moved((200.0, 30.0), 1.0);
        for (at, end) in [
            (Some((200.0, -61.0)), LetGo::Off),
            // A little above the bar or past its end is still meant for the bar.
            (Some((200.0, -40.0)), LetGo::Drop),
            (Some((9000.0, 30.0)), LetGo::Drop),
            (None, LetGo::Back),
        ] {
            assert_eq!(held.let_go(at, None, 1.0), end, "{at:?}");
        }
    }

    #[test]
    fn only_what_stands_on_the_bar_is_dragged_and_only_with_the_left_button() {
        assert!(grip(Button::Left, ItemKey::Clock).moved((300.0, 30.0), 1.0));
        for (button, key) in
            [(Button::Left, ItemKey::Line(dock_core::row::End::Left)), (Button::Right, app()), (Button::Middle, app())]
        {
            let mut held = grip(button, key.clone());
            let end = Some((300.0, 30.0));
            assert!(!held.moved((300.0, 30.0), 1.0));
            assert_eq!(held.let_go(end, Some(&key), 1.0), LetGo::Click);
            assert_eq!(held.let_go(end, None, 1.0), LetGo::Nothing);
            assert_eq!(held.let_go(None, Some(&key), 1.0), LetGo::Nothing);
        }
    }
}
