//! The apps pinned to the taskbar of Windows.

use std::{
    cmp::Reverse,
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};

use dock_core::apps::Pin;
use windows::{
    Win32::{
        Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_TargetParsingPath},
        System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RegGetValueW},
        UI::Shell::{
            PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName},
            SHCreateItemFromParsingName,
        },
    },
    core::{HSTRING, w},
};

use crate::programs::{display_name, name_of};

/// In the order they have there. The calling thread needs COM.
pub fn windows_pins() -> Vec<Pin> {
    let Some(roaming) = std::env::var_os("APPDATA") else { return Vec::new() };
    let dir = PathBuf::from(roaming).join("Microsoft\\Internet Explorer\\Quick Launch\\User Pinned\\TaskBar");
    let files = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|file| file.path());
    let mut files: Vec<_> =
        files.filter(|file| file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("lnk"))).collect();
    files.sort();
    let name = |file: &PathBuf| file.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let order = pin_order(favorites(), &files.iter().map(name).collect::<Vec<_>>());
    order.into_iter().filter_map(|i| pin(&files[i])).collect()
}

/// Whether something that is dropped on the dock is a thing to open again and again.
pub fn can_pin(file: &Path) -> bool {
    let kind = file.extension().unwrap_or_default().to_string_lossy().to_lowercase();
    matches!(&*kind, "lnk" | "exe" | "url" | "appref-ms") || file.is_dir()
}

/// What something dropped on the dock is there. A shortcut is kept in `folder` too, as it is
/// often thrown away once it is pinned. The calling thread needs COM.
/// shortcut: these copies stay when the app is unpinned; clean up if there are ever many.
pub fn pin_dropped(file: &Path, folder: &Path) -> Option<Pin> {
    let open = file.to_string_lossy().into_owned();
    if file.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("exe")) {
        return Some(Pin { name: name_of(None, &open), app_id: None, exe: Some(open.clone()), open, icon: None });
    }
    let known = pin(file)?;
    // Anything else is opened itself.
    if file.is_dir() || !can_pin(file) {
        return Some(Pin { exe: None, ..known });
    }
    let mut print = DefaultHasher::new();
    file.hash(&mut print);
    let copy = folder.join(format!("{:016x}", print.finish())).with_extension(file.extension()?);
    let kept = fs::create_dir_all(folder).and_then(|()| fs::copy(file, &copy));
    Some(if kept.is_ok() { Pin { open: copy.to_string_lossy().into_owned(), ..known } } else { known })
}

/// What a shortcut would be on the dock.
pub fn pin(file: &Path) -> Option<Pin> {
    let path = HSTRING::from(file);
    // SAFETY: Plain calls with a text that outlives them.
    let (about, item) = unsafe {
        let about: IPropertyStore = SHGetPropertyStoreFromParsingName(&path, None, GPS_DEFAULT).ok()?;
        (about, SHCreateItemFromParsingName(&path, None))
    };
    // SAFETY: A plain call.
    let text = |key| unsafe { about.GetValue(key) }.ok().map(|v| v.to_string()).filter(|text| !text.is_empty());
    Some(Pin {
        name: item.ok().as_ref().and_then(display_name).or(Some(file.file_stem()?.to_string_lossy().into_owned()))?,
        app_id: text(&PKEY_AppUserModel_ID),
        exe: text(&PKEY_Link_TargetParsingPath),
        open: file.to_string_lossy().into_owned(),
        icon: None,
    })
}

/// What Windows remembers about the order: a list of its own making, in which the file names
/// appear one after the other.
fn favorites() -> Vec<u8> {
    let (key, value) = (w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Taskband"), w!("Favorites"));
    let mut size = 0;
    // SAFETY: Asks for the size first, then fills a buffer of that size.
    unsafe {
        let _ = RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_BINARY, None, None, Some(&mut size));
        let mut data = vec![0; size as usize];
        let into = Some(data.as_mut_ptr().cast());
        let read = RegGetValueW(HKEY_CURRENT_USER, key, value, RRF_RT_REG_BINARY, None, into, Some(&mut size));
        data.truncate(if read.is_ok() { size as usize } else { 0 });
        data
    }
}

