//! Where the dock keeps its files, and the spare copy of the user's own ones in AppData.

use std::{
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
};

use windows::core::HSTRING;

use crate::log;

/// Whether this program runs beside the dock in use, to try things.
static TEST_COPY: AtomicBool = AtomicBool::new(false);
/// What the user has made. Not what the dock can find out again.
const OWN: [&str; 4] = [SETTINGS, "desk.json", "clocks.json", "usage.json"];
const SETTINGS: &str = "config.json";
/// The shortcuts that were dropped on the dock.
const PINS: &str = "pins";
/// Named after the dock: other programs in the same folder may have a `data` as well.
const FOLDER: &str = "FluidTaskbar-data";
/// Up to 1.0.7.
const OLD_FOLDER: &str = "data";
/// All that those versions wrote there, besides what is in `OLD_FOLDERS`. The settings last: they
/// tell whose folder it is.
const OLD_FILES: [&str; 11] = [
    "taskbar-original",
    "desk.json",
    "clocks.json",
    "usage.json",
    "claude.json",
    "failures",
    "config.broken.json",
    "desk.broken.json",
    "dock.log",
    "dock.old.log",
    SETTINGS,
];
const OLD_FOLDERS: [&str; 2] = [PINS, "lyrics"];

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
    target.unwrap_or(exe).with_file_name(if test_copy { "data-test" } else { FOLDER })
}

/// Brings the files of older versions out of `data`. Only while no other dock runs. Returns how many
/// there were.
pub fn leave_old_folder() -> usize {
    match data_dir() {
        Ok(new) if !is_test_copy() => take_over(&new.with_file_name(OLD_FOLDER), &new),
        _ => 0,
    }
}

/// Files of other programs stay where they are. So does what is newer in `new`: an older version that
/// came back for a while has written into `old` again, and then that is the newer one.
fn take_over(old: &Path, new: &Path) -> usize {
    if !is_ours(old) {
        return 0;
    }
    let inside = |folder: &&str| {
        let all = fs::read_dir(old.join(folder)).into_iter().flatten().flatten();
        all.map(|file| Path::new(folder).join(file.file_name())).collect::<Vec<_>>()
    };
    let changed = |file: &Path| fs::metadata(file).and_then(|about| about.modified()).ok();
    let mut count = 0;
    for name in OLD_FOLDERS.iter().flat_map(inside).chain(OLD_FILES.iter().map(PathBuf::from)) {
        let (from, to) = (old.join(&name), new.join(&name));
        if !from.is_file() || changed(&from) <= changed(&to) {
            continue;
        }
        match carry(&from, &to) {
            Ok(()) => count += 1,
            Err(e) => log!("dock: a file stays in the old folder: {e}"),
        }
    }
    // Only empty ones go.
    OLD_FOLDERS.iter().for_each(|folder| drop(fs::remove_dir(old.join(folder))));
    let _ = fs::remove_dir(old);
    count
}

/// Whether the dock has made the folder. Without settings of the dock there is what it notes by itself.
fn is_ours(folder: &Path) -> bool {
    match fs::read(folder.join(SETTINGS)) {
        Ok(text) => String::from_utf8_lossy(&text).contains("\"minimised\""),
        Err(e) => {
            e.kind() == io::ErrorKind::NotFound
                && ["usage.json", "taskbar-original"].iter().any(|name| folder.join(name).is_file())
        }
    }
}

fn carry(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir_all(to.parent().unwrap_or(to))?;
    fs::rename(from, to).or_else(|_| {
        // Another program holds it. Never half a file, as below.
        let half = to.with_extension("half");
        fs::copy(from, &half)?;
        fs::rename(half, to)
    })
}

/// Where a shortcut that was dropped on the dock is now, if the settings still know it in the
/// folder of before.
pub fn moved_pin(open: &str) -> Option<String> {
    moved_pin_in(open, &data_dir().ok()?.join(PINS))
}

