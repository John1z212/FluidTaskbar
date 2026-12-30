//! Three or four fingers that go up the touchpad open the overview of Windows. While the dock has one
//! of its own, they press Windows and Tab instead, as anybody can set it in the settings of Windows: the
//! dock answers those keys, and where it does not, Windows still opens its overview. The way down presses
//! Windows and D for the same reason: it shows the desktop, or only ends the overview of the dock.

use std::{thread::sleep, time::Duration};

use windows::{
    Win32::{
        Foundation::HANDLE,
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::{
            Com::{CLSCTX_LOCAL_SERVER, CoCreateInstance, IServiceProvider},
            Registry::*,
            Threading::{OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION},
        },
        UI::{
            Input::KeyboardAndMouse::{VK_D, VK_TAB},
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, Owned, PCWSTR, Result, interface, w},
};

use crate::{
    com::with_com,
    language::number,
    log,
    watch::{Again, Watch, Written},
    window_list::front_process,
};

const STORE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\PrecisionTouchPad");
/// Several values are written when one thing is chosen.
const SETTLED: Duration = Duration::from_millis(60);
/// Explorer may only be starting: how often it is asked, and how long after the last time.
const TRIES: u32 = 12;
const AGAIN: Duration = Duration::from_secs(5);

/// What all directions do together. Everything else is about sound, or nothing at all.
const APPS: u32 = 1;
const DESKTOPS: u32 = 2;
/// Each direction does something of its own, or presses keys.
const OWN: u32 = 0xFFFF;

/// What one direction does.
const NEXT_APP: u32 = 1;
const OVERVIEW: u32 = 2;
const DESKTOP: u32 = 3;
const NEXT_DESKTOP: u32 = 4;
/// Windows and Tab: the key, and 4 for the Windows key.
const WINDOWS_TAB: u32 = (VK_TAB.0 as u32) << 16 | 4;
const WINDOWS_D: u32 = (VK_D.0 as u32) << 16 | 4;

/// A value of the registry and the number that Explorer knows it by.
type Place = (PCWSTR, i32);

/// Where Windows keeps what so many fingers do, in the order of `Set`.
struct Fingers {
    usual: u32,
    places: [Place; 7],
}

const THREE: Fingers = Fingers {
    usual: APPS,
    places: [
        (w!("ThreeFingerLeft"), 20),
        (w!("ThreeFingerUp"), 22),
        (w!("ThreeFingerUpKeyParams"), 23),
        (w!("ThreeFingerRight"), 24),
        (w!("ThreeFingerDown"), 26),
        (w!("ThreeFingerDownKeyParams"), 27),
        (w!("ThreeFingerSlideEnabled"), 17),
    ],
};

const FOUR: Fingers = Fingers {
    usual: DESKTOPS,
    places: [
        (w!("FourFingerLeft"), 28),
        (w!("FourFingerUp"), 32),
        (w!("FourFingerUpKeyParams"), 33),
        (w!("FourFingerRight"), 30),
        (w!("FourFingerDown"), 34),
        (w!("FourFingerDownKeyParams"), 35),
        (w!("FourFingerSlideEnabled"), 18),
    ],
};

/// What is written there. What is missing is as Windows has it from the start.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Set {
    left: Option<u32>,
    up: Option<u32>,
    keys: Option<u32>,
    right: Option<u32>,
    down: Option<u32>,
    down_keys: Option<u32>,
    /// Comes last: only then do the others count.
    all: Option<u32>,
}

/// What left, up, right and down do if nothing else is said.
fn directions(all: u32) -> [u32; 4] {
    let aside = if all == DESKTOPS { NEXT_DESKTOP } else { NEXT_APP };
    [aside, OVERVIEW, aside, DESKTOP]
}

impl Set {
    fn values(self) -> [Option<u32>; 7] {
        [self.left, self.up, self.keys, self.right, self.down, self.down_keys, self.all]
    }