/// The places of `names` in the order they appear in `favorites`; what does not appear comes
/// last.
fn pin_order(mut favorites: Vec<u8>, names: &[String]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..names.len()).collect();
    let mut found = vec![usize::MAX; names.len()];
    // Long names first, and taken out, so that "Word.lnk" is not found in "My Word.lnk".
    order.sort_by_key(|i| Reverse(names[*i].len()));
    for i in &order {
        let name: Vec<u8> = names[*i].encode_utf16().flat_map(u16::to_le_bytes).collect();
        // Names may start at any byte.
        while let Some(at) = favorites.windows(name.len().max(1)).position(|part| part == name) {
            found[*i] = found[*i].min(at);
            favorites[at..at + name.len()].fill(0);
        }
    }
    order.sort_by_key(|i| (found[*i], *i));
    order
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    /// The order of `names` if Windows remembers `parts`: names and other bytes.
    fn order(names: &[&str], parts: &[(&[u8], &str)]) -> Vec<usize> {
        let wide = |s: &str| s.encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<u8>>();
        let data = parts.iter().flat_map(|(bytes, name)| [bytes.to_vec(), wide(name)].concat()).collect();
        pin_order(data, &names.iter().map(|name| name.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn names_are_found_at_odd_and_even_bytes() {
        let names = ["A.lnk", "Lost.lnk", "Đọc.lnk", "Z.lnk"];
        assert_eq!(order(&names, &[(&[1, 2, 3], "Z.lnk"), (&[0, 9], "Đọc.lnk"), (&[7], "A.lnk")]), [3, 2, 0, 1]);
        assert_eq!(order(&["b", "a"], &[]), [0, 1]);
    }

    #[test]
    fn a_dropped_shortcut_works_on_after_it_was_thrown_away() {
        // SAFETY: COM stays for the life of this test's thread.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap() };
        let dir = std::env::temp_dir().join(format!("dock-ghim-{}", std::process::id()));
        let (link, file, folder) = (dir.join("Trang nhà.url"), dir.join("a.txt"), dir.join("pins"));
        fs::create_dir_all(&dir).unwrap();
        fs::write(&link, "[InternetShortcut]\r\nURL=https://example.com/\r\n").unwrap();
        fs::write(&file, "x").unwrap();
        assert!(can_pin(&link) && can_pin(&dir) && !can_pin(&file));
        let pinned = pin_dropped(&link, &folder).unwrap();
        fs::remove_file(&link).unwrap();
        assert_eq!(pinned.name, "Trang nhà");
        assert!(Path::new(&pinned.open).starts_with(&folder) && Path::new(&pinned.open).exists());
        let pinned = pin_dropped(&file, &folder).unwrap();
        assert_eq!((pinned.exe, Path::new(&pinned.open)), (None, &*file));
        let pinned = pin_dropped(&dir, &folder).unwrap();
        assert_eq!((pinned.exe, Path::new(&pinned.open)), (None, &*dir));
        let cmd = r"C:\Windows\System32\cmd.exe";
        let pinned = pin_dropped(Path::new(cmd), &folder).unwrap();
        assert_eq!((pinned.exe.as_deref(), &*pinned.open), (Some(cmd), cmd));
        assert!(!pinned.name.is_empty() && pinned.name != "cmd.exe");
        for gone in [&file, &folder.join("x")] {
            let _ = fs::remove_file(gone);
        }
        fs::read_dir(&folder).unwrap().flatten().for_each(|file| fs::remove_file(file.path()).unwrap());
        fs::remove_dir(&folder).and_then(|()| fs::remove_dir(&dir)).unwrap();
    }

    #[test]
    fn a_name_inside_another_is_not_mistaken_for_it() {
        let parts: [(&[u8], &str); 3] = [(&[], "My Word.lnk"), (&[], "Mid.lnk"), (&[], "Word.lnk")];
        assert_eq!(order(&["Word.lnk", "My Word.lnk", "Mid.lnk"], &parts), [1, 2, 0]);
    }
}
