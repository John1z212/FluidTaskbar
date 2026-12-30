//! What the dock does to other programs. Nothing here waits for them.

use std::{
    mem::size_of,
    path::{Path, PathBuf},
};

use dock_core::WindowId;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, LPARAM, POINT, WAIT_OBJECT_0, WPARAM},
        Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
        System::{
            Com::{CLSCTX_ALL, CoCreateInstance},
            Threading::{GetExitCodeProcess, OpenProcess, PROCESS_TERMINATE, TerminateProcess, WaitForSingleObject},
        },
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{BOOL, Error, GUID, HRESULT, HSTRING, Owned, PCWSTR, Result, w},
};

use crate::{
    com::aside,
    log,
    recent::Task,
    swipe::outranks,
    window_list::{hwnd, owner_of},
};

/// Starts a program, a shortcut or an app. `done` hears on another thread whether it worked.
pub fn open(target: &str, done: impl FnOnce(bool) + Send + 'static) {
    let target = target.to_string();
    let_others_front();
    aside("open", move || {
        let (target, after) = started_by(&target);
        done(execute(None, target, after, None));
    });
}

/// The keyboard on the screen, as the button of the taskbar shows and hides it.
#[windows_core::interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
unsafe trait TouchKeyboard: windows_core::IUnknown {
    fn toggle(&self, window: HWND) -> HRESULT;
}

/// Shows the keyboard on the screen, or takes it away.
pub fn touch_keyboard() {
    /// `UIHostNoLaunch`, which is there while the program of the keyboard runs.
    const HOST: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);
    aside("touch keyboard", || {
        // SAFETY: A plain question to an object of Windows, by an interface as it declares it.
        let toggled = unsafe {
            CoCreateInstance::<_, TouchKeyboard>(&HOST, None, CLSCTX_ALL)
                .and_then(|keyboard| keyboard.toggle(GetDesktopWindow()).ok())
        };
        if toggled.is_err() {
            // Not running yet: it comes with its program.
            execute(None, r"C:\Program Files\Common Files\microsoft shared\ink\TabTip.exe", "", None);
        }
    });
}

/// Does what an app offers in its jump list. `done` hears on another thread whether it worked.
pub fn run_task(task: &Task, done: impl FnOnce(bool) + Send + 'static) {
    let Task { program, after, home, .. } = task.clone();
    let_others_front();
    aside("open", move || done(execute(None, &program, &after, Some(&home).filter(|home| !home.is_empty()))));
}

/// Opens files with a program, a shortcut to one, or an app of the Store. `done` hears on
/// another thread whether it worked.
pub fn open_with(target: &str, app_id: Option<&str>, files: Vec<PathBuf>, done: impl FnOnce(bool) + Send + 'static) {
    let (target, packaged) = (target.to_string(), app_id.filter(|id| id.contains('!')).map(HSTRING::from));
    let_others_front();
    aside("open", move || {
        done(match packaged {
            Some(id) => {
                give(&id, &files).inspect_err(|e| log!("open: the app did not take it: {:#x}", e.code().0)).is_ok()
            }
            None => {
                let (target, after) = started_by(&target);
                execute(None, target, format!("{after} {}", quoted(&files)).trim_start(), None)
            }
        });
    });
}

fn give(id: &HSTRING, files: &[PathBuf]) -> Result<()> {
    // SAFETY: Plain calls with texts that outlive them.
    unsafe {
        let apps: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
        for file in files {
            let item: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(&**file), None)?;
            let all: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item)?;
            apps.ActivateForFile(id, &all, w!("open"))?;
        }
    }
    Ok(())
}