    /// With the way up for the dock, or `None` if that does not open the overview.
    fn taken(self, usual: u32) -> Option<Self> {
        let all = self.all.unwrap_or(usual);
        let [left, up, right, down] = match all {
            APPS | DESKTOPS => directions(all),
            OWN => {
                let [left, up, right, down] = directions(usual);
                let or = Option::unwrap_or;
                [or(self.left, left), or(self.up, up), or(self.right, right), or(self.down, down)]
            }
            _ => return None,
        };
        let (down, down_keys) = if down == DESKTOP { (OWN, Some(WINDOWS_D)) } else { (down, self.down_keys) };
        (up == OVERVIEW && !self.is_taken()).then_some(Self {
            left: Some(left),
            up: Some(OWN),
            keys: Some(WINDOWS_TAB),
            right: Some(right),
            down: Some(down),
            down_keys,
            all: Some(OWN),
        })
    }

    /// What is to be written so that the way up is with whom it is for, if anything. What Explorer once
    /// `refused` is not tried again before something else was chosen.
    fn handed(self, to_dock: bool, usual: u32, refused: Option<Self>) -> Option<Self> {
        match to_dock {
            true if refused == Some(self) => None,
            true => self.taken(usual),
            false => self.given_back(usual),
        }
    }

    /// Whether the way up is as the dock wants it, no matter if that counts: somebody may have chosen
    /// something else for all of them since, or the dock died while it wrote.
    fn is_ours(self) -> bool {
        (self.up, self.keys) == (Some(OWN), Some(WINDOWS_TAB))
    }

    fn is_taken(self) -> bool {
        self.is_ours() && self.all == Some(OWN)
    }

    /// With the way up for Windows again, or `None` if the dock does not have it. What was chosen as a
    /// whole becomes that again, so nobody has to remember it, not even after a crash.
    fn given_back(self, usual: u32) -> Option<Self> {
        if !self.is_ours() {
            return None;
        }
        if self.all != Some(OWN) {
            return Some(Self { all: self.all, ..Self::default() });
        }
        let ours = (self.down, self.down_keys) == (Some(OWN), Some(WINDOWS_D));
        let (down, down_keys) = if ours { (Some(DESKTOP), None) } else { (self.down, self.down_keys) };
        let now = [self.left, Some(OVERVIEW), self.right, down];
        let whole = [APPS, DESKTOPS].into_iter().find(|all| directions(*all).map(Some) == now);
        Some(match whole {
            Some(all) => Self { all: Some(all).filter(|all| *all != usual), ..Self::default() },
            None => Self { up: Some(OVERVIEW), keys: None, down, down_keys, ..self },
        })
    }
}

/// Explorer reads those values once, and again when it is told to. This is how the settings of Windows do it.
#[interface("4214f6fa-eb36-4e2f-9ca2-23fdc1832df7")]
unsafe trait ITouchpadSettings: IUnknown {
    unsafe fn written(&self, value: i32) -> HRESULT;
    unsafe fn unknown(&self) -> HRESULT;
    unsafe fn get(&self, value: i32, now: *mut i32) -> HRESULT;
}

const IMMERSIVE_SHELL: GUID = GUID::from_u128(0xc2f03a33_21f5_47fa_b4bb_156362a2f239);
const TOUCHPAD_SETTINGS: GUID = GUID::from_u128(0x53660488_8855_460b_a9ab_5cfc6b5012ca);

fn explorer() -> Result<ITouchpadSettings> {
    // SAFETY: Plain calls; both interfaces are asked for by their numbers.
    unsafe {
        let shell: IServiceProvider = CoCreateInstance(&IMMERSIVE_SHELL, None, CLSCTX_LOCAL_SERVER)?;
        shell.QueryService(&TOUCHPAD_SETTINGS)
    }
}

