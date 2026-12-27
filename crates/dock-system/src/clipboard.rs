//! The text on the clipboard: read when the user pastes, written when they copy. For the list
//! of what was copied it is read each time, but never what a program marks as private, as
//! password managers do.

use std::{thread, time::Duration};

use windows::{
    Win32::{
        Foundation::{GlobalFree, HANDLE, HGLOBAL, HWND},
        System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT},
    },
    core::{HSTRING, Result},
};

use crate::com::aside;

/// Longer texts are cut off: when pasted, and in the list, as half a book is no clipping.
const MOST: usize = 4096;
const CLIPPING: usize = 100_000;
/// Whoever copies may still be at it.
const SETTLED: Duration = Duration::from_millis(60);
const TRIES: u32 = 5;

/// While it is open no other program can use it.
struct Open;

impl Open {
    fn new(owner: Option<HWND>) -> Option<Self> {
        // SAFETY: Closed again when it is dropped.
        unsafe { OpenClipboard(owner) }.ok().map(|()| Self)
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        // SAFETY: Opened by this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

/// Puts a text there, for any window of this thread. Returns whether it is there.
pub fn set_clipboard_text(owner: isize, text: &str) -> bool {
    let units: Vec<u16> = text.replace('\n', "\r\n").encode_utf16().chain([0]).collect();
    let Some(_open) = Open::new(Some(HWND(owner as *mut _))) else { return false };
    // SAFETY: The memory is as large as what is written into it. The clipboard owns it from the
    // moment it took it; until then it is freed here.
    unsafe {
        let Ok(memory) = GlobalAlloc(GMEM_MOVEABLE, size_of_val(&units[..])) else { return false };
        let start = GlobalLock(memory).cast::<u16>();
        if !start.is_null() {
            start.copy_from_nonoverlapping(units.as_ptr(), units.len());
            let _ = GlobalUnlock(memory);
            let put = || SetClipboardData(u32::from(CF_UNICODETEXT.0), Some(HANDLE(memory.0)));
            if EmptyClipboard().and_then(|()| put()).is_ok() {
                return true;
            }
        }
        let _ = GlobalFree(Some(memory));
        false
    }
}

pub fn clipboard_text() -> Option<String> {
    let _open = Open::new(None)?;
    read_text(MOST).map(|(text, _)| text)
}

/// The first `most` units of the text while the clipboard is open, and whether there is more.
fn read_text(most: usize) -> Option<(String, bool)> {
    // SAFETY: The memory belongs to the clipboard, which stays open while it is read, and no
    // more than its size is read.
    unsafe {
        let memory = HGLOBAL(GetClipboardData(u32::from(CF_UNICODETEXT.0)).ok()?.0);
        let start = GlobalLock(memory).cast::<u16>();
        if start.is_null() {
            return None;
        }
        // One more than wanted shows whether there is more.
        let units = std::slice::from_raw_parts(start, (GlobalSize(memory) / 2).min(most + 1));
        let text = first_of(units, most);
        let _ = GlobalUnlock(memory);
        Some(text)
    }
}

/// Until dropped, a window gets `WM_CLIPBOARDUPDATE` when something was copied.
pub struct ClipWatch(HWND);

impl ClipWatch {
    pub fn new(window: isize) -> Result<Self> {
        let window = HWND(window as *mut _);
        // SAFETY: Fails if the window is gone, as in `drop`.
        unsafe { AddClipboardFormatListener(window) }.map(|()| Self(window))
    }
}

impl Drop for ClipWatch {
    fn drop(&mut self) {
        // SAFETY: As above.
        let _ = unsafe { RemoveClipboardFormatListener(self.0) };
    }
}

/// `on` hears, on a thread of its own, the text that was just copied and whether that is only
/// its beginning. Nothing if it is empty or private.
pub fn read_copied(on: impl FnOnce(String, bool) + Send + 'static) {
    aside("clips", move || {
        let open = (0..TRIES).find_map(|_| {
            thread::sleep(SETTLED);
            Open::new(None)
        });
        let copied = open.filter(|_| !is_private()).and_then(|_open| read_text(CLIPPING));
        if let Some((text, cut)) = copied.filter(|(text, _)| !text.trim().is_empty()) {
            on(text, cut);
        }
    });
}

/// Asked while the clipboard is open.
fn is_private() -> bool {
    // SAFETY: The name ends with a zero.
    let format = |name: &str| unsafe { RegisterClipboardFormatW(&HSTRING::from(name)) };
    let marks = ["ExcludeClipboardContentFromMonitorProcessing", "Clipboard Viewer Ignore"];
    // SAFETY: Plain questions; the memory is read within its size.
    unsafe {
        if marks.iter().any(|mark| IsClipboardFormatAvailable(format(mark)).is_ok()) {
            return true;
        }
        let Ok(data) = GetClipboardData(format("CanIncludeInClipboardHistory")) else { return false };
        let memory = HGLOBAL(data.0);
        let start = GlobalLock(memory).cast::<u32>();
        let no = !start.is_null() && GlobalSize(memory) >= 4 && start.read_unaligned() == 0;
        let _ = GlobalUnlock(memory);
        no
    }
}

fn first_of(units: &[u16], most: usize) -> (String, bool) {
    let end = units.iter().position(|unit| *unit == 0).unwrap_or(units.len());
    let cut = end > most;
    // Not the first half of a letter that takes two.
    let half = cut && most > 0 && (0xD800..0xDC00).contains(&units[most - 1]);
    (String::from_utf16_lossy(&units[..end.min(most) - usize::from(half)]), cut)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_that_is_cut_says_so_and_ends_with_a_whole_letter() {
        let units = |text: &str| text.encode_utf16().chain([0, 7]).collect::<Vec<_>>();
        assert_eq!(first_of(&units("Âm"), 5), ("Âm".into(), false));
        assert_eq!(first_of(&units("abcde"), 5), ("abcde".into(), false));
        assert_eq!(first_of(&units("abcdef")[..6], 5), ("abcde".into(), true));
        // Two units make this one.
        assert_eq!(first_of(&units("abcd😀")[..6], 5), ("abcd".into(), true));
    }
}
