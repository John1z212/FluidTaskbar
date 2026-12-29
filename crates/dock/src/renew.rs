//! Changes the dock for a newer version, in a process of its own that is a copy of the version before:
//! waits for the dock to end, puts the new one in its place and starts it. If that one does not
//! come up, the version before comes back.

use std::{
    path::Path,
    process::Child,
    thread::sleep,
    time::{Duration, Instant},
};

use dock_system::{
    guard::{spawn_dock, watches},
    home::{be_test_copy, own_name},
    log, renew,
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId},
    },
    core::{Owned, PCWSTR},
};

/// The dock ends within three seconds. Its guard may wait for Explorer after that.
const ENDS: Duration = Duration::from_secs(30);
const GIVES_BACK: Duration = Duration::from_secs(40);
/// How long the new one may take to show its bar, and how long it has to last from then on.
const COMES: Duration = Duration::from_secs(40);
const LASTS: Duration = Duration::from_secs(15);
const LOOK: Duration = Duration::from_millis(200);
/// Only for the version that asked for the new one.
const AS_VERSION: &str = "--as-version";

/// `args` are those of the dock. Returns whether the newer version runs.
pub fn renew(pid: u32, args: &[String]) -> bool {
    if args.iter().any(|arg| arg == "--test-copy") {
        be_test_copy();
    }
    // This one lies beside the dock, under its name but for the end.
    let Ok(exe) = std::env::current_exe().map(|own| own.with_extension("exe")) else { return false };
    if !ended(pid) {
        log!("update: the dock does not end, all stays as it is");
        return false;
    }
    let began = Instant::now();
    while watches(pid) && began.elapsed() < GIVES_BACK {
        sleep(LOOK);
    }
    if let Err(e) = renew::swap(&exe) {
        log!("update: the new version could not take its place: {e}");
        start(&exe, args);
        return false;
    }
    if start(&exe, &without(args)).is_some_and(|dock| comes_up(dock, bar_of)) {
        log!("update: the new version runs");
        return true;
    }
    match renew::take_back(&exe) {
        Ok(()) => log!("update: the version before is back"),
        Err(e) => log!("update: the version before could not come back: {e}"),
    }
    // One that runs already, because the guard of the new version was faster, stays the only one.
    start(&exe, args);
    false
}

fn start(exe: &Path, args: &[String]) -> Option<Child> {
    spawn_dock(exe, args).inspect_err(|e| log!("update: the dock could not be started: {e}")).ok()
}

/// One that is gone already cannot be opened any more.
fn ended(pid: u32) -> bool {
    // SAFETY: `Owned` closes the handle.
    unsafe {
        let Ok(dock) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else { return true };
        let dock: Owned<HANDLE> = Owned::new(dock);
        WaitForSingleObject(*dock, ENDS.as_millis() as u32) == WAIT_OBJECT_0
    }
}

/// `bar_of` tells which process shows the bar.
fn comes_up(mut dock: Child, bar_of: impl Fn() -> Option<u32>) -> bool {
    let (began, mut shown) = (Instant::now(), None);
    loop {
        match dock.try_wait() {
            // Somebody closed it. That is no fault.
            Ok(Some(status)) if status.success() => return true,
            // The user was faster and has opened the dock already.
            Ok(Some(_)) if shown.is_none() && bar_of().is_some() => return true,
            Ok(Some(status)) => {
                log!("update: the new version ended with {:#x}", status.code().unwrap_or(-1));
                return false;
            }
            _ => {}
        }
        if shown.is_none() && bar_of() == Some(dock.id()) {
            shown = Some(Instant::now());
        }
        match shown {
            Some(at) if at.elapsed() >= LASTS => return true,
            None if began.elapsed() >= COMES => {
                log!("update: the new version shows nothing");
                let _ = dock.kill();
                let _ = dock.wait();
                return false;
            }
            _ => sleep(LOOK),
        }
    }
}

/// Which process shows the bar of a dock.
fn bar_of() -> Option<u32> {
    let (class, mut owner) = (own_name("TaskbarDockInput"), 0);
    // SAFETY: A valid name and a valid output.
    unsafe {
        let window = FindWindowW(&class, PCWSTR::null()).ok()?;
        (GetWindowThreadProcessId(window, Some(&mut owner)) != 0).then_some(owner)
    }
}

/// The dock's options without the version it was to take itself for.
fn without(args: &[String]) -> Vec<String> {
    let mut args = args.to_vec();
    if let Some(at) = args.iter().position(|arg| arg == AS_VERSION) {
        args.drain(at..args.len().min(at + 2));
    }
    args
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_new_version_is_not_told_to_be_an_old_one() {
        let left = |line: &str| {
            let args: Vec<String> = line.split_whitespace().map(String::from).collect();
            without(&args).join(" ")
        };
        assert_eq!(left("--test-copy --as-version 1.0.5 --seconds 9"), "--test-copy --seconds 9");
        assert_eq!((left("--as-version"), left("--demo"), left("")), ("".into(), "--demo".into(), "".into()));
        // `tools/check_update.py` has a version that does not know it fail in this way.
        assert_eq!(left("--as-version 1.0.5 --as-version 1.0.5"), "--as-version 1.0.5");
    }

    #[test]
    fn a_version_that_fails_is_told_from_one_that_was_closed() {
        let mut child = std::process::Command::new("cmd").args(["/c", "exit 3"]).spawn().unwrap();
        child.wait().unwrap();
        assert!(ended(child.id()));
        assert!(!comes_up(child, || None), "it failed");
        let one = |code| std::process::Command::new("cmd").args(["/c", "exit", code]).spawn().unwrap();
        assert!(comes_up(one("0"), || None), "somebody closed it");
        assert!(comes_up(one("1"), || Some(0)), "the dock runs already");
        let child = one("1");
        let own = child.id();
        assert!(!comes_up(child, || Some(own)) || own == 0, "it had a bar, and died");
    }
}
