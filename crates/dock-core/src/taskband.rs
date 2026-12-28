//! What apps tell the taskbar about their windows: how far something is, a mark for the icon,
//! and buttons for the picture of the window. `P` is a picture.

/// Such a button cannot be pressed, closes the pictures, is not there, or is only to be seen.
const DISABLED: u32 = 1;
const DISMISSES: u32 = 2;
const HIDDEN: u32 = 8;
const STILL: u32 = 16;
/// Which parts of a button a message holds.
const HAS_ICON: u32 = 2;
const HAS_TIP: u32 = 4;
const HAS_FLAGS: u32 = 8;
/// A window has at most so many.
const BUTTONS: usize = 7;
const BUTTON: usize = 540;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    /// Nobody knows how long it takes.
    Busy,
    Normal,
    Failed,
    Paused,
}

impl State {
    /// By the number of Windows. `None`: there is nothing to show.
    pub fn of(number: usize) -> Option<Self> {
        match number {
            1 => Some(Self::Busy),
            2 => Some(Self::Normal),
            4 => Some(Self::Failed),
            8 => Some(Self::Paused),
            _ => None,
        }
    }
}

/// What is missing stays as it was.
#[derive(Clone, Debug, PartialEq)]
pub struct Button<P> {
    pub id: u32,
    pub picture: Option<P>,
    pub tip: Option<String>,
    flags: Option<u32>,
}

impl<P> Button<P> {
    pub fn is_there(&self) -> bool {
        self.flags.unwrap_or(0) & HIDDEN == 0
    }

    pub fn is_on(&self) -> bool {
        self.flags.unwrap_or(0) & (DISABLED | STILL) == 0
    }

    pub fn dismisses(&self) -> bool {
        self.flags.unwrap_or(0) & DISMISSES != 0
    }

    /// With another kind of picture.
    pub fn map<Q>(self, how: impl FnOnce(P) -> Option<Q>) -> Button<Q> {
        Button { id: self.id, picture: self.picture.and_then(how), tip: self.tip, flags: self.flags }
    }
}

/// Reads the buttons as they are handed over: how many there are, then each with the handle of
/// its icon.
pub fn buttons(bytes: &[u8]) -> Vec<Button<u32>> {
    let number = |at: usize| bytes.get(at..at + 4).and_then(|four| four.try_into().ok()).map(u32::from_le_bytes);
    let one = |at: usize| {
        let mask = number(at)?;
        let tip: Vec<u16> =
            bytes.get(at + 16..at + BUTTON - 4)?.as_chunks().0.iter().map(|b| u16::from_le_bytes(*b)).collect();
        let tip = tip.split(|unit| *unit == 0).next().map(String::from_utf16_lossy);
        let has = |what: u32| mask & what != 0;
        Some(Button {
            id: number(at + 4)?,
            picture: number(at + 12).filter(|icon| has(HAS_ICON) && *icon != 0),
            tip: tip.filter(|_| has(HAS_TIP)),
            flags: number(at + BUTTON - 4).filter(|_| has(HAS_FLAGS)),
        })
    };
    let count = number(0).unwrap_or(0).min(BUTTONS as u32) as usize;
    (0..count).map_while(|n| one(4 + n * BUTTON)).collect()
}

/// Something an app told about one of its windows.
#[derive(Clone, Debug, PartialEq)]
pub enum Said<P> {
    /// How far it is, from 0 to 1.
    Along(f32),
    State(Option<State>),
    Mark(Option<P>),
    Buttons(Vec<Button<P>>),
    /// Whether the window has a place on the taskbar at all.
    Listed(bool),
}

/// All that is known about one window.
#[derive(Clone, Debug, PartialEq)]
pub struct Band<P> {
    along: f32,
    state: Option<State>,
    pub mark: Option<P>,
    pub buttons: Vec<Button<P>>,
    pub listed: bool,
}

impl<P> Default for Band<P> {
    fn default() -> Self {
        Self { along: 0.0, state: None, mark: None, buttons: Vec::new(), listed: true }
    }
}

