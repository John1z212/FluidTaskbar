//! Small icons of programs that showed them before the dock came and do not show them again
//! when asked. Windows writes down whose icons it has seen, and answers where one of them is
//! now: what it answers for is really there.

use std::{
    collections::HashMap,
    ffi::c_void,
    mem::size_of,
    path::{Path, PathBuf},
    ptr::null_mut,
};

use dock_core::tray::{Entry, Key};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::{
            Com::{CLSIDFromString, CoTaskMemFree},
            Registry::*,
        },
        UI::{
            Shell::{KF_FLAG_DEFAULT, NOTIFYICONIDENTIFIER, SHGetKnownFolderPath, Shell_NotifyIconGetRect},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, GUID, HSTRING, PCWSTR, w},
};

use crate::{
    gpu::Pixels,
    icons::from_handle,
    in_use::keys,
    programs::{name_of, program},
    window_list::process_of,
};

const STORE: &str = "Control Panel\\NotifyIconSettings";
/// No picture and no text there is larger.
const MOST: u32 = 512 * 1024;

/// Such an icon. Its program does not hear of clicks, for nobody knows what it listens for.
#[derive(Clone, Debug)]
pub struct Stray {
    pub entry: Entry,
    pub exe: String,
    /// What opens the app.
    pub target: String,
    pub name: String,
    /// As Windows last saw it.
    pub picture: Option<Pixels>,
}

impl Stray {
    /// Whether its program still has the window it came from.
    pub fn is_there(&self) -> bool {
        // SAFETY: Plain question.
        unsafe { IsWindow(Some(self.window())) }.as_bool()
    }

    fn window(&self) -> HWND {
        HWND(self.entry.window as usize as *mut c_void)
    }

    /// Asks its program once more to show it, right where it belongs: what is told to all
    /// windows does not reach those that are never to be seen.
    pub fn ask(&self) {
        // SAFETY: Tells a window a plain message, and does not wait for it.
        let _ = unsafe {
            SendNotifyMessageW(self.window(), RegisterWindowMessageW(w!("TaskbarCreated")), WPARAM(0), LPARAM(0))
        };
    }
}

/// What Windows wrote down about an icon.
struct Written {
    path: String,
    exe: String,
    id: u32,
    guid: Option<GUID>,
}

pub(crate) fn value(path: &str, name: PCWSTR, kind: REG_ROUTINE_FLAGS) -> Option<Vec<u8>> {
    let (path, mut size) = (HSTRING::from(path), 0);
    // SAFETY: Asks for the size first, and then gives as much.
    unsafe {
        RegGetValueW(HKEY_CURRENT_USER, &path, name, kind, None, None, Some(&mut size)).ok().ok()?;
        let mut bytes = vec![0u8; Some(size).filter(|size| (1..=MOST).contains(size))? as usize];
        let into = Some(bytes.as_mut_ptr().cast());
        RegGetValueW(HKEY_CURRENT_USER, &path, name, kind, None, into, Some(&mut size)).ok().ok()?;
        bytes.truncate(size as usize);
        Some(bytes)
    }
}

pub(crate) fn words(path: &str, name: PCWSTR) -> Option<String> {
    let bytes = value(path, name, RRF_RT_REG_SZ)?;
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|two| u16::from_le_bytes(*two)).collect();
    let text = String::from_utf16_lossy(&units);
    Some(text.trim_end_matches('\0').trim().to_owned()).filter(|text| !text.is_empty())
}

fn guid(text: &str) -> Option<GUID> {
    // SAFETY: A plain call with a text that outlives it.
    unsafe { CLSIDFromString(&HSTRING::from(text)) }.ok()
}

/// Paths may begin with the number of a folder that Windows knows.
fn whole(path: &str) -> Option<String> {
    let Some((folder, rest)) = path.strip_prefix('{').and_then(|rest| rest.split_once('}')) else {
        return Some(path.into());
    };
    // SAFETY: The path is ours to free.
    let folder = unsafe {
        let found = SHGetKnownFolderPath(&guid(&format!("{{{folder}}}"))?, KF_FLAG_DEFAULT, None).ok()?;
        let folder = found.to_string();
        CoTaskMemFree(Some(found.0.cast()));
        folder.ok()?
    };
    let whole: PathBuf = Path::new(&folder).join(rest.trim_start_matches('\\'));
    whole.to_str().map(str::to_owned)
}

fn written() -> Vec<Written> {
    let read = |name: String| {
        let path = format!("{STORE}\\{name}");
        let exe = whole(&words(&path, w!("ExecutablePath"))?)?;
        let id = value(&path, w!("UID"), RRF_RT_REG_DWORD).and_then(|bytes| bytes.try_into().ok());
        let guid = words(&path, w!("IconGuid")).and_then(|text| guid(&text));
        Some(Written { exe, id: id.map_or(0, u32::from_le_bytes), guid, path })
    };
    keys(HKEY_CURRENT_USER, STORE).into_iter().filter_map(read).collect()
}

