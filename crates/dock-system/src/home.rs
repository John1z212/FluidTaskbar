//! Where the dock keeps its files, and what it writes down there: `data/dock.log`.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering::Relaxed},
};

use windows::{Win32::System::SystemInformation::GetLocalTime, core::HSTRING};

/// Whether this program runs beside the dock in use, to try things.
static TEST_COPY: AtomicBool = AtomicBool::new(false);
/// The log starts anew beyond this many bytes; the one before is kept.
const LIMIT: u64 = 512 * 1024;

/// Call first of all: the two must not share a file or a name.
pub fn be_test_copy() {
    TEST_COPY.store(true, Relaxed);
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
