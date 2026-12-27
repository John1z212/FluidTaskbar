//! The files the user opened last, those of one app or all, and what an app offers to do.

use std::{
    cmp::Reverse,
    env::var_os,
    fs,
    path::{Path, PathBuf},
};

use windows::{
    Win32::{
        Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_Link_Arguments, PKEY_Title},
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, IPersistStream},
        UI::Shell::{
            ADLT_RECENT, ApplicationDocumentLists, Common::IObjectArray, FOLDERID_ProgramFilesX64,
            FOLDERID_ProgramFilesX86, FOLDERID_System, FOLDERID_Windows, IApplicationDocumentLists, IShellItem,
            IShellLinkW, KF_FLAG_DEFAULT, PropertiesSystem::IPropertyStore, SHCreateMemStream, SHGetKnownFolderPath,
            SHLoadIndirectString, SIGDN_FILESYSPATH, ShellLink,
        },
    },
    core::{HSTRING, Interface, Result},
};

use crate::{
    com::aside,
    programs::{display_name, take},
};

/// A name and what opens it.
pub type RecentFile = (String, PathBuf);

/// Something an app offers in its jump list, such as a window that keeps no history.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Task {
    /// The heading it stands under, if it is not one of the usual tasks.
    pub group: String,
    pub name: String,
    pub program: String,
    pub after: String,
    pub home: String,
}

/// What the jump list of an app shows.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct JumpList {
    /// The latest first.
    pub files: Vec<RecentFile>,
    pub tasks: Vec<Task>,
}

/// The jump list of an app, with at most `most` files. `done` hears on another thread.
pub fn jump_list(
    app_id: Option<String>,
    exe: Option<String>,
    most: usize,
    done: impl FnOnce(JumpList) + Send + 'static,
) {
    aside("recent", move || {
        // Apps without an id are known by their program.
        let names: Vec<_> = app_id.into_iter().chain(exe.iter().map(|exe| name_of(exe))).chain(exe.clone()).collect();
        let files = names.iter().map(|name| list(name, most).unwrap_or_default()).find(|files| !files.is_empty());
        let kept = |name: &String| {
            let dir = PathBuf::from(var_os("APPDATA")?).join(r"Microsoft\Windows\Recent\CustomDestinations");
            fs::read(dir.join(format!("{:x}.customDestinations-ms", number_of(name)))).ok()
        };
        let tasks = names.iter().find_map(kept).and_then(|bytes| tasks(&bytes));
        done(JumpList { files: files.unwrap_or_default(), tasks: tasks.unwrap_or_default() });
    });
}

/// The class of a shortcut, as it stands before each one in a file.
const LINK: [u8; 16] = [1, 0x14, 2, 0, 0, 0, 0, 0, 0xC0, 0, 0, 0, 0, 0, 0, 0x46];

/// The number that Windows gives to the lists of an app.
fn number_of(app: &str) -> u64 {
    let bytes = app.to_uppercase().encode_utf16().flat_map(u16::to_le_bytes).collect::<Vec<_>>();
    bytes.iter().fold(u64::MAX, |sum, byte| {
        (0..8).fold(sum ^ u64::from(*byte), |sum, _| sum >> 1 ^ if sum & 1 == 1 { 0x92C6_4265_D321_39A4 } else { 0 })
    })
}

/// Reads the list an app has put together: groups with a heading, those that Windows fills, and
/// the tasks, all made of shortcuts one after the other. Not documented, but the same since
/// Windows 7. What cannot be read ends the list.
fn tasks(bytes: &[u8]) -> Option<Vec<Task>> {
    const END: u32 = 0xBABF_FBAB;
    // SAFETY: Windows copies the bytes.
    let stream = unsafe { SHCreateMemStream(Some(bytes)) }?;
    let read = |to: &mut [u8]| {
        let mut len = 0;
        // SAFETY: The place is as long as it says.
        let _ = unsafe { stream.Read(to.as_mut_ptr().cast(), to.len() as u32, Some(&mut len)) };
        (len as usize == to.len()).then_some(())
    };
    let number = || {
        let mut number = [0; 4];
        read(&mut number).map(|()| u32::from_le_bytes(number))
    };
    let (mut found, _) = (Vec::new(), number()?);
    let (groups, _) = (number()?, number()?);
    let mut all = || {
        for _ in 0..groups {
            let mut group = String::new();
            match number()? {
                0 => {
                    let mut len = [0; 2];
                    read(&mut len)?;
                    let mut name = vec![0; 2 * usize::from(u16::from_le_bytes(len))];
                    read(&mut name)?;
                    let units: Vec<u16> =
                        name.as_chunks::<2>().0.iter().map(|unit| u16::from_le_bytes(*unit)).collect();
                    group = String::from_utf16_lossy(&units);
                }
                // Windows fills it with the files that come before these.
                1 => {
                    number()?;
                    (number()? == END).then_some(())?;
                    continue;
                }
                _ => {}
            }
            for _ in 0..number()? {
                let mut kind = [0; 16];
                read(&mut kind)?;
                (kind == LINK).then_some(())?;
                // SAFETY: Plain COM calls; the stream goes on after the shortcut.
                let link: IShellLinkW = unsafe { CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER) }.ok()?;
                // SAFETY: As above.
                unsafe { link.cast::<IPersistStream>().ok()?.Load(&stream) }.ok()?;
                found.extend(
                    task(&link)
                        .ok()
                        .filter(|task| !task.name.is_empty())
                        .map(|task| Task { group: group.clone(), ..task }),
                );
            }
            (number()? == END).then_some(())?;
        }
        Some(())
    };
    all();
    Some(found)
}

