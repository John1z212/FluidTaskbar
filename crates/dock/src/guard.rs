//! Gives the taskbar of Windows back when the dock ends, crashes or hangs, and starts the dock
//! again if it did not mean to end. A second process of the same program: one file is all there
//! is to download.

use std::{
    fs, io,
    thread::sleep,
    time::{Duration, SystemTime},
};

use crate::renew::renew;
use dock_core::{
    config::Config,
    retry::{WITHIN, may_restart},
    speech::{say, speak},
};
use dock_system::{
    explorer::Bars,
    guard::{self, LAUNCH, RENEW, RESTORE, WATCH},
    home::{data_dir, taskbar_backup},
    log, swipe,
    taskbar::{Taskbar, Trouble},
    thumbnails, toasts,
};

use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, WAIT_OBJECT_0, WPARAM},
        System::Threading::*,
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{Owned, Result, w},
};

/// How often it looks whether the dock still answers, for how long it waits then, and how
/// often in a row nothing may come.
const CHECK_MS: u32 = 5_000;
const PING_MS: u32 = 250;
const MISSES: u32 = 4;
/// How long the dock may take to end.
const CLOSE_MS: u32 = 1_000;
/// The dock's option for tests that kill it.
const NO_RESTART: &str = "--no-restart";
/// How a program ends that Windows ends at shutdown.
const ENDED_BY_WINDOWS: u32 = 0x4001_0004;

/// Why the dock ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum End {
    /// The user or Windows wanted it.
    Wanted,
    Died,
}

/// Does what the first word on the command line asks of the guard, and says whether that worked.
/// `None` if this is to be the dock.
pub fn run(args: &[String]) -> Option<bool> {
    let number = |i: usize| args.get(i).and_then(|arg| arg.parse::<isize>().ok());
    Some(match (args.first().map(String::as_str), number(1), number(2)) {
        (Some(RESTORE), ..) => restore().is_ok(),
        (Some(LAUNCH), Some(pid), Some(hwnd)) => guard::spawn(WATCH, pid as u32, hwnd, &args[3..])
            .inspect_err(|e| log!("guard: could not start: {e}"))
            .is_ok(),
        (Some(WATCH), Some(pid), Some(hwnd)) => {
            let revive = !args.iter().any(|arg| arg == NO_RESTART);
            let end = watch(pid as u32, HWND(hwnd as *mut _), revive)
                .inspect_err(|e| log!("guard: could not watch the dock: {e}"));
            let _ = restore();
            if revive && end == Ok(End::Died) {
                start_again(&args[3..]);
            }
            true
        }
        (Some(RENEW), Some(pid), Some(_)) => renew(pid as u32, &args[3..]),
        (Some(LAUNCH | WATCH | RENEW), ..) => false,
        _ => return None,
    })
}

/// Explorer may be starting at this very moment, so it keeps trying for a while.
fn restore() -> std::result::Result<(), Trouble> {
    toasts::give_back();
    thumbnails::give_back();
    let taskbar = Taskbar::new(Bars, taskbar_backup().map_err(Trouble::Backup)?);
    let mut result = taskbar.restore();
    for _ in 0..60 {
        let Err(Trouble::ShellMissing | Trouble::NotConfirmed) = result else { break };
        sleep(Duration::from_millis(500));
        result = taskbar.restore();
    }
    match &result {
        Ok(()) => log!("guard: taskbar restored"),
        Err(e) => log!("guard: taskbar not restored: {e}"),
    }
    swipe::give_back();
    result
}

/// Notes that the dock died just now. Returns whether that is not too often lately.
fn note_death() -> io::Result<bool> {
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let file = data_dir()?.join("failures");
    let text = fs::read_to_string(&file).unwrap_or_default();
    let mut deaths: Vec<_> = text.lines().filter_map(|line| line.parse().ok()).map(Duration::from_secs).collect();
    deaths.retain(|at| now.checked_sub(*at).is_some_and(|age| age <= WITHIN));
    deaths.push(now);
    fs::write(file, deaths.iter().map(|at| format!("{}\n", at.as_secs())).collect::<String>())?;
    Ok(may_restart(&deaths, now))
}