impl<P> Band<P> {
    pub fn hear(&mut self, said: Said<P>) {
        match said {
            Said::Along(along) => {
                self.along = along.clamp(0.0, 1.0);
                // Whoever says how far it is need not say that it goes on.
                self.state = self.state.filter(|state| *state != State::Busy).or(Some(State::Normal));
            }
            Said::State(state) => self.state = state,
            Said::Mark(mark) => self.mark = mark,
            Said::Listed(yes) => self.listed = yes,
            Said::Buttons(new) => {
                for button in new {
                    match self.buttons.iter_mut().find(|known| known.id == button.id) {
                        Some(known) => {
                            known.picture = button.picture.or(known.picture.take());
                            known.tip = button.tip.or(known.tip.take());
                            known.flags = button.flags.or(known.flags);
                        }
                        None => self.buttons.push(button),
                    }
                }
            }
        }
    }

    /// How far it is, if there is something to show. What has no end is full. Nothing done yet is
    /// nothing to show: Spotify says so all the time.
    pub fn progress(&self) -> Option<(f32, State)> {
        let state = self.state.filter(|state| *state != State::Normal || self.along > 0.0)?;
        Some((if state == State::Busy { 1.0 } else { self.along }, state))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn button(mask: u32, id: u32, icon: u32, tip: &str, flags: u32) -> Vec<u8> {
        let mut bytes: Vec<u8> = [mask, id, 0, icon].iter().flat_map(|n| n.to_le_bytes()).collect();
        bytes.extend(tip.encode_utf16().flat_map(u16::to_le_bytes));
        bytes.resize(BUTTON - 4, 0);
        bytes.extend(flags.to_le_bytes());
        bytes
    }

    #[test]
    fn buttons_are_read_as_far_as_they_go() {
        let all = [2u32.to_le_bytes().to_vec(), button(14, 700, 9, "Lùi", 0), button(14, 701, 8, "Tới", 1)].concat();
        let read = buttons(&all);
        assert_eq!(
            read.iter().map(|b| (b.id, b.picture, b.is_on())).collect::<Vec<_>>(),
            [(700, Some(9), true), (701, Some(8), false)]
        );
        assert_eq!(read[1].tip.as_deref(), Some("Tới"));
        assert_eq!(buttons(&all[..600]).len(), 1);
        assert_eq!(buttons(&[]), []);
        assert_eq!(buttons(&u32::MAX.to_le_bytes()), [], "more than there can be");
    }

    #[test]
    fn a_change_to_a_button_leaves_the_rest_of_it() {
        let mut band = Band::<u32>::default();
        band.hear(Said::Buttons(buttons(&[1u32.to_le_bytes().to_vec(), button(14, 1, 9, "Phát", 1)].concat())));
        band.hear(Said::Buttons(buttons(&[1u32.to_le_bytes().to_vec(), button(8, 1, 0, "", 2)].concat())));
        let now = &band.buttons[..];
        assert_eq!((now.len(), now[0].picture, now[0].tip.as_deref()), (1, Some(9), Some("Phát")));
        assert!(now[0].is_on() && now[0].dismisses());
        band.hear(Said::Buttons(buttons(&[1u32.to_le_bytes().to_vec(), button(8, 1, 0, "", 8)].concat())));
        assert!(!band.buttons[0].is_there());
    }

    #[test]
    fn progress_shows_until_it_is_taken_back() {
        let mut band = Band::<u32>::default();
        assert_eq!(band.progress(), None);
        band.hear(Said::State(State::of(1)));
        assert_eq!(band.progress(), Some((1.0, State::Busy)));
        band.hear(Said::Along(0.4));
        assert_eq!(band.progress(), Some((0.4, State::Normal)));
        band.hear(Said::State(State::of(4)));
        band.hear(Said::Along(0.5));
        assert_eq!(band.progress(), Some((0.5, State::Failed)), "it stays red");
        band.hear(Said::State(State::of(0)));
        assert_eq!(band.progress(), None);
    }

    /// Spotify says that and nothing more, for as long as it runs.
    #[test]
    fn nothing_done_yet_is_nothing_to_show() {
        let mut band = Band::<u32>::default();
        band.hear(Said::Along(0.0));
        assert_eq!(band.progress(), None);
        band.hear(Said::State(State::of(2)));
        assert_eq!(band.progress(), None);
        band.hear(Said::Along(0.01));
        assert_eq!(band.progress(), Some((0.01, State::Normal)), "a download begins");
        band.hear(Said::Along(0.0));
        band.hear(Said::State(State::of(4)));
        assert_eq!(band.progress(), Some((0.0, State::Failed)), "it failed at once");
    }
}