/// All windows, also those that are never to be seen, by the program they belong to.
fn windows() -> HashMap<String, Vec<HWND>> {
    extern "system" fn each(window: HWND, all: LPARAM) -> BOOL {
        // SAFETY: Points to the list below for as long as this is called.
        unsafe { &mut *(all.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let (mut all, mut last) = (Vec::<HWND>::new(), None);
    // SAFETY: `each` gets the list it takes; the rest are plain lookups.
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&raw mut all as isize));
        while let Ok(next) = FindWindowExW(Some(HWND_MESSAGE), last, PCWSTR::null(), PCWSTR::null()) {
            // One that goes meanwhile must not begin it anew.
            if all.len() > 20_000 {
                break;
            }
            all.push(next);
            last = Some(next);
        }
    }
    let (mut exes, mut found) = (HashMap::new(), HashMap::<_, Vec<_>>::new());
    for window in all {
        let pid = process_of(window.0 as isize);
        let exe: &String = exes.entry(pid).or_insert_with(|| program(pid).exe.to_lowercase());
        if !exe.is_empty() {
            found.entry(exe.clone()).or_default().push(window);
        }
    }
    found
}

/// Whether Windows shows this icon now, on the bar or behind its arrow.
fn shows(window: HWND, id: u32, guid: Option<GUID>) -> bool {
    let icon = NOTIFYICONIDENTIFIER {
        cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
        hWnd: if guid.is_some() { HWND(null_mut()) } else { window },
        uID: id,
        guidItem: guid.unwrap_or_default(),
    };
    // SAFETY: The structure carries its size.
    unsafe { Shell_NotifyIconGetRect(&icon) }.is_ok()
}

fn picture(bytes: &[u8]) -> Option<Pixels> {
    // SAFETY: Windows checks what it is given; the icon is freed here.
    unsafe {
        let icon = CreateIconFromResourceEx(bytes, true, 0x0003_0000, 0, 0, LR_DEFAULTCOLOR).ok()?;
        let pixels = from_handle(icon.0 as usize as u32);
        let _ = DestroyIcon(icon);
        pixels
    }
}

/// As it comes in the messages of programs.
fn bytes(guid: GUID) -> [u8; 16] {
    let ([a, b, c, d], [e, f], [g, h]) = (guid.data1.to_le_bytes(), guid.data2.to_le_bytes(), guid.data3.to_le_bytes());
    let [i, j, k, l, m, n, o, p] = guid.data4;
    [a, b, c, d, e, f, g, h, i, j, k, l, m, n, o, p]
}

/// All icons that Windows shows and `known` lacks. Asks Windows some hundred things: not for
/// a thread that anybody waits for.
pub fn strays(known: &[Key]) -> Vec<Stray> {
    let (windows, mut found) = (windows(), Vec::<Stray>::new());
    for icon in written() {
        let exe = icon.exe.to_lowercase();
        // Explorer's own are widgets of the dock.
        if exe.ends_with("\\explorer.exe") {
            continue;
        }
        let Some(window) = windows.get(&exe).and_then(|all| {
            let all = if icon.guid.is_some() { &all[..1] } else { &all[..] };
            all.iter().find(|window| shows(**window, icon.id, icon.guid))
        }) else {
            continue;
        };
        let number = window.0 as usize as u32;
        let key = icon.guid.map_or(Key::Own { window: number, id: icon.id }, |guid| Key::Guid(bytes(guid)));
        if known.contains(&key) || found.iter().any(|stray| stray.entry.key == key) {
            continue;
        }
        let entry = Entry {
            key,
            window: number,
            id: icon.id,
            callback: 0,
            icon: 0,
            tip: words(&icon.path, w!("InitialTooltip")).unwrap_or_default(),
            hidden: false,
            version: 0,
        };
        let seen = value(&icon.path, w!("IconSnapshot"), RRF_RT_REG_BINARY);
        let app_id = program(process_of(number as isize)).app_id;
        let name = name_of(app_id.as_deref(), &icon.exe);
        let packaged = app_id.filter(|id| id.contains('!')).map(|id| format!("shell:AppsFolder\\{id}"));
        let target = packaged.unwrap_or_else(|| icon.exe.clone());
        found.push(Stray { entry, exe: icon.exe, target, name, picture: seen.and_then(|bytes| picture(&bytes)) });
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_may_begin_with_a_folder_that_windows_knows() {
        assert_eq!(whole("C:\\Có dấu\\a.exe").as_deref(), Some("C:\\Có dấu\\a.exe"));
        let system = whole("{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\a.exe").unwrap().to_lowercase();
        assert!(system.ends_with("\\system32\\a.exe"), "{system}");
        assert_eq!((whole("{no number}\\a.exe"), whole("{unfinished")), (None, Some("{unfinished".into())));
    }

    #[test]
    fn a_number_is_the_same_as_in_the_messages_of_programs() {
        let number = GUID::from_u128(0x7820ae73_23e3_4229_82c1_e41cb67d5b9c);
        assert_eq!(bytes(number)[..9], [0x73, 0xae, 0x20, 0x78, 0xe3, 0x23, 0x29, 0x42, 0x82]);
    }

    /// Counts, and nothing else: whose icons they are is nobody's business.
    #[test]
    #[ignore = "listens to the small icons of this computer for three seconds"]
    fn how_many_stay_away() {
        let watch = crate::tray::TrayWatch::new(|_| {}, |_, _| {}).unwrap();
        std::thread::sleep(std::time::Duration::from_secs(3));
        let known = watch.keys();
        let began = std::time::Instant::now();
        let found = strays(&known);
        let pictures = found.iter().filter(|stray| stray.picture.is_some()).count();
        println!("{} told, {} strays, {pictures} pictures, {:?}", known.len(), found.len(), began.elapsed());
        println!("{} without asking anybody", strays(&[]).len());
        found.iter().for_each(Stray::ask);
        std::thread::sleep(std::time::Duration::from_secs(3));
        println!("{} still are", strays(&watch.keys()).len());
    }
}