/// Files as a program is told of them.
fn quoted(files: &[PathBuf]) -> String {
    let one = |file: &PathBuf| {
        let file = file.to_string_lossy();
        // A stroke at the end would take the mark after it along.
        format!("\"{file}{}\"", if file.ends_with('\\') { "\\" } else { "" })
    };
    files.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// A program and what it is told, in what was typed. Marks keep a path with spaces together.
pub(crate) fn command_in(text: &str) -> (&str, &str) {
    let text = text.trim();
    let split = match text.strip_prefix('"') {
        Some(text) => text.split_once('"').unwrap_or((text, "")),
        None => text.split_once(char::is_whitespace).unwrap_or((text, "")),
    };
    (split.0, split.1.trim_start())
}

/// What to start, and what it is told. Only a program between marks is told something.
fn started_by(open: &str) -> (&str, &str) {
    if open.starts_with('"') { command_in(open) } else { (open, "") }
}

/// Opens what was typed: a file, or a program and what it is told.
pub fn run(text: &str) {
    let text = text.trim().to_string();
    let_others_front();
    aside("open", move || {
        let whole = Path::new(&text).exists();
        let (target, after) = if whole { (&*text, "") } else { command_in(&text) };
        execute(None, target, after, None);
    });
}

/// Starts a program with every right. Windows asks the user about it.
pub fn open_as_admin(exe: &str) {
    let exe = exe.to_string();
    aside("open", move || _ = execute(Some(w!("runas")), &exe, "", None));
}

/// Opens the folder of a file, with the file chosen.
pub fn show_in_folder(file: &str) {
    let file = HSTRING::from(file);
    // SAFETY: The name of the file is freed once it was used.
    aside("folder", move || unsafe {
        let id = ILCreateFromPathW(&file);
        if !id.is_null() {
            let _ = SHOpenFolderAndSelectItems(id, None, 0);
            ILFree(Some(id));
        }
    });
}

/// The click on the dock lets it choose who comes to the front; it passes that on to whoever
/// opens something next.
pub fn let_others_front() {
    // SAFETY: A plain call.
    let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
}

/// Runs a program out of sight until it ends, at most `most` milliseconds, and returns what it
/// says then. With `admin` Windows asks the user first.
pub fn run_hidden(target: &str, after: &str, admin: bool, most: u32) -> Result<u32> {
    let program = begin(admin.then_some(w!("runas")), target, after, None, SW_HIDE)?;
    let mut said = 0;
    // SAFETY: The handle is held until the end of this.
    unsafe {
        if WaitForSingleObject(*program, most) != WAIT_OBJECT_0 {
            return Err(Error::empty());
        }
        GetExitCodeProcess(*program, &mut said)?;
    }
    Ok(said)
}

pub(crate) fn execute(verb: Option<PCWSTR>, target: &str, after: &str, home: Option<&String>) -> bool {
    begin(verb, target, after, home, SW_SHOWNORMAL)
        .inspect_err(|e| log!("open: Windows could not start it: {:#x}", e.code().0))
        .is_ok()
}

/// The program that was started, or nothing if one that runs already took over.
fn begin(
    verb: Option<PCWSTR>,
    target: &str,
    after: &str,
    home: Option<&String>,
    show: SHOW_WINDOW_CMD,
) -> Result<Owned<HANDLE>> {
    let (file, after) = (HSTRING::from(target), HSTRING::from(after));
    // Programs expect to start in their own folder; shortcuts know theirs.
    let is_program = target.to_lowercase().ends_with(".exe");
    let home = home.map(Path::new).or(Path::new(target).parent().filter(|_| is_program));
    let home = home.map(HSTRING::from).unwrap_or_default();
    let mut about = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_FLAG_NO_UI | SEE_MASK_NOASYNC | SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.unwrap_or(PCWSTR::null()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(after.as_ptr()),
        lpDirectory: if home.is_empty() { PCWSTR::null() } else { PCWSTR(home.as_ptr()) },
        nShow: show.0,
        ..Default::default()
    };
    // SAFETY: The texts outlive the call; the handle is for this program to close.
    unsafe {
        ShellExecuteExW(&mut about)?;
        Ok(Owned::new(about.hProcess))
    }
}

pub fn is_minimised(id: WindowId) -> bool {
    // SAFETY: Plain question.
    unsafe { IsIconic(hwnd(id)) }.as_bool()
}

/// Brings a window to the front, or the dialog it waits for.
pub fn switch_to(id: WindowId) {
    // SAFETY: A window that is gone only makes these fail.
    unsafe {
        if is_minimised(id) {
            show(id, SW_RESTORE, SC_RESTORE);
        }
        let popup = GetLastActivePopup(hwnd(id));
        let _ = SetForegroundWindow(if popup.is_invalid() { hwnd(id) } else { popup });
    }
}

pub fn minimize(id: WindowId) {
    show(id, SW_MINIMIZE, SC_MINIMIZE);
}

/// Windows refuses `how` for windows of programs with more rights, the Task Manager among them. What
/// their own menu does, `menu`, it lets through.
fn show(id: WindowId, how: SHOW_WINDOW_CMD, menu: u32) {
    // SAFETY: A window that is gone only makes both fail.
    unsafe {
        if !ShowWindowAsync(hwnd(id), how).as_bool() {
            let _ = PostMessageW(Some(hwnd(id)), WM_SYSCOMMAND, WPARAM(menu as usize), LPARAM(0));
        }
    }
}

/// Whether the dock may do everything with this window. With one of a program that has more rights it
/// can only have it minimised, brought back and closed, and Windows shows its own effect.
pub fn obeys(id: WindowId) -> bool {
    let pid = owner_of(id);
    pid == 0 || !outranks(pid) || outranks(std::process::id())
}

/// Whether Windows shows how this window is minimised and comes back.
pub fn animate(id: WindowId, on: bool) {
    let off = BOOL::from(!on);
    // SAFETY: `off` has the size given. Fails for windows of programs with more rights.
    let _ = unsafe {
        let (value, size) = ((&raw const off).cast(), size_of::<BOOL>() as u32);
        DwmSetWindowAttribute(hwnd(id), DWMWA_TRANSITIONS_FORCEDISABLED, value, size)
    };
}

/// Where the pointer is on the screen.
pub fn pointer() -> Option<(i32, i32)> {
    let mut at = POINT::default();
    // SAFETY: A valid point.
    unsafe { GetCursorPos(&mut at) }.ok().map(|()| (at.x, at.y))
}

pub fn is_maximised(id: WindowId) -> bool {
    // SAFETY: Plain question.
    unsafe { IsZoomed(hwnd(id)) }.as_bool()
}

/// Asks a window to close. It may ask the user first.
pub fn close(id: WindowId) {
    // SAFETY: Posting to a window that is gone only fails.
    unsafe {
        // The second is for windows of programs with more rights, as in `show`.
        let _ = PostMessageW(Some(hwnd(id)), WM_CLOSE, WPARAM(0), LPARAM(0))
            .or_else(|_| PostMessageW(Some(hwnd(id)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)));
    }
}

/// What the menu of a window offers now, as `SC_...`.
pub fn offers(id: WindowId) -> Vec<u32> {
    // SAFETY: Plain question.
    let style = unsafe { GetWindowLongPtrW(hwnd(id), GWL_STYLE) as u32 };
    let zoomed = is_maximised(id);
    let (has, plain) = (|what: WINDOW_STYLE| style & what.0 != 0, !zoomed && !is_minimised(id));
    let obeys = obeys(id);
    let all = [
        (SC_RESTORE, !plain),
        (SC_MOVE, plain && obeys),
        (SC_SIZE, plain && obeys && has(WS_THICKFRAME)),
        (SC_MINIMIZE, has(WS_MINIMIZEBOX) && !is_minimised(id)),
        (SC_MAXIMIZE, has(WS_MAXIMIZEBOX) && !zoomed && obeys),
        (SC_CLOSE, true),
    ];
    all.into_iter().filter(|(_, yes)| *yes).map(|(what, _)| what).collect()
}

/// Has a window do what was chosen in its menu. The arrows move it or change its size.
pub fn command(id: WindowId, what: u32) {
    // SAFETY: A window that is gone only makes these fail.
    unsafe {
        let _ = SetForegroundWindow(hwnd(id));
        let _ = PostMessageW(Some(hwnd(id)), WM_SYSCOMMAND, WPARAM(what as usize), LPARAM(0));
    }
}

/// Presses a button that an app has put under the picture of its window.
pub fn press_thumb(id: WindowId, button: u32) {
    let pressed = WPARAM((THBN_CLICKED << 16 | button & 0xFFFF) as usize);
    // SAFETY: Posting to a window that is gone only fails.
    let _ = unsafe { PostMessageW(Some(hwnd(id)), WM_COMMAND, pressed, LPARAM(0)) };
}

/// Ends the programs of these windows at once. What is not saved there is lost.
pub fn end(windows: &[WindowId]) {
    let mut pids: Vec<u32> = windows.iter().map(|id| owner_of(*id)).collect();
    pids.sort_unstable();
    pids.dedup();
    for pid in pids {
        // SAFETY: Closed when dropped.
        let result = unsafe {
            OpenProcess(PROCESS_TERMINATE, false, pid).and_then(|process| TerminateProcess(*Owned::new(process), 1))
        };
        if let Err(e) = result {
            log!("end: Windows did not let it: {:#x}", e.code().0);
        }
    }
}

/// Keys sent by the dock carry this, so that it does not hear itself.
pub const OWN_KEY: usize = 0x0D0C_4B0D;

/// Presses the Windows key, with another one if there is one.
pub fn press_windows(with: Option<VIRTUAL_KEY>) {
    let keys: Vec<_> = [VK_LWIN].into_iter().chain(with).collect();
    let down = keys.iter().map(|key| input(*key, true));
    send(&down.chain(keys.iter().rev().map(|key| input(*key, false))).collect::<Vec<_>>());
}

pub(crate) fn send(keys: &[INPUT]) {
    // SAFETY: Well-formed key presses.
    unsafe { SendInput(keys, size_of::<INPUT>() as i32) };
}

pub(crate) fn input(key: VIRTUAL_KEY, down: bool) -> INPUT {
    let flags = if down { KEYBD_EVENT_FLAGS(0) } else { KEYEVENTF_KEYUP };
    let ki = KEYBDINPUT { wVk: key, dwFlags: flags, dwExtraInfo: OWN_KEY, ..Default::default() };
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki } }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hidden_program_tells_how_it_ended() {
        let cmd = r"C:\Windows\System32\cmd.exe";
        assert_eq!(run_hidden(cmd, "/c exit 3", false, 20_000).unwrap(), 3);
        assert!(run_hidden(r"C:\no\such.exe", "", false, 20_000).is_err());
    }

    #[test]
    fn what_was_typed_is_a_program_and_what_it_is_told() {
        for (text, both) in [
            ("cmd", ("cmd", "")),
            (r"notepad  D:\a b.txt", ("notepad", r"D:\a b.txt")),
            (r#""C:\a b\c.exe" -x "y z""#, (r"C:\a b\c.exe", r#"-x "y z""#)),
            (r#""C:\a b\c.exe"#, (r"C:\a b\c.exe", "")),
        ] {
            assert_eq!(command_in(text), both, "{text}");
        }
    }

    #[test]
    fn names_with_spaces_stay_whole() {
        assert_eq!(quoted(&[r"C:\a b.txt".into(), r"D:\".into()]), r#""C:\a b.txt" "D:\\""#);
    }
}