fn start_again(args: &[String]) {
    // If it cannot count, it might start the dock for ever.
    let again = note_death().unwrap_or_else(|e| {
        log!("guard: the failures cannot be counted: {e}");
        false
    });
    if again {
        match std::env::current_exe().and_then(|exe| guard::spawn_dock(&exe, args)) {
            Ok(_) => log!("guard: the dock died, starting it again"),
            Err(e) => log!("guard: the dock could not be started again: {e}"),
        }
        return;
    }
    log!("guard: the dock died too often, the taskbar stays");
    // This process has not read the settings yet.
    speak(data_dir().map(|dir| Config::load(&dir.join("config.json")).speech).unwrap_or_default());
    let text = say(
        w!(
            "Dock đã tự tắt nhiều lần liền nên taskbar của Windows được giữ lại.\n\nMở lại FluidTaskbar để thử. Lý do nằm trong FluidTaskbar.log."
        ),
        w!(
            "The dock closed by itself several times in a row, so the Windows taskbar stays.\n\nOpen FluidTaskbar to try again. The reason is in FluidTaskbar.log."
        ),
    );
    // SAFETY: Static texts and no owner. The guard of the next dock needs the keys while this
    // one still shows its message.
    unsafe {
        let _ = UnregisterHotKey(None, 1);
        MessageBoxW(None, text, w!("FluidTaskbar"), MB_ICONINFORMATION | MB_SETFOREGROUND);
    }
}

/// Returns when the dock has ended. One that hangs is ended if it is to be started again.
fn watch(pid: u32, dock: HWND, revive: bool) -> Result<End> {
    // SAFETY: The handles are owned until the end, and all outputs are valid.
    unsafe {
        let _ = SetPriorityClass(GetCurrentProcess(), IDLE_PRIORITY_CLASS);
        let rights = PROCESS_SYNCHRONIZE | PROCESS_TERMINATE | PROCESS_QUERY_LIMITED_INFORMATION;
        let process: Owned<HANDLE> = Owned::new(OpenProcess(rights, false, pid)?);
        let end_it = || {
            let _ = TerminateProcess(*process, 1);
            WaitForSingleObject(*process, CLOSE_MS);
        };
        let modifiers = MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT;
        if let Err(e) = RegisterHotKey(None, 1, modifiers, u32::from(b'R')) {
            log!("guard: Ctrl+Alt+Shift+R is taken by another program: {e}");
        }
        let _watching = guard::announce(pid)?;
        let mut misses = 0;
        loop {
            if MsgWaitForMultipleObjects(Some(&[*process]), false, CHECK_MS, QS_ALLINPUT) == WAIT_OBJECT_0 {
                let mut code = 0;
                GetExitCodeProcess(*process, &mut code)?;
                let wanted = matches!(code, 0 | ENDED_BY_WINDOWS);
                if !wanted {
                    log!("guard: the dock ended with {code:#x}");
                }
                return Ok(if wanted { End::Wanted } else { End::Died });
            }
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_HOTKEY {
                    log!("guard: Ctrl+Alt+Shift+R pressed, closing the dock");
                    let _ = PostMessageW(Some(dock), WM_CLOSE, WPARAM(0), LPARAM(0));
                    if WaitForSingleObject(*process, CLOSE_MS) != WAIT_OBJECT_0 {
                        end_it();
                    }
                    return Ok(End::Wanted);
                }
            }
            let how = SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT;
            let answers = SendMessageTimeoutW(dock, WM_NULL, WPARAM(0), LPARAM(0), how, PING_MS, None).0 != 0;
            misses = if answers { 0 } else { misses + 1 };
            if misses == MISSES {
                log!("guard: the dock stopped answering");
                let _ = restore();
                if revive {
                    end_it();
                    return Ok(End::Died);
                }
            }
        }
    }
}
