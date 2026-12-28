//! The virtual desktops of Windows. It writes down which there are, and goes from one to the
//! next by its own keys: there is no documented way to ask for it.

use windows::{
    Win32::{
        System::Registry::RRF_RT_REG_BINARY,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::GetShellWindow},
    },
    core::{GUID, w},
};

use dock_core::WindowId;

use crate::{
    actions::{input, send},
    strays::{value, words},
};

const STORE: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktop {
    id: GUID,
    /// What the user called it, if anything.
    pub name: Option<String>,
}

/// All of them from left to right, at least one, and the one that is seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Desktops {
    pub all: Vec<Desktop>,
    pub at: usize,
}

impl Desktops {
    pub fn read() -> Self {
        let bytes = |name| value(STORE, name, RRF_RT_REG_BINARY).unwrap_or_default();
        let ids = ids(&bytes(w!("VirtualDesktopIDs")));
        let name = |id: &GUID| words(&format!(r"{STORE}\Desktops\{{{id:?}}}"), w!("Name"));
        let all = ids.iter().map(|id| Desktop { id: *id, name: name(id) }).collect();
        Self::new(all, ids_first(&bytes(w!("CurrentVirtualDesktop"))))
    }

    fn new(mut all: Vec<Desktop>, current: Option<GUID>) -> Self {
        // Windows writes nothing down as long as there was never a second one.
        if all.is_empty() {
            all.push(Desktop { id: current.unwrap_or_default(), name: None });
        }
        let at = all.iter().position(|desktop| Some(desktop.id) == current).unwrap_or(0);
        Self { all, at }
    }

    /// Whether the same one is seen.
    pub fn is_at(&self, other: &Self) -> bool {
        self.all[self.at].id == other.all[other.at].id
    }

    /// Goes to the `n`th one.
    pub fn go(&self, n: usize) {
        let (key, steps) = if n < self.at { (VK_LEFT, self.at - n) } else { (VK_RIGHT, n - self.at) };
        press(key, steps.min(self.all.len()));
    }
}

/// Makes another one after the last, and goes there.
pub fn add() {
    press(VK_D, 1);
}

/// Closes the one that is seen. Its windows go to the one beside it.
pub fn close() {
    press(VK_F4, 1);
}

/// Windows, Ctrl and this key, so many times.
fn press(key: VIRTUAL_KEY, times: usize) {
    if times > 0 {
        let presses = (0..times).flat_map(|_| [input(key, true), input(key, false)]);
        let before = [input(VK_LCONTROL, true), input(VK_LWIN, true)];
        let after = [input(VK_LWIN, false), input(VK_LCONTROL, false)];
        send(&before.into_iter().chain(presses).chain(after).collect::<Vec<_>>());
    }
}

/// The window with the wallpaper and the icons on it.
pub fn wallpaper() -> Option<WindowId> {
    // SAFETY: Plain question.
    let shell = unsafe { GetShellWindow() };
    (!shell.is_invalid()).then_some(shell.0 as WindowId)
}

fn ids(bytes: &[u8]) -> Vec<GUID> {
    let id = |b: &[u8; 16]| {
        let (a, two, three) = ([b[0], b[1], b[2], b[3]], [b[4], b[5]], [b[6], b[7]]);
        let rest = [b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]];
        GUID::from_values(u32::from_le_bytes(a), u16::from_le_bytes(two), u16::from_le_bytes(three), rest)
    };
    bytes.as_chunks::<16>().0.iter().map(id).collect()
}

fn ids_first(bytes: &[u8]) -> Option<GUID> {
    ids(bytes).first().copied()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_read_as_windows_writes_them() {
        let one: Vec<u8> = (0..16).collect();
        let two: Vec<u8> = (16..32).collect();
        let all = ids(&[one, two.clone(), vec![1, 2, 3]].concat());
        assert_eq!(all.len(), 2, "half a one is none");
        assert_eq!(format!("{:?}", all[0]), "03020100-0504-0706-0809-0A0B0C0D0E0F");
        let named = |id: &GUID| Desktop { id: *id, name: None };
        let found = Desktops::new(all.iter().map(named).collect(), ids_first(&two));
        assert_eq!((found.all.len(), found.at), (2, 1));
        assert!(!found.is_at(&Desktops { at: 0, ..found.clone() }));
    }

    #[test]
    fn there_is_always_one() {
        let none = Desktops::new(Vec::new(), None);
        assert_eq!((none.all.len(), none.at), (1, 0));
        // Windows has just closed the one that was seen.
        let gone = Desktops::new(vec![Desktop { id: GUID::zeroed(), name: None }], Some(GUID::from_u128(7)));
        assert_eq!(gone.at, 0);
        let here = Desktops::read();
        assert!(here.at < here.all.len());
    }
}