impl Fingers {
    fn read(&self) -> Set {
        let [left, up, keys, right, down, down_keys, all] = self.places.map(|(name, _)| number(STORE, name));
        Set { left, up, keys, right, down, down_keys, all }
    }

    /// Writes what is new, and tells Explorer.
    fn write(&self, explorer: &ITouchpadSettings, before: Set, new: Set) -> Result<()> {
        for ((name, place), (before, new)) in self.places.into_iter().zip(before.values().into_iter().zip(new.values()))
        {
            if before == new {
                continue;
            }
            // SAFETY: The value is as long as said, and the names end with a zero.
            unsafe {
                match &new {
                    Some(new) => {
                        let from = Some(std::ptr::from_ref(new).cast());
                        RegSetKeyValueW(HKEY_CURRENT_USER, STORE, name, REG_DWORD.0, from, 4).ok()?;
                    }
                    None => RegDeleteKeyValueW(HKEY_CURRENT_USER, STORE, name).ok()?,
                }
                explorer.written(place).ok()?;
            }
        }
        Ok(())
    }

    /// Whether Explorer goes by this now. Another version of Windows may number the values otherwise.
    fn holds(&self, explorer: &ITouchpadSettings, set: Set) -> bool {
        self.places.into_iter().zip(set.values()).all(|((_, place), wanted)| {
            let mut now = 0;
            // SAFETY: A valid output.
            unsafe { explorer.get(place, &mut now) }.is_ok() && wanted.is_none_or(|wanted| now as u32 == wanted)
        })
    }

    /// Takes the way up for the dock, or gives it back. Does nothing if it is so already.
    fn hand(&self, explorer: &ITouchpadSettings, to_dock: bool, refused: &mut Option<Set>) -> Result<()> {
        let now = self.read();
        let Some(new) = now.handed(to_dock, self.usual, *refused) else { return Ok(()) };
        let done = self.write(explorer, now, new);
        if to_dock && (done.is_err() || !self.holds(explorer, new)) {
            log!("swipe: Explorer does not take the new keys, all stays as it was");
            // An error may pass, this does not.
            if done.is_ok() {
                *refused = Some(now);
            }
            self.write(explorer, self.read(), now)?;
        }
        done
    }
}

fn hand(to_dock: bool, refused: &mut [Option<Set>; 2]) -> Result<()> {
    let explorer = explorer()?;
    [THREE, FOUR].iter().zip(refused).try_for_each(|(fingers, refused)| fingers.hand(&explorer, to_dock, refused))
}

/// Gives it back after a dock that could not.
pub fn give_back() {
    let taken = |fingers: &Fingers| fingers.read().given_back(fingers.usual).is_some();
    if ![THREE, FOUR].iter().any(taken) {
        return;
    }
    // Explorer may be starting at this very moment.
    for _ in 0..TRIES {
        match with_com(|| hand(false, &mut [None; 2])) {
            Ok(()) => return,
            Err(_) => sleep(Duration::from_millis(500)),
        }
    }
    log!("swipe: Explorer does not answer, the touchpad goes on with Windows and Tab");
}

/// Whether this computer has a touchpad. One that Windows does not tell of may be there.
pub fn has_touchpad() -> bool {
    // `TOUCHPAD_PARAMETERS_V1`.
    let mut about = [0u32; 11];
    about[0] = 1;
    let (get, into) = (SYSTEM_PARAMETERS_INFO_ACTION(0x00AE), Some(about.as_mut_ptr().cast()));
    // SAFETY: As large as this version of it is.
    let told = unsafe { SystemParametersInfoW(get, size_of_val(&about) as u32, into, Default::default()) };
    told.is_err() || about[3] & 1 != 0
}

/// Whether the program in front has more rights than Explorer: nobody else's keys get to it, and
/// the swipe would do nothing at all.
pub fn front_outranks() -> bool {
    outranks(front_process())
}