fn task(link: &IShellLinkW) -> Result<Task> {
    let mut path = [0; 1024];
    // SAFETY: Plain COM calls with a place that carries its size.
    unsafe {
        let about: IPropertyStore = link.cast()?;
        let says = |what| about.GetValue(what).map(|value| value.to_string()).unwrap_or_default();
        let mut name = says(&PKEY_Title);
        if name.starts_with('@') {
            SHLoadIndirectString(&HSTRING::from(&name), &mut path, None)?;
            name = until_zero(&path);
        }
        link.GetPath(&mut path, std::ptr::null_mut(), 0)?;
        let program = until_zero(&path);
        // An app of the Store has a name instead of a path.
        let app = Some(says(&PKEY_AppUserModel_ID)).filter(|app| program.is_empty() && !app.is_empty());
        let program = app.map_or(program, |app| format!("shell:AppsFolder\\{app}"));
        let _ = link.GetWorkingDirectory(&mut path);
        Ok(Task { group: String::new(), name, program, after: says(&PKEY_Link_Arguments), home: until_zero(&path) })
    }
}

fn until_zero(text: &[u16]) -> String {
    String::from_utf16_lossy(text.split(|unit| *unit == 0).next().unwrap_or_default())
}

fn list(app: &str, most: usize) -> Result<Vec<RecentFile>> {
    // SAFETY: Plain COM calls; the paths are ours to free.
    unsafe {
        let lists: IApplicationDocumentLists = CoCreateInstance(&ApplicationDocumentLists, None, CLSCTX_INPROC_SERVER)?;
        lists.SetAppID(&HSTRING::from(app))?;
        // More than are shown, as some may be gone or no files.
        let items: IObjectArray = lists.GetList(ADLT_RECENT, 3 * most as u32)?;
        let file = |i| {
            let item: IShellItem = items.GetAt(i).ok()?;
            let path = item.GetDisplayName(SIGDN_FILESYSPATH).ok().map(|path| take(path))?;
            // Asking for a file on another machine could take seconds.
            let there = path.starts_with("\\\\") || Path::new(&path).exists();
            there.then(|| (display_name(&item).unwrap_or_else(|| path.clone()), path.into()))
        };
        Ok((0..items.GetCount()?).filter_map(file).take(most).collect())
    }
}

/// What Windows calls a program that has no id: its path, with well known folders by number.
fn name_of(exe: &str) -> String {
    let folders = [FOLDERID_System, FOLDERID_Windows, FOLDERID_ProgramFilesX86, FOLDERID_ProgramFilesX64];
    let inside = |id| {
        // SAFETY: The path is ours to free.
        let folder = unsafe { take(SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None).ok()?) };
        let (start, rest) = exe.split_at_checked(folder.len())?;
        (start.eq_ignore_ascii_case(&folder) && rest.starts_with('\\')).then(|| format!("{{{id:?}}}{rest}"))
    };
    folders.into_iter().find_map(inside).unwrap_or_else(|| exe.into())
}

