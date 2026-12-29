//! How the dock and its guard find each other. The guard is a second process of the
//! same program that gives the taskbar back when the dock dies.

use std::{
    io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Child, Command},
    time::Duration,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_OBJECT_0},
        System::Threading::*,
    },
    core::{HSTRING, Owned, Result},
};

/// What the first word on its command line asks of the guard.
pub const LAUNCH: &str = "--launch";
pub const WATCH: &str = "--watch";
pub const RESTORE: &str = "--restore";
/// Not the guard: puts a newer version in the place of this one.
pub const RENEW: &str = "--renew";

fn ready_event(pid: u32) -> HSTRING {
    format!("Local\\dock-guard-ready-{pid}").into()
}

fn alive_mutex(pid: u32) -> HSTRING {
    format!("Local\\dock-guard-alive-{pid}").into()
}

/// Starts the guard of this program and waits until it watches. Without it the taskbar must
/// not be hidden: nothing would bring it back after a crash. `args` are those of the dock,
/// for starting it again.
pub fn start(hwnd: isize, args: &[String], wait: Duration) -> io::Result<bool> {
    let pid = std::process::id();
    // SAFETY: Creates an event with a valid name; `Owned` closes it.
    let ready: Owned<HANDLE> = unsafe { Owned::new(CreateEventW(None, true, false, &ready_event(pid))?) };
    // SAFETY: A live handle. The guard before this one has set it.
    unsafe { ResetEvent(*ready)? };
    spawn(LAUNCH, pid, hwnd, args)?;
    // SAFETY: As above.
    Ok(unsafe { WaitForSingleObject(*ready, wait.as_millis() as u32) } == WAIT_OBJECT_0)
}

/// Starts it outside of this program's group and job, so that ending the dock with all it
/// started does not take the guard along.
pub fn spawn(mode: &str, pid: u32, hwnd: isize, args: &[String]) -> io::Result<()> {
    spawn_from(&std::env::current_exe()?, mode, pid, hwnd, args)
}

/// The same with another copy of this program.
pub fn spawn_from(exe: &Path, mode: &str, pid: u32, hwnd: isize, args: &[String]) -> io::Result<()> {
    let start = |flags: PROCESS_CREATION_FLAGS| {
        let flags = (CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP | flags).0;
        Command::new(exe).args([mode, &pid.to_string(), &hwnd.to_string()]).args(args).creation_flags(flags).spawn()
    };
    // Some jobs do not allow leaving them.
    start(CREATE_BREAKAWAY_FROM_JOB).or_else(|_| start(Default::default())).map(drop)
}

/// Starts the dock as the user does. The guard's own low priority must not pass on.
pub fn spawn_dock(exe: &Path, args: &[String]) -> io::Result<Child> {
    Command::new(exe).args(args).creation_flags(NORMAL_PRIORITY_CLASS.0).spawn()
}

/// Whether a guard watches this program.
pub fn is_alive() -> bool {
    watches(std::process::id())
}

/// Whether a guard watches that one.
pub fn watches(pid: u32) -> bool {
    let name = alive_mutex(pid);
    // SAFETY: A valid name; `Owned` closes the handle.
    unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &name).map(|mutex| Owned::new(mutex)) }.is_ok()
}

/// The guard says that it watches `pid`, for as long as it keeps what this returns.
pub fn announce(pid: u32) -> Result<Owned<HANDLE>> {
    // SAFETY: Valid names; `Owned` closes the handles.
    unsafe {
        let alive = Owned::new(CreateMutexW(None, false, &alive_mutex(pid))?);
        SetEvent(*Owned::new(OpenEventW(EVENT_MODIFY_STATE, false, &ready_event(pid))?))?;
        Ok(alive)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guard_is_alive_as_long_as_it_says_so() {
        let pid = std::process::id();
        assert!(announce(pid).is_err(), "nobody waits for it");
        // SAFETY: A valid name; `Owned` closes the handle.
        let ready: Owned<HANDLE> = unsafe { Owned::new(CreateEventW(None, true, false, &ready_event(pid)).unwrap()) };
        assert!(!is_alive());
        let watching = announce(pid).unwrap();
        // SAFETY: A live handle.
        assert_eq!(unsafe { WaitForSingleObject(*ready, 0) }, WAIT_OBJECT_0);
        assert!(is_alive());
        drop(watching);
        assert!(!is_alive());
    }
}