/// Whether the program `pid` runs with the rights of an administrator, or may not even be asked.
pub(crate) fn outranks(pid: u32) -> bool {
    // SAFETY: `Owned` closes both; the output is as large as said.
    pid != 0
        && unsafe {
            let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
            let (process, mut token) = (Owned::new(process), HANDLE::default());
            if OpenProcessToken(*process, TOKEN_QUERY, &mut token).is_err() {
                return true;
            }
            let (token, mut raised, mut size) = (Owned::new(token), TOKEN_ELEVATION::default(), 0);
            let into = Some((&raw mut raised).cast());
            GetTokenInformation(*token, TokenElevation, into, size_of::<TOKEN_ELEVATION>() as u32, &mut size).is_ok()
                && raised.TokenIsElevated != 0
        }
}

/// Keeps the swipe with whom it is for, also after somebody chose something else in the settings of Windows.
pub struct Touchpad {
    written: Written<Self>,
    to_dock: bool,
    tries: u32,
    /// What was set when Explorer did not take the new keys. To write them is a change as well, so it
    /// would be tried again and again without an end.
    refused: [Option<Set>; 2],
}

pub fn watch_swipe() -> Watch<Touchpad> {
    let make = |again: &Again<Touchpad>| {
        Ok(Touchpad { written: Written::new(STORE, again)?, to_dock: false, tries: TRIES, refused: [None; 2] })
    };
    Watch::new("swipe", SETTLED, make, Touchpad::look, |()| {})
}

impl Watch<Touchpad> {
    pub fn give(&self, to_dock: bool) {
        self.tell(move |touchpad| {
            touchpad.tries = TRIES;
            std::mem::replace(&mut touchpad.to_dock, to_dock) != to_dock
        });
    }
}

impl Touchpad {
    fn look(&mut self) {
        self.written.ask();
        match hand(self.to_dock, &mut self.refused) {
            Ok(()) => self.tries = TRIES,
            Err(e) if self.tries == 0 => {
                log!("swipe: Explorer cannot be told: {e}");
                self.refused = [THREE, FOUR].map(|fingers| Some(fingers.read()));
            }
            Err(_) => {
                self.tries -= 1;
                self.written.again().look_in(AGAIN);
            }
        }
    }
}