fn moved_pin_in(open: &str, pins: &Path) -> Option<String> {
    let open = Path::new(open);
    let here = pins.join(open.file_name()?);
    let was_ours = open.parent()?.file_name()? == PINS && open != here;
    (was_ours && here.is_file()).then(|| here.to_string_lossy().into_owned())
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

/// Takes the settings from the spare copy if there are none: the folder was deleted, or the dock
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

    /// Two folders of their own, and what is in a file there.
    fn folders(name: &str) -> (PathBuf, PathBuf, PathBuf) {
        let dir = std::env::temp_dir().join(format!("dock-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let (old, new) = (dir.join(OLD_FOLDER), dir.join(FOLDER));
        fs::create_dir_all(old.join(PINS)).unwrap();
        fs::create_dir_all(&new).unwrap();
        (dir, old, new)
    }

    const OURS: &str = r#"{"minimised": "drop"}"#;

    #[test]
    fn the_files_of_older_versions_come_along_and_their_folder_goes() {
        let (dir, old, new) = folders("moves");
        fs::create_dir_all(old.join("lyrics")).unwrap();
        let all = [
            (SETTINGS, OURS),
            ("desk.json", "note"),
            ("pins/a.lnk", "link"),
            ("lyrics/1.json", "la"),
            ("taskbar-original", "1"),
        ];
        all.iter().for_each(|(name, text)| fs::write(old.join(name), text).unwrap());
        assert_eq!(take_over(&old, &new), all.len());
        for (name, text) in all {
            assert_eq!(fs::read_to_string(new.join(name)).unwrap(), text, "{name}");
        }
        assert!(!old.exists());
        assert_eq!(take_over(&old, &new), 0);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn files_of_other_programs_stay_where_they_are() {
        let (dir, old, new) = folders("others");
        fs::write(old.join("save.dat"), "theirs").unwrap();
        fs::write(old.join(SETTINGS), r#"{"volume": 3}"#).unwrap();
        assert_eq!(take_over(&old, &new), 0, "nothing there is of the dock");
        fs::write(old.join(SETTINGS), OURS).unwrap();
        assert_eq!(take_over(&old, &new), 1, "both share the folder");
        assert_eq!(fs::read_to_string(old.join("save.dat")).unwrap(), "theirs");
        // Nobody has changed a setting yet.
        fs::write(old.join("usage.json"), "{}").unwrap();
        assert_eq!(take_over(&old, &new), 1);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn after_an_older_version_came_back_the_newer_file_counts() {
        let (dir, old, new) = folders("back");
        let write = |file: PathBuf, text: &str, age: u64| {
            fs::write(&file, text).unwrap();
            let time = std::time::SystemTime::now() - std::time::Duration::from_secs(age);
            fs::File::options().write(true).open(file).unwrap().set_modified(time).unwrap();
        };
        write(old.join(SETTINGS), OURS, 10);
        write(new.join(SETTINGS), "before", 60);
        write(old.join("desk.json"), "before", 60);
        write(new.join("desk.json"), "newer", 10);
        assert_eq!(take_over(&old, &new), 1);
        assert_eq!(fs::read_to_string(new.join(SETTINGS)).unwrap(), OURS);
        assert_eq!(fs::read_to_string(new.join("desk.json")).unwrap(), "newer");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_dropped_shortcut_is_found_in_the_folder_of_now() {
        let (dir, old, new) = folders("pins");
        let pins = new.join(PINS);
        fs::create_dir_all(&pins).unwrap();
        fs::write(pins.join("a.lnk"), "").unwrap();
        let text = |path: PathBuf| path.to_string_lossy().into_owned();
        let here = Some(text(pins.join("a.lnk")));
        assert_eq!(moved_pin_in(&text(old.join("pins/a.lnk")), &pins), here);
        assert_eq!(moved_pin_in(r"D:\Elsewhere\data\pins\a.lnk", &pins), here, "the dock was moved");
        for other in [r"C:\apps\a.lnk", r"D:\data\pins\b.lnk", r"shell:AppsFolder\x!App", "", &text(pins.join("a.lnk"))]
        {
            assert_eq!(moved_pin_in(other, &pins), None, "{other}");
        }
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn the_files_lie_next_to_the_program_or_to_target() {
        for (exe, dir) in [
            (r"C:\apps\dock\dock.exe", r"C:\apps\dock\FluidTaskbar-data"),
            (r"C:\Dock\dock.exe", r"C:\Dock\FluidTaskbar-data"),
            (r"C:\Dock\target\release\dock.exe", r"C:\Dock\FluidTaskbar-data"),
            (r"C:\Dock\target\debug\deps\dock-1.exe", r"C:\Dock\FluidTaskbar-data"),
        ] {
            assert_eq!(data_dir_for(Path::new(exe), false), Path::new(dir));
        }
        let test = data_dir_for(Path::new(r"C:\Dock\target\v2\debug\dock.exe"), true);
        assert_eq!(test, Path::new(r"C:\Dock\data-test"));
    }
}
