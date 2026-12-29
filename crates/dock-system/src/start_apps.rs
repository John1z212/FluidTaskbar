//! What the Start of Windows knows: every app, what is pinned there, which apps are new.

use std::{
    env::{temp_dir, var_os},
    fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::Command,
    thread,
    time::{Duration, SystemTime},
};

use dock_core::start::StartApp;
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, PROPERTYKEY},
        System::{Com::CoTaskMemFree, Threading::CREATE_NO_WINDOW},
        UI::Shell::*,
    },
    core::{GUID, Interface, Result},
};

use crate::{
    com::with_com,
    icons::place_of,
    programs::{display_name, take},
    recent::shortcuts,
};

/// System.Link.TargetParsingPath
const TARGET: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xb9b4b3fc_2b51_4a42_b5d8_324146afcf25), pid: 2 };
/// After every so many apps, so that reading them all is no peak.
const PAUSE: Duration = Duration::from_millis(30);
const AT_ONCE: usize = 16;

/// Every entry of the list of apps, by name. Takes a while: not for the main thread.
pub fn start_apps() -> Vec<StartApp> {
    with_com(|| read().unwrap_or_default())
}

fn read() -> Result<Vec<StartApp>> {
    let mut apps = Vec::new();
    // SAFETY: Plain COM calls with valid outputs; the texts are ours to free.
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let (mut items, mut got) = ([const { None }; AT_ONCE], 0);
            // Ends with S_FALSE, which is no error, and with fewer items.
            let _ = list.Next(&mut items, Some(&mut got));
            apps.extend(items.iter().flatten().filter_map(|item| {
                let id = item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING).ok().map(|id| take(id))?;
                let target = item.cast::<IShellItem2>().and_then(|item| item.GetString(&TARGET)).ok();
                let target = target.map(|target| take(target));
                Some(StartApp { place: place_of(item), ..StartApp::new(&id, &display_name(item)?, target.as_deref()) })
            }));
            if (got as usize) < AT_ONCE {
                return Ok(apps);
            }
            thread::sleep(PAUSE);
        }
    }
}

/// Tells a window with `message` whenever apps come or go, until dropped.
pub struct AppsWatch(u32);

impl Drop for AppsWatch {
    fn drop(&mut self) {
        // SAFETY: Ends what `watch_apps` began.
        let _ = unsafe { SHChangeNotifyDeregister(self.0) };
    }
}

pub fn watch_apps(window: HWND, message: u32) -> AppsWatch {
    let events =
        SHCNE_CREATE | SHCNE_DELETE | SHCNE_MKDIR | SHCNE_RMDIR | SHCNE_RENAMEITEM | SHCNE_UPDATEDIR | SHCNE_UPDATEITEM;
    // SAFETY: The names of the folders are freed once Windows has read them.
    unsafe {
        let folders = [FOLDERID_AppsFolder, FOLDERID_Programs, FOLDERID_CommonPrograms];
        let ids = folders.iter().filter_map(|id| SHGetKnownFolderIDList(id, KF_FLAG_DEFAULT.0 as u32, None).ok());
        let all: Vec<_> = ids.map(|id| SHChangeNotifyEntry { pidl: id, fRecursive: true.into() }).collect();
        let how = SHCNRF_ShellLevel | SHCNRF_NewDelivery;
        let watch = SHChangeNotifyRegister(window, how, events.0 as i32, message, all.len() as i32, all.as_ptr());
        all.iter().for_each(|entry| CoTaskMemFree(Some(entry.pidl.cast_const().cast())));
        AppsWatch(watch)
    }
}

/// Has to be called for every such message, so that Windows lets go of what it holds.
pub fn heard_change(wparam: usize, lparam: isize) {
    // SAFETY: Both values are those of the message.
    unsafe {
        let lock = SHChangeNotification_Lock(HANDLE(wparam as *mut _), lparam as u32, None, None);
        let _ = SHChangeNotification_Unlock(HANDLE(lock.0));
    }
}

/// What is pinned to the Start of Windows, as JSON. Only PowerShell tells, in about two seconds,
/// so it is asked once.
pub fn windows_start_layout() -> io::Result<String> {
    let file = temp_dir().join(format!("dock-start-{}.json", std::process::id()));
    let system = PathBuf::from(var_os("SystemRoot").unwrap_or_default());
    let done = Command::new(system.join("System32\\WindowsPowerShell\\v1.0\\powershell.exe"))
        .args(["-NoProfile", "-NonInteractive", "-Command", "Export-StartLayout -Path $env:DOCK_START_FILE"])
        .env("DOCK_START_FILE", &file)
        .creation_flags(CREATE_NO_WINDOW.0)
        .status()?;
    let read = fs::read_to_string(&file);
    let _ = fs::remove_file(&file);
    if done.success() { read } else { Err(io::Error::other(format!("Export-StartLayout: {done}"))) }
}

/// The names of the apps that came in the last days, the latest first.
pub fn new_apps(within: Duration) -> Vec<String> {
    let roots = ["APPDATA", "ProgramData"].into_iter().filter_map(var_os);
    let links = roots.flat_map(|root| shortcuts(&Path::new(&root).join("Microsoft\\Windows\\Start Menu\\Programs"), 3));
    let mut found: Vec<_> = links
        .filter_map(|link| {
            let since = SystemTime::now().duration_since(link.metadata().ok()?.created().ok()?).ok()?;
            (since < within).then_some((since, link.file_stem()?.to_string_lossy().into_owned()))
        })
        .collect();
    found.sort();
    found.into_iter().map(|(_, name)| name).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_always_has_apps_with_names() {
        let apps = start_apps();
        assert!(apps.len() > 20, "{}", apps.len());
        assert!(apps.iter().all(|app| !app.name.is_empty() && app.open.len() > "shell:AppsFolder\\".len()));
        assert!(apps.iter().any(|app| app.is_app));
        assert!(apps.iter().all(|app| app.place.ends_with(&[0, 0])));
    }

    #[test]
    #[ignore = "shows what is installed here"]
    fn show_apps() {
        for app in start_apps() {
            println!("APP|{}|{}|{}|{}", app.name, app.open, app.is_app, app.file.unwrap_or_default());
        }
    }
}
