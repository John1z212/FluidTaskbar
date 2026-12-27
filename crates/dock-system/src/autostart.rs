//! Whether the dock starts with Windows: an entry of the user's own, as Task Manager lists it.

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        System::Registry::*,
    },
    core::{HSTRING, PCWSTR, Result, w},
};

use crate::home::own_name;

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager notes what the user turned off there.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

pub struct Autostart {
    name: HSTRING,
    command: String,
}

impl Autostart {
    /// The entry of this program.
    pub fn new() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        Some(Self { name: own_name("TaskbarDock"), command: format!("\"{}\"", exe.display()) })
    }

    /// What starts now. `None` if nothing does.
    fn command(&self) -> Option<String> {
        let mut command = [0_u16; 1024];
        let known = self.read(RUN, RRF_RT_REG_SZ, &mut command);
        let end = command.iter().position(|unit| *unit == 0).unwrap_or_default();
        known.then(|| String::from_utf16_lossy(&command[..end]))
    }

    /// The user has opened the dock. Starts with Windows from the `first` time on, until they say
    /// otherwise, and from where the program lies now.
    pub fn mind(&self, first: bool) -> Result<()> {
        if first {
            return self.set(true);
        }
        let moved = self.command().is_some_and(|command| !command.eq_ignore_ascii_case(&self.command));
        if moved { self.write() } else { Ok(()) }
    }

    pub fn is_on(&self) -> bool {
        let mut state = [0_u16; 32];
        let same = self.command().is_some_and(|command| command.eq_ignore_ascii_case(&self.command));
        same && !(self.read(APPROVED, RRF_RT_REG_BINARY, &mut state) && state[0] & 1 == 1)
    }

    fn read(&self, key: PCWSTR, kind: REG_ROUTINE_FLAGS, into: &mut [u16]) -> bool {
        let (mut size, into) = (size_of_val(into) as u32, Some(into.as_mut_ptr().cast()));
        // SAFETY: Writes at most `size` bytes.
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &self.name, kind, None, into, Some(&mut size)) }.is_ok()
    }

    pub fn set(&self, on: bool) -> Result<()> {
        if on {
            self.write()?;
        } else {
            self.forget(RUN)?;
        }
        // What Task Manager noted about it is out of date.
        self.forget(APPROVED)
    }

    fn write(&self) -> Result<()> {
        let text: Vec<u16> = self.command.encode_utf16().chain([0]).collect();
        let (data, size) = (Some(text.as_ptr().cast()), size_of_val(&text[..]) as u32);
        // SAFETY: The text ends with a zero and is as long as said.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &self.name, REG_SZ.0, data, size) }.ok()
    }

    fn forget(&self, key: PCWSTR) -> Result<()> {
        // SAFETY: Both names end with a zero.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &self.name) } {
            WIN32_ERROR(0) | ERROR_FILE_NOT_FOUND => Ok(()),
            e => e.ok(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An entry that starts nothing, gone again at the end.
    struct Entry(Autostart);

    impl Drop for Entry {
        fn drop(&mut self) {
            let _ = self.0.set(false);
        }
    }

    fn entry(name: &str) -> Entry {
        let name = format!("TaskbarDock.UnitTest.{name}.{}", std::process::id());
        Entry(Autostart { name: name.into(), command: "\"D:\\nothing here\\dock.exe\"".into() })
    }

    #[test]
    fn it_can_be_turned_on_and_off() {
        let Entry(start) = &entry("Turn");
        assert!(!start.is_on());
        start.set(false).unwrap();
        start.set(true).unwrap();
        assert!(start.is_on());
        start.set(false).unwrap();
        assert!(!start.is_on());
    }

    #[test]
    fn an_entry_of_another_folder_does_not_count() {
        let Entry(start) = &entry("Moved");
        start.set(true).unwrap();
        let moved = Autostart { name: start.name.clone(), command: "\"D:\\elsewhere\\dock.exe\"".into() };
        assert!(!moved.is_on());
        moved.set(true).unwrap();
        assert!(moved.is_on() && !start.is_on());
    }

    #[test]
    fn what_task_manager_turned_off_is_off() {
        let Entry(start) = &entry("Off");
        start.set(true).unwrap();
        let off = [3_u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
        let data = Some(off.as_ptr().cast());
        // SAFETY: As long as said.
        let wrote = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, APPROVED, &start.name, REG_BINARY.0, data, 12) };
        assert!(wrote.is_ok() && !start.is_on());
        start.set(true).unwrap();
        assert!(start.is_on());
    }
}
