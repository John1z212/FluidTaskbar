//! Puts a newer version of the program in its place, so that there is a whole program under its name
//! at every moment, whatever happens: the power may fail, the disk may be full, another program may
//! hold the file. A copy of this version stays beside it until the new one has proven itself.

use std::{
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};

use windows::Win32::Security::Cryptography::{BCRYPT_SHA256_ALG_HANDLE, BCryptHash};

use crate::log;

/// What looks at every new program may hold it for a moment, and what belongs to the dock may take
/// a moment to end.
const TRIES: u32 = 12;
const PAUSE: Duration = Duration::from_millis(300);

/// The newer version until it takes its place, and the copy of the version before.
fn beside(exe: &Path) -> (PathBuf, PathBuf) {
    (exe.with_extension("new"), exe.with_extension("old"))
}

/// Whether files can be put where the program is. It is not so in `Program Files`.
pub fn can_write() -> bool {
    let probe = || fs::write(beside(&std::env::current_exe()?).0, "");
    probe().inspect_err(|e| log!("update: nothing can be written beside the program: {e}")).is_ok()
}

/// Lays the newer version down beside this one, if it is what it should be.
pub fn keep(bytes: &[u8], sha: &[u8; 32]) -> io::Result<()> {
    keep_at(&beside(&std::env::current_exe()?).0, bytes, sha)
}

fn keep_at(new: &Path, bytes: &[u8], sha: &[u8; 32]) -> io::Result<()> {
    let is_it = |bytes: &[u8]| match hash(bytes) {
        Some(found) if found == *sha => Ok(()),
        _ => Err(io::Error::other("it is not the file that was published")),
    };
    is_it(bytes)?;
    let write = || {
        let mut file = File::create(new)?;
        file.write_all(bytes)?;
        // Not only in memory: the power may fail right after the change.
        file.sync_all()?;
        drop(file);
        is_it(&fs::read(new)?)
    };
    write().inspect_err(|_| drop(fs::remove_file(new)))
}

/// Copies this version beside itself, for that to change the two: a program that runs cannot be
/// written over. Returns where the copy is.
pub fn step_aside() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let old = beside(&exe).1;
    fs::copy(&exe, &old)?;
    File::options().write(true).open(&old).and_then(|file| file.sync_all())?;
    Ok(old)
}

/// Puts the newer version at `exe`. If that fails all is as it was.
pub fn swap(exe: &Path) -> io::Result<()> {
    let (new, _) = beside(exe);
    if fs::metadata(&new)?.len() == 0 {
        return Err(io::Error::other("there is no newer version"));
    }
    take_place(&new, exe)
}

/// Puts the version before back at `exe`.
pub fn take_back(exe: &Path) -> io::Result<()> {
    take_place(&beside(exe).1, exe)
}

/// Windows does this in one step, so there always is a program at `exe`. Only where something still
/// runs from there it has to go in two.
fn take_place(from: &Path, exe: &Path) -> io::Result<()> {
    if patiently(|| fs::rename(from, exe)).is_ok() {
        return Ok(());
    }
    fs::metadata(from)?;
    let aside = exe.with_extension("gone");
    let _ = fs::remove_file(&aside);
    fs::rename(exe, &aside)?;
    patiently(|| fs::rename(from, exe)).inspect_err(|_| {
        if let Err(e) = patiently(|| fs::rename(&aside, exe)) {
            log!("update: the program could not be put back: {e}");
        }
    })
}

/// Removes what an update has left. What still runs cannot be deleted, and stays for the next time:
/// so the copy of the version before is there for as long as it watches the new one.
pub fn tidy() {
    if let Ok(exe) = std::env::current_exe() {
        for left in ["new", "old", "gone"] {
            let _ = fs::remove_file(exe.with_extension(left));
        }
    }
}

fn patiently(does: impl Fn() -> io::Result<()>) -> io::Result<()> {
    for _ in 1..TRIES {
        match does() {
            // Waiting brings no file that is not there.
            Err(e) if e.kind() != io::ErrorKind::NotFound => sleep(PAUSE),
            done => return done,
        }
    }
    does()
}

/// SHA-256.
fn hash(bytes: &[u8]) -> Option<[u8; 32]> {
    let mut out = [0; 32];
    // SAFETY: A handle that Windows always has, and an output as long as this hash.
    unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, bytes, &mut out) }.is_ok().then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dock-renew-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_new_version_takes_its_place_and_the_one_before_comes_back() {
        let dir = folder("swap");
        let exe = dir.join("My Dock.exe");
        let read = |name: &str| fs::read_to_string(dir.join(name)).ok();
        fs::write(&exe, "one").unwrap();
        fs::write(dir.join("My Dock.new"), "two").unwrap();
        fs::write(dir.join("My Dock.old"), "one").unwrap();
        swap(&exe).unwrap();
        assert_eq!((read("My Dock.exe").as_deref(), read("My Dock.new")), (Some("two"), None));
        take_back(&exe).unwrap();
        assert_eq!((read("My Dock.exe").as_deref(), read("My Dock.old")), (Some("one"), None));
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_program_that_still_runs_is_changed_all_the_same() {
        let dir = folder("runs");
        let exe = dir.join("dock.exe");
        fs::copy(r"C:\Windows\System32\PING.EXE", &exe).unwrap();
        fs::write(dir.join("dock.new"), "two").unwrap();
        let mut runs = std::process::Command::new(&exe)
            .args(["-n", "30", "127.0.0.1"])
            .stdout(std::process::Stdio::null())
            .spawn()
            .unwrap();
        let done = swap(&exe);
        let there = fs::read(&exe).unwrap();
        runs.kill().unwrap();
        runs.wait().unwrap();
        assert!(done.is_ok() && there == b"two", "{done:?}");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn whatever_is_missing_the_program_stays_where_it_is() {
        let dir = folder("none");
        let exe = dir.join("dock.exe");
        fs::write(&exe, "one").unwrap();
        assert!(swap(&exe).is_err() && take_back(&exe).is_err());
        fs::write(dir.join("dock.new"), "").unwrap();
        assert!(swap(&exe).is_err(), "only a probe");
        assert_eq!(fs::read_to_string(&exe).unwrap(), "one");
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn only_the_file_that_was_published_is_kept() {
        let dir = folder("keep");
        let (new, abc) = (dir.join("dock.new"), hash(b"abc").unwrap());
        for wrong in ["", "ab", "abd", "abcd", "<html>404</html>"] {
            assert!(keep_at(&new, wrong.as_bytes(), &abc).is_err() && !new.exists(), "{wrong}");
        }
        keep_at(&new, b"abc", &abc).unwrap();
        assert_eq!(fs::read(&new).unwrap(), b"abc");
        assert!(keep_at(&dir.join("no such folder").join("x"), b"abc", &abc).is_err());
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn a_file_is_known_by_its_hash() {
        let abc = hash(b"abc").unwrap();
        assert_eq!((abc[0], abc[1], abc[31]), (0xba, 0x78, 0xad));
    }
}