impl Drop for Touchpad {
    fn drop(&mut self) {
        let _ = hand(false, &mut [None; 2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(left: u32, up: u32, right: u32, down: u32) -> Set {
        let [left, up, right, down] = [left, up, right, down].map(Some);
        Set { left, up, right, down, all: Some(OWN), ..Set::default() }
    }

    #[test]
    fn what_was_chosen_as_a_whole_comes_back_as_that() {
        for usual in [APPS, DESKTOPS] {
            for all in [None, Some(APPS), Some(DESKTOPS)] {
                let before = Set { all, ..Set::default() };
                let taken = before.taken(usual).unwrap();
                assert_eq!((taken.all, taken.up, taken.keys), (Some(OWN), Some(OWN), Some(WINDOWS_TAB)));
                assert_eq!(taken.left, Some(if all.unwrap_or(usual) == APPS { NEXT_APP } else { NEXT_DESKTOP }));
                assert_eq!((taken.right, taken.down, taken.down_keys), (taken.left, Some(OWN), Some(WINDOWS_D)));
                // Not written at all means the usual one.
                let after = taken.given_back(usual).unwrap();
                assert_eq!(after, Set { all: all.filter(|all| *all != usual), ..Set::default() });
            }
        }
    }

    #[test]
    fn what_each_direction_does_stays() {
        // Sound to the left, nothing to the right.
        let before = own(12, OVERVIEW, 0, NEXT_APP);
        let taken = before.taken(APPS).unwrap();
        assert_eq!((taken.left, taken.right, taken.down), (before.left, before.right, before.down));
        assert_eq!(taken.given_back(APPS), Some(before));
        // Changed in the settings of Windows meanwhile.
        let changed = Set { left: Some(7), ..taken };
        assert_eq!(changed.given_back(APPS), Some(own(7, OVERVIEW, 0, NEXT_APP)));
        // What is not written there is as from the start.
        let bare = Set { all: Some(OWN), ..Set::default() }.taken(APPS).unwrap();
        assert_eq!((bare.left, bare.down_keys), (Some(NEXT_APP), Some(WINDOWS_D)));
        // Keys of the user's own on the way down.
        let keys = Set { down_keys: Some(0x0041_0001), ..own(4, OVERVIEW, 4, OWN) };
        assert_eq!(keys.taken(APPS).unwrap().given_back(APPS), Some(keys));
        let desktop = own(0, OVERVIEW, 0, DESKTOP);
        assert_eq!(desktop.taken(APPS).unwrap().given_back(APPS), Some(desktop));
    }

    #[test]
    fn a_swipe_that_is_for_something_else_is_left_alone() {
        for all in [0, 3, 9] {
            let set = Set { all: Some(all), up: Some(OVERVIEW), ..Set::default() };
            assert_eq!((set.taken(APPS), set.given_back(APPS)), (None, None), "{all}");
        }
        let keys = Set { keys: Some(0x0041_0001), ..own(1, OWN, 1, 3) };
        for set in [own(1, DESKTOP, 1, 3), keys] {
            assert_eq!((set.taken(APPS), set.given_back(APPS)), (None, None), "{set:?}");
        }
    }

    #[test]
    fn it_is_taken_only_once() {
        let taken = Set::default().taken(APPS).unwrap();
        assert_eq!(taken.taken(APPS), None);
        assert_eq!(taken.given_back(APPS).unwrap().given_back(APPS), None);
    }

    #[test]
    fn what_explorer_refused_is_not_tried_without_an_end() {
        let (now, other) = (Set::default(), Set { all: Some(DESKTOPS), ..Set::default() });
        assert!(now.handed(true, APPS, None).is_some());
        assert_eq!(now.handed(true, APPS, Some(now)), None);
        assert!(other.handed(true, APPS, Some(now)).is_some(), "something else was chosen");
        let taken = now.taken(APPS).unwrap();
        assert_eq!(taken.handed(false, APPS, Some(taken)), Some(now), "it is always given back");
    }

    #[test]
    fn what_was_left_half_done_is_cleared_up() {
        let taken = Set::default().taken(APPS).unwrap();
        // It died before the value that makes the others count.
        let torn = Set { right: None, down: None, down_keys: None, all: None, ..taken };
        assert_eq!(torn.given_back(APPS), Some(Set::default()));
        assert_eq!(torn.taken(APPS), Some(taken));
        // Sound was chosen for all of them meanwhile.
        let sound = Set { all: Some(3), ..taken };
        assert_eq!((sound.taken(APPS), sound.given_back(APPS)), (None, Some(Set { all: Some(3), ..Set::default() })));
    }

    /// Changes the settings of this computer for a moment, and only outside of a program that has a registry of its own.
    #[test]
    #[ignore = "takes the swipe of the touchpad for a moment"]
    fn explorer_goes_by_it() {
        with_com(|| {
            let explorer = explorer().unwrap();
            for fingers in [THREE, FOUR] {
                let before = fingers.read();
                fingers.write(&explorer, before, Set { all: Some(DESKTOPS), ..Set::default() }).unwrap();
                fingers.hand(&explorer, true, &mut None).unwrap();
                let taken = fingers.read();
                let held = fingers.holds(&explorer, taken);
                fingers.hand(&explorer, false, &mut None).unwrap();
                let after = fingers.read();
                fingers.write(&explorer, after, before).unwrap();
                assert!(held && taken.up == Some(OWN), "{taken:?}");
                assert_eq!(after.all.unwrap_or(fingers.usual), DESKTOPS);
                assert_eq!(fingers.read(), before);
            }
        });
    }
}
