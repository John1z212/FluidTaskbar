//! Which keys are for the dock while somebody goes from window to window with Alt and Tab, or
//! looks at all of them with Windows and Tab.

use dock_core::switch::{Turn, Way};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// What is held down besides the key itself.
#[derive(Clone, Copy, Debug, Default)]
pub struct Held {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub windows: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It goes on to whom it was meant for, and the dock may hear something as well.
    Pass(Option<Turn>),
    /// It is for the dock alone. `true`: a new press, not one that comes by itself.
    Keep(Option<Turn>, bool),
}

/// What the dock is doing with the windows now.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Going {
    No,
    /// From one to the next, while Alt is held.
    Turns,
    /// It shows all of them, until one is chosen.
    All,
}

/// What the dock answers instead of Windows.
#[derive(Clone, Copy, Debug, Default)]
pub struct May {
    pub turns: bool,
    pub all: bool,
}

/// The keys that went down for the dock and are still down. Nobody else hears of them until
/// they come up, even if Alt came up before.
#[derive(Debug, Default)]
pub struct AltTab {
    kept: Vec<VIRTUAL_KEY>,
    /// Windows got the first Tab, and goes on until Alt comes up. Otherwise both would show the windows.
    windows_turns: bool,
    /// Windows got Win+Tab the last time. Its list may still be there.
    pub windows_all: bool,
}

fn is_alt(key: VIRTUAL_KEY) -> bool {
    [VK_MENU, VK_LMENU, VK_RMENU].contains(&key)
}

/// Louder, quieter, the next song, a picture of the screen, Caps Lock: they mean the same
/// everywhere.
fn is_for_all(key: VIRTUAL_KEY) -> bool {
    matches!(key.0, 0xA6..=0xB7) || [VK_SNAPSHOT, VK_CAPITAL, VK_NUMLOCK, VK_SCROLL].contains(&key)
}

impl AltTab {
    /// Forgets the keys: after the lock screen nobody tells that they came up.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    /// `passes`: the keys that never concern it, which are Shift, Ctrl, Alt and Windows.
    pub fn seen(&mut self, key: VIRTUAL_KEY, down: bool, passes: bool, held: Held, may: May, going: Going) -> Answer {
        if passes {
            // Also when it goes down: a game may have kept to itself that it came up.
            self.windows_turns &= !is_alt(key);
            return Answer::Pass((going == Going::Turns && !down && is_alt(key)).then_some(Turn::Choose));
        }
        let kept = self.kept.contains(&key);
        if !down {
            self.kept.retain(|other| *other != key);
            // One that went down before is still waited for elsewhere.
            return if kept { Answer::Keep(None, false) } else { Answer::Pass(None) };
        }
        // Those with another key held are for Windows, such as the ones that go to the next desktop.
        let elsewhere = going == Going::All && key != VK_TAB && (held.ctrl || held.alt || held.windows);
        // Windows and D come from three fingers down the touchpad, too. The first time they only put it away.
        let away = going == Going::All && held.windows && !held.ctrl && matches!(key, VK_TAB | VK_D);
        let tab = key == VK_TAB && !kept && !held.ctrl;
        let turn = if going != Going::No && !kept && !away && (is_for_all(key) || elsewhere) {
            return Answer::Pass(None);
        } else if away {
            // The same keys again put it away.
            (!kept).then_some(Turn::Cancel)
        } else if going != Going::No {
            going_on(key, held.shift, kept)
        } else if tab && may.turns && !self.windows_turns && held.alt && !held.windows {
            Some(Turn::Begin { back: held.shift })
        } else if tab && may.all && held.windows && !held.alt && !held.shift {
            self.windows_all = false;
            Some(Turn::Spread)
        } else if kept {
            None
        } else {
            self.windows_turns |= tab && held.alt && !held.windows;
            self.windows_all |= tab && held.windows && !held.alt && !held.shift;
            return Answer::Pass(None);
        };
        if !kept {
            self.kept.push(key);
        }
        Answer::Keep(turn, !kept)
    }
}