/// The files the user opened last with any app, the latest first.
pub fn recent_items(most: usize) -> Vec<RecentFile> {
    let Some(roaming) = var_os("APPDATA") else { return Vec::new() };
    let links = shortcuts(&Path::new(&roaming).join("Microsoft\\Windows\\Recent"), 0);
    let mut links: Vec<_> = links.into_iter().filter_map(|l| Some((l.metadata().ok()?.modified().ok()?, l))).collect();
    links.sort_by_key(|(at, _)| Reverse(*at));
    let named = |(_, link): (_, PathBuf)| Some((link.file_stem()?.to_string_lossy().into_owned(), link));
    // Folders have no ending; the list is for files.
    let is_file = |(name, _): &RecentFile| Path::new(name).extension().is_some_and(|end| end.len() <= 5);
    links.into_iter().filter_map(named).filter(is_file).take(most).collect()
}

/// Every shortcut in a folder and those so many levels `deeper`.
pub(crate) fn shortcuts(dir: &Path, deeper: u32) -> Vec<PathBuf> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|end| end.eq_ignore_ascii_case("lnk")) {
            found.push(path);
        } else if deeper > 0 && entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            found.extend(shortcuts(&path, deeper - 1));
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use windows::{
        Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, STREAM_SEEK_CUR, STREAM_SEEK_SET},
        core::w,
    };

    use super::*;

    #[test]
    fn a_program_without_an_id_is_named_by_its_folder() {
        for (exe, name) in [
            (r"C:\Windows\explorer.exe", r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\explorer.exe"),
            (r"C:\WINDOWS\system32\mspaint.exe", r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\mspaint.exe"),
            (r"D:\x\a.exe", r"D:\x\a.exe"),
            ("ế", "ế"),
        ] {
            assert_eq!(name_of(exe), name);
        }
    }

    #[test]
    fn an_unknown_app_has_no_files() {
        let (send, got) = std::sync::mpsc::channel();
        jump_list(Some("No.Such.App".into()), None, 6, move |list| drop(send.send(list)));
        assert_eq!(got.recv().unwrap(), JumpList::default());
    }

    #[test]
    fn the_lists_of_an_app_have_the_number_windows_gives_them() {
        assert_eq!(number_of("Microsoft.Windows.Explorer"), 0xf01b_4d95_cf55_d32a);
    }

    #[test]
    fn what_an_app_offers_is_read_from_its_jump_list() {
        // SAFETY: Plain COM calls on a thread of this test.
        let link = |name: &str| unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
            let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(w!(r"C:\Windows\notepad.exe")).unwrap();
            link.SetArguments(w!("/new")).unwrap();
            link.SetWorkingDirectory(w!(r"C:\Windows")).unwrap();
            let about: IPropertyStore = link.cast().unwrap();
            about.SetValue(&PKEY_Title, &name.into()).unwrap();
            about.Commit().unwrap();
            let stream = SHCreateMemStream(None).unwrap();
            link.cast::<IPersistStream>().unwrap().Save(&stream, true).unwrap();
            let mut len = 0;
            stream.Seek(0, STREAM_SEEK_CUR, Some(&mut len)).unwrap();
            stream.Seek(0, STREAM_SEEK_SET, None).unwrap();
            let mut bytes = vec![0; len as usize];
            stream.Read(bytes.as_mut_ptr().cast(), len as u32, None).ok().unwrap();
            [LINK.to_vec(), bytes].concat()
        };
        let numbers = |all: &[u32]| all.iter().flat_map(|n| n.to_le_bytes()).collect::<Vec<_>>();
        let end = 0xBABF_FBAB;
        let name: Vec<u8> = "Gần".encode_utf16().flat_map(u16::to_le_bytes).collect();
        let list = [
            numbers(&[2, 3, 0, 1, 2, end, 0]),
            vec![3, 0],
            name,
            numbers(&[1]),
            link("Một"),
            numbers(&[end, 2, 2]),
            link("Hai"),
            // A line between two tasks.
            link(""),
            numbers(&[end]),
        ]
        .concat();
        let found = tasks(&list).unwrap();
        let said: Vec<_> = found.iter().map(|task| (&*task.group, &*task.name)).collect();
        assert_eq!(said, [("Gần", "Một"), ("", "Hai")]);
        let Task { program, after, home, .. } = &found[0];
        assert_eq!((&*program.to_lowercase(), &**after), (r"c:\windows\notepad.exe", "/new"));
        assert!(home.eq_ignore_ascii_case(r"C:\Windows"));
        // Half of a list gives what can be read of it.
        assert_eq!(tasks(&list[..list.len() / 2]).unwrap().len(), 1);
        assert_eq!(tasks(b"what is this"), Some(Vec::new()));
    }

    #[test]
    fn recent_items_are_files_and_not_too_many() {
        assert!(recent_items(5).len() <= 5);
        assert!(recent_items(50).iter().all(|(name, link)| name.contains('.') && link.exists()));
    }
}
