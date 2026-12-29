//! The night light of Windows. There is no documented way to ask for it or set it: Windows keeps
//! it in the user's part of the registry, and follows what is written there at once.

use windows::{
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_BINARY, RRF_RT_REG_BINARY, RegSetKeyValueW},
    core::{HSTRING, PCWSTR, w},
};

use crate::{log, state::unix_now, strays::value};

const STATE: &str = concat!(
    r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current",
    r"\default$windows.data.bluelightreduction.bluelightreductionstate",
    r"\windows.data.bluelightreduction.bluelightreductionstate"
);
const DATA: PCWSTR = w!("Data");
/// Begins the whole, and what lies in it.
const HEAD: [u8; 4] = [0x43, 0x42, 1, 0];
/// Follows the inner one while the light is warm.
const WARM: [u8; 2] = [0x10, 0];
/// From 1601 to 1970, in seconds.
const EPOCH: f64 = 11_644_473_600.0;

/// Seven bits in a byte, the lowest first.
fn number(mut n: u64) -> Vec<u8> {
    let mut all = Vec::new();
    while n > 127 {
        all.push(n as u8 | 128);
        n >>= 7;
    }
    all.push(n as u8);
    all
}

fn write(on: bool, now: f64) -> Vec<u8> {
    let warm: &[u8] = if on { &WARM } else { &[] };
    let changed = number(((now + EPOCH) * 1e7) as u64);
    let inner = [&HEAD, warm, &[0xd0, 0x0a, 2, 0xc6, 0x14], &changed, &[0]].concat();
    let long = [0x2a, 0x2b, 0x0e, inner.len() as u8];
    [&HEAD, &[0x0a, 2, 1, 0, 0x2a, 6][..], &number(now as u64), &long, &inner, &[0; 3]].concat()
}

/// `None` if it is nothing this knows.
fn read(all: &[u8]) -> Option<bool> {
    let rest = all.strip_prefix(&HEAD)?;
    // Without the inner one it was never used.
    let inner = rest.windows(HEAD.len()).position(|part| part == HEAD);
    Some(inner.is_some_and(|at| rest[at + HEAD.len()..].starts_with(&WARM)))
}

/// Whether the light of the screen is warm now. `None` where Windows has nothing of the kind.
pub fn is_warm() -> Option<bool> {
    read(&value(STATE, DATA, RRF_RT_REG_BINARY)?)
}

/// Makes it warm, or as it always is.
pub fn set_warm(on: bool) {
    if is_warm().is_none_or(|warm| warm == on) {
        return;
    }
    let state = write(on, unix_now());
    // SAFETY: The value is as long as said, and the texts end with a zero.
    let wrote = unsafe {
        let from = Some(state.as_ptr().cast());
        RegSetKeyValueW(HKEY_CURRENT_USER, &HSTRING::from(STATE), DATA, REG_BINARY.0, from, state.len() as u32)
    };
    if let Err(e) = wrote.ok() {
        log!("night: the light could not be changed: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_is_what_windows_writes_and_is_read_again() {
        let now = 1_798_549_000.0;
        let (off, on) = (write(false, now), write(true, now));
        // As seen on a computer after its own switch was used.
        assert_eq!((off.len(), on.len()), (41, 43));
        assert_eq!((off[18], on[18]), (0x13, 0x15));
        assert_eq!(off[..10], [0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 6]);
        assert_eq!(off[15..28], [0x2a, 0x2b, 0x0e, 0x13, 0x43, 0x42, 1, 0, 0xd0, 0x0a, 2, 0xc6, 0x14]);
        assert_eq!((read(&off), read(&on)), (Some(false), Some(true)));
        let unused = [0x43, 0x42, 1, 0, 0x0a, 2, 1, 0, 0x2a, 0x2a, 0, 0, 0];
        assert_eq!((read(&unused), read(&[]), read(&[1, 2, 3, 4, 5])), (Some(false), None, None));
        assert_eq!(number(300), [0xac, 2]);
    }
}