/// What a key means meanwhile. `again`: it is held down.
fn going_on(key: VIRTUAL_KEY, back: bool, again: bool) -> Option<Turn> {
    let turn = match key {
        VK_TAB => return Some(Turn::On { back, again }),
        VK_LEFT => Turn::Toward(Way::Left),
        VK_RIGHT => Turn::Toward(Way::Right),
        VK_UP => Turn::Toward(Way::Up),
        VK_DOWN => Turn::Toward(Way::Down),
        VK_NEXT => Turn::Page { back: false },
        VK_PRIOR => Turn::Page { back: true },
        VK_DELETE => Turn::Close,
        VK_RETURN | VK_SPACE => Turn::Choose,
        VK_ESCAPE => Turn::Cancel,
        _ => return None,
    };
    // An arrow that is held goes on. Nothing else does: the next window would close as well.
    (!again || matches!(turn, Turn::Toward(_) | Turn::Page { .. })).then_some(turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALT: Held = Held { alt: true, shift: false, ctrl: false, windows: false };
    const PASS: Answer = Answer::Pass(None);

    const WIN: Held = Held { windows: true, alt: false, shift: false, ctrl: false };
    const BOTH: May = May { turns: true, all: true };

    fn on(state: &mut AltTab, key: VIRTUAL_KEY, down: bool, held: Held, going: bool) -> Answer {
        let going = if going { Going::Turns } else { Going::No };
        state.seen(key, down, is_alt(key) || key == VK_LSHIFT, held, BOTH, going)
    }

    /// With all windows in sight.
    fn all(state: &mut AltTab, key: VIRTUAL_KEY, down: bool, held: Held) -> Answer {
        state.seen(key, down, is_alt(key) || key == VK_LWIN, held, BOTH, Going::All)
    }

    #[test]
    fn a_quick_press_begins_and_chooses() {
        let mut state = AltTab::default();
        assert_eq!(on(&mut state, VK_LMENU, true, Held::default(), false), PASS);
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), Answer::Keep(Some(Turn::Begin { back: false }), true));
        assert_eq!(on(&mut state, VK_LMENU, false, ALT, true), Answer::Pass(Some(Turn::Choose)));
        // Alt came up first: the Tab that is still down is not written anywhere.
        assert_eq!(on(&mut state, VK_TAB, true, Held::default(), false), Answer::Keep(None, false));
        assert_eq!(on(&mut state, VK_TAB, false, Held::default(), false), Answer::Keep(None, false));
        assert_eq!(on(&mut state, VK_TAB, true, Held::default(), false), PASS);
        assert_eq!(on(&mut state, VK_TAB, false, Held::default(), false), PASS);
        assert_eq!(on(&mut state, VK_LMENU, false, ALT, false), PASS);
    }

    #[test]
    fn other_uses_of_tab_stay_with_windows() {
        for held in [
            Held::default(),
            Held { shift: true, ..Held::default() },
            Held { ctrl: true, ..ALT },
            Held { shift: true, ..WIN },
            Held { ctrl: true, ..WIN },
            Held { windows: true, ..ALT },
        ] {
            assert_eq!(on(&mut AltTab::default(), VK_TAB, true, held, false), PASS, "{held:?}");
        }
        for (held, may) in [(ALT, May { turns: false, all: true }), (WIN, May { turns: true, all: false })] {
            assert_eq!(AltTab::default().seen(VK_TAB, true, false, held, may, Going::No), PASS, "the dock may not");
        }
        assert_eq!(on(&mut AltTab::default(), VK_F4, true, ALT, false), PASS);
    }

    #[test]
    fn all_windows_stay_in_sight_until_one_is_chosen() {
        let mut state = AltTab::default();
        assert_eq!(on(&mut state, VK_TAB, true, WIN, false), Answer::Keep(Some(Turn::Spread), true));
        assert_eq!(all(&mut state, VK_TAB, true, WIN), Answer::Keep(None, false), "it is only held");
        assert_eq!(all(&mut state, VK_TAB, false, WIN), Answer::Keep(None, false));
        assert_eq!(all(&mut state, VK_LWIN, false, WIN), PASS);
        assert_eq!(all(&mut state, VK_LMENU, false, ALT), PASS, "Alt chooses nothing here");
        let none = Held::default();
        let on = Some(Turn::On { back: false, again: false });
        assert_eq!(all(&mut state, VK_TAB, true, none), Answer::Keep(on, true));
        all(&mut state, VK_TAB, false, none);
        assert_eq!(all(&mut state, VK_A, true, none), Answer::Keep(None, true), "nobody types into what is hidden");
        assert_eq!(all(&mut state, VK_RETURN, true, none), Answer::Keep(Some(Turn::Choose), true));
        // The same keys put it away.
        assert_eq!(all(&mut state, VK_TAB, true, WIN), Answer::Keep(Some(Turn::Cancel), true));
        assert_eq!(all(&mut state, VK_D, true, WIN), Answer::Keep(Some(Turn::Cancel), true));
        all(&mut state, VK_D, false, WIN);
        assert_eq!(state.seen(VK_D, true, false, WIN, BOTH, Going::No), PASS, "and then the desktop is shown");
    }

    #[test]
    fn what_is_for_windows_gets_there_meanwhile() {
        let mut state = AltTab::default();
        let next_desktop = Held { ctrl: true, ..WIN };
        for (key, held) in [
            (VK_RIGHT, next_desktop),
            (VK_D, next_desktop),
            (VK_L, WIN),
            (VK_VOLUME_UP, Held::default()),
            (VK_MEDIA_NEXT_TRACK, Held::default()),
            (VK_SNAPSHOT, Held::default()),
        ] {
            assert_eq!(all(&mut state, key, true, held), PASS, "{key:?}");
            assert_eq!(all(&mut state, key, false, held), PASS, "{key:?}");
        }
        assert_eq!(on(&mut state, VK_VOLUME_DOWN, true, ALT, true), PASS);
    }

    #[test]
    fn shift_goes_back_and_held_keys_go_on() {
        let mut state = AltTab::default();
        let shift = Held { shift: true, ..ALT };
        assert_eq!(on(&mut state, VK_TAB, true, shift, false), Answer::Keep(Some(Turn::Begin { back: true }), true));
        let turn = |back, again| Some(Turn::On { back, again });
        assert_eq!(on(&mut state, VK_TAB, true, shift, true), Answer::Keep(turn(true, true), false));
        on(&mut state, VK_TAB, false, ALT, true);
        assert_eq!(on(&mut state, VK_TAB, true, ALT, true), Answer::Keep(turn(false, false), true));
        let right = Some(Turn::Toward(Way::Right));
        assert_eq!(on(&mut state, VK_RIGHT, true, ALT, true), Answer::Keep(right, true));
        assert_eq!(on(&mut state, VK_RIGHT, true, ALT, true), Answer::Keep(right, false));
        assert_eq!(on(&mut state, VK_NEXT, true, ALT, true), Answer::Keep(Some(Turn::Page { back: false }), true));
        assert_eq!(on(&mut state, VK_DELETE, true, ALT, true), Answer::Keep(Some(Turn::Close), true));
        assert_eq!(on(&mut state, VK_DELETE, true, ALT, true), Answer::Keep(None, false), "one window, not all");
    }

    #[test]
    fn keys_from_before_come_up_where_they_went_down() {
        let mut state = AltTab::default();
        assert_eq!(on(&mut state, VK_A, true, Held::default(), false), PASS);
        on(&mut state, VK_TAB, true, ALT, false);
        assert_eq!(on(&mut state, VK_A, false, ALT, true), PASS);
        // Whatever is typed meanwhile gets nowhere.
        assert_eq!(on(&mut state, VK_F4, true, ALT, true), Answer::Keep(None, true));
        assert_eq!(on(&mut state, VK_F4, false, ALT, true), Answer::Keep(None, false));
    }

    #[test]
    fn who_got_the_first_tab_goes_on() {
        let mut state = AltTab::default();
        let none = May { turns: false, all: false };
        assert_eq!(state.seen(VK_TAB, true, false, ALT, none, Going::No), PASS);
        on(&mut state, VK_TAB, false, ALT, false);
        // Meanwhile the list of Windows is in front and no longer the full screen: the dock may again.
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), PASS, "not two lists at once");
        on(&mut state, VK_TAB, false, ALT, false);
        on(&mut state, VK_LMENU, false, Held::default(), false);
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), Answer::Keep(Some(Turn::Begin { back: false }), true));

        let mut state = AltTab::default();
        // The game ended before Alt came up, or kept that to itself.
        state.seen(VK_TAB, true, false, ALT, none, Going::No);
        on(&mut state, VK_TAB, false, ALT, false);
        on(&mut state, VK_LMENU, true, ALT, false);
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), Answer::Keep(Some(Turn::Begin { back: false }), true));

        let mut state = AltTab::default();
        state.seen(VK_TAB, true, false, WIN, none, Going::No);
        assert!(state.windows_all);
        on(&mut state, VK_TAB, true, WIN, false);
        assert!(!state.windows_all, "the dock has it now");
    }

    #[test]
    fn it_can_be_called_off_and_begin_again() {
        let mut state = AltTab::default();
        on(&mut state, VK_TAB, true, ALT, false);
        assert_eq!(on(&mut state, VK_ESCAPE, true, ALT, true), Answer::Keep(Some(Turn::Cancel), true));
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), Answer::Keep(None, false), "held since before");
        on(&mut state, VK_TAB, false, ALT, false);
        assert_eq!(on(&mut state, VK_ESCAPE, false, ALT, false), Answer::Keep(None, false));
        assert_eq!(on(&mut state, VK_TAB, true, ALT, false), Answer::Keep(Some(Turn::Begin { back: false }), true));
        state.forget();
        assert_eq!(on(&mut state, VK_TAB, false, ALT, false), PASS);
    }
}
