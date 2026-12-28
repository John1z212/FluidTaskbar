//! Where the dock keeps its files, the spare copy of the user's own ones in AppData, and what
//! it writes down: `data/dock.log`.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use windows::{Win32::System::SystemInformation::GetLocalTime, core::HSTRING};

use crate::log;

/// Whether this program runs beside the dock in use, to try things.
static TEST_COPY: AtomicBool = AtomicBool::new(false);
/// The log starts anew beyond this many bytes; the one before is kept.
const LIMIT: u64 = 512 * 1024;
/// What the user has made. Not the log, nor what the dock can find out again.
const OWN: [&str; 4] = [SETTINGS, "desk.json", "clocks.json", "usage.json"];
const SETTINGS: &str = "config.json";
/// The shortcuts that were dropped on the dock.
const PINS: &str = "pins";

/// Call first of all: the two must not share a file or a name.
pub fn be_test_copy() {
    TEST_COPY.store(true, Relaxed);
}

pub fn is_test_copy() -> bool {
    TEST_COPY.load(Relaxed)
}

/// A name for the whole system, of its own in a test copy.
pub fn own_name(name: &str) -> HSTRING {
    if TEST_COPY.load(Relaxed) { format!("{name}.Test").into() } else { name.into() }
}

/// The dock's folder, made if needed.
pub fn data_dir() -> io::Result<PathBuf> {
    let dir = data_dir_for(&std::env::current_exe()?, TEST_COPY.load(Relaxed));
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

/// Next to the program. A build in `target` uses the folder of the project, so that cleaning
/// up keeps the settings.
fn data_dir_for(exe: &Path, test_copy: bool) -> PathBuf {
    let target = exe.ancestors().find(|dir| dir.file_name().is_some_and(|name| name == "target"));
    target.unwrap_or(exe).with_file_name(if test_copy { "data-test" } else { "data" })
}

/// Where the spare copy is. A test copy of the dock has none.
fn spare_dir() -> Option<PathBuf> {
    let roaming = std::env::var_os("APPDATA").filter(|dir| !dir.is_empty() && !TEST_COPY.load(Relaxed))?;
    Some(Path::new(&roaming).join("FluidTaskbar"))
}

/// Brings the spare copy up to date. May take a while: not for the thread that draws.
pub fn keep_spare() {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock();
    if let (Ok(data), Some(spare)) = (data_dir(), spare_dir())
        && let Err(e) = copy_own(&data, &spare, true)
    {
        log!("dock: the spare copy of the settings could not be made: {e}");
    }
}

/// Takes the settings from the spare copy if there are none: `data` was deleted, or the dock
/// lies in a new folder. Nothing that is there is changed.
pub fn fetch_spare() {
    let (Ok(data), Some(spare)) = (data_dir(), spare_dir()) else { return };
    if data.join(SETTINGS).exists() || !spare.join(SETTINGS).exists() {
        return;
    }
    match copy_own(&spare, &data, false) {
        Ok(()) => log!("dock: the settings come from the spare copy"),
        Err(e) => log!("dock: the spare copy of the settings could not be used: {e}"),
    }
}

/// Copies what is new. `over`: also what the other side has in another state.
fn copy_own(from: &Path, to: &Path, over: bool) -> io::Result<()> {
    let pins =
        fs::read_dir(from.join(PINS)).into_iter().flatten().flatten().map(|pin| Path::new(PINS).join(pin.file_name()));
    // The settings last: once they are there, nothing is fetched any more.
    for name in pins.chain(OWN.iter().rev().map(PathBuf::from)) {
        let (Ok(new), file) = (fs::read(from.join(&name)), to.join(&name)) else { continue };
        let old = fs::read(&file);
        if old.as_ref().is_ok_and(|old| !over || *old == new) {
            continue;
        }
        fs::create_dir_all(file.parent().unwrap_or(to))?;
        // Never half a file, whatever happens meanwhile.
        let half = file.with_extension("half");
        fs::write(&half, new)?;
        fs::rename(half, file)?;
    }
    Ok(())
}

/// Where the user's own taskbar setting waits while the taskbar is hidden.
pub fn taskbar_backup() -> io::Result<PathBuf> {
    Ok(data_dir()?.join("taskbar-original"))
}

/// Writes one line down, like `println!`. Never titles, texts or names of the user's things.
#[macro_export]
macro_rules! log {
    ($($text:tt)+) => { $crate::home::line(&format!($($text)+)) };
}

/// A log that cannot be written is no reason to stop.
pub fn line(text: &str) {
    let Ok(dir) = data_dir() else { return };
    let file = dir.join("dock.log");
    if fs::metadata(&file).is_ok_and(|about| about.len() > LIMIT) {
        let _ = fs::rename(&file, dir.join("dock.old.log"));
    }
    // SAFETY: Only reads the clock.
    let t = unsafe { GetLocalTime() };
    let day = format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
    let time = format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    if let Ok(mut file) = OpenOptions::new().create(true).append(true).open(file) {
        let _ = writeln!(file, "{day} {time} [{}] {text}", std::process::id());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spare_copy_follows_and_comes_back_only_where_nothing_is() {
        let dir = std::env::temp_dir().join(format!("dock-spare-{}", std::process::id()));
        let (data, spare, new) = (dir.join("data"), dir.join("spare"), dir.join("new"));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(data.join(PINS)).unwrap();
        for (name, text) in [(SETTINGS, "one"), ("desk.json", "note"), ("pins/a.lnk", "link"), ("dock.log", "log")] {
            fs::write(data.join(name), text).unwrap();
        }
        copy_own(&data, &spare, true).unwrap();
        fs::write(data.join(SETTINGS), "two").unwrap();
        copy_own(&data, &spare, true).unwrap();
        let read = |dir: &Path, name: &str| fs::read_to_string(dir.join(name)).ok();
        assert_eq!(read(&spare, SETTINGS).as_deref(), Some("two"));
        assert_eq!(read(&spare, "pins/a.lnk").as_deref(), Some("link"));
        assert_eq!((read(&spare, "dock.log"), read(&spare, "config.half")), (None, None));

        fs::create_dir_all(&new).unwrap();
        fs::write(new.join("desk.json"), "newer note").unwrap();
        copy_own(&spare, &new, false).unwrap();
        assert_eq!(read(&new, SETTINGS).as_deref(), Some("two"));
        assert_eq!(read(&new, "desk.json").as_deref(), Some("newer note"));
        // Lost in `data` is not lost in the copy.
        fs::remove_file(data.join("desk.json")).unwrap();
        copy_own(&data, &spare, true).unwrap();
        assert_eq!(read(&spare, "desk.json").as_deref(), Some("note"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_files_lie_next_to_the_program_or_to_target() {
        for (exe, dir) in [
            (r"C:\apps\dock\dock.exe", r"C:\apps\dock\data"),
            (r"C:\Dock\dock.exe", r"C:\Dock\data"),
            (r"C:\Dock\target\release\dock.exe", r"C:\Dock\data"),
            (r"C:\Dock\target\debug\deps\dock-1.exe", r"C:\Dock\data"),
        ] {
            assert_eq!(data_dir_for(Path::new(exe), false), Path::new(dir));
        }
        let test = data_dir_for(Path::new(r"C:\Dock\target\v2\debug\dock.exe"), true);
        assert_eq!(test, Path::new(r"C:\Dock\data-test"));
    }
}
