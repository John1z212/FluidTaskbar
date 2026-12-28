//! Asks Everything, the program that knows the names of all files, if it runs, and gets it for
//! those who want it.

use std::{
    cell::RefCell,
    env, fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

use dock_core::{
    file::replace,
    find::{plain, rank},
    hidden::Hidden,
};
use windows::{
    Win32::{
        Foundation::{ERROR_CANCELLED, HINSTANCE, HWND, LPARAM, LRESULT, WAIT_OBJECT_0, WPARAM},
        System::{
            DataExchange::COPYDATASTRUCT,
            LibraryLoader::GetModuleHandleW,
            Threading::{OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject},
        },
        UI::WindowsAndMessaging::*,
    },
    core::{HRESULT, Owned, w},
};

use crate::{
    actions::{execute, run_hidden},
    log,
};

/// A file or a folder that was found.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    pub is_folder: bool,
    /// In bytes, if that is known.
    pub size: Option<u64>,
}

/// Why it does not answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Alone {
    /// It is not on this computer.
    Missing,
    Stopped,
    /// It runs, but does not know the files yet.
    Loading,
}

/// What came of getting it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Got {
    Works,
    /// The user said no when Windows asked.
    Refused,
    Failed,
}

/// What the installer of Windows is asked for. The installer that voidtools recommends also sets
/// up the service, so that Windows never asks again.
const GET: &str = "install --id voidtools.Everything --exact --source winget --installer-type nullsoft --silent \
    --accept-package-agreements --accept-source-agreements --disable-interactivity";
/// In milliseconds, for a slow connection.
const GETTING: u32 = 10 * 60 * 1000;
/// The first time it reads the names of all files.
const READING: Duration = Duration::from_secs(60);
/// In milliseconds. It writes down what it knows before it ends.
const ENDING: u32 = 30_000;

/// Kinds of messages, as its header for programmers names them.
const IS_LOADED: usize = 401;
const QUERY2: usize = 18;
const ANSWER: u32 = 0xD0C;
/// Folder and name in one, and the size.
const WANTED: u32 = 0x4 | 0x10;
const NEWEST_FIRST: u32 = 14;
const FOLDER: u32 = 1;
/// So many are looked through for the best ones.
const LOOKED: u32 = 400;
/// So many that are named just as was typed come before all others.
const NAMED: usize = 3;
const PATIENCE: Duration = Duration::from_millis(1500);
/// Nobody looks for what programs keep there, unless there is nothing else.
const CROWD: &str = r#" !path:"\appdata\" !path:"\windows\" !path:"\programdata\" !path:"\node_modules\" !path:"\.git\" !path:"\$recycle.bin\" !path:"\target\debug\" !path:"\target\release\""#;

thread_local! {
    static HEARD: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

fn window() -> Option<HWND> {
    // SAFETY: A plain question.
    unsafe { FindWindowW(w!("EVERYTHING_TASKBAR_NOTIFICATION"), None) }.ok()
}

/// Whether it runs and knows the files. Before that it finds nothing at all.
pub fn is_ready() -> bool {
    let mut loaded = 0;
    window().is_some_and(|there| {
        // SAFETY: A question without anything to point at; `loaded` lives as long as the call.
        unsafe {
            let (what, wait) = (WPARAM(IS_LOADED), PATIENCE.as_millis() as u32);
            SendMessageTimeoutW(there, WM_USER, what, LPARAM(0), SMTO_ABORTIFHUNG, wait, Some(&mut loaded));
        }
        loaded != 0
    })
}

/// Why it did not answer just now.
pub fn alone() -> Alone {
    match (window(), file()) {
        (Some(_), _) => Alone::Loading,
        (None, Some(_)) => Alone::Stopped,
        (None, None) => Alone::Missing,
    }
}

/// Where its installer puts it.
fn file() -> Option<PathBuf> {
    let folders = ["ProgramFiles", "ProgramFiles(x86)"].into_iter().filter_map(env::var_os);
    folders.map(|folder| PathBuf::from(folder).join(r"Everything\Everything.exe")).find(|file| file.is_file())
}

/// The installer of Windows, if there is one.
fn winget() -> Option<String> {
    let file = PathBuf::from(env::var_os("LOCALAPPDATA")?).join(r"Microsoft\WindowsApps\winget.exe");
    // A link that cannot be followed like others.
    file.symlink_metadata().is_ok().then(|| file.to_string_lossy().into_owned())
}

/// Installs it if it is not there, for which Windows asks the user, and starts it. Takes until
/// it knows the files.
pub fn get() -> Got {
    let is_new = file().is_none();
    if is_new {
        // Windows asks at once and not after the download, when it might do so unseen.
        let Some(winget) = winget() else { return Got::Failed };
        match run_hidden(&winget, GET, true, GETTING) {
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Got::Refused,
            Err(e) => log!("everything: it could not be got: {:#x}", e.code().0),
            Ok(0) => {}
            Ok(said) => log!("everything: winget ended with {said:#x}"),
        }
    }
    let Some(file) = file() else { return Got::Failed };
    let file = file.to_string_lossy();
    // Without a window of its own.
    let start = || window().is_some() || execute(None, &file, "-startup", None);
    // It makes its settings the first time it runs. Those of one that was there before are the user's.
    if is_new && start() && until(READING, || window().is_some()) && count_folders(&file).is_none() {
        log!("everything: the sizes of folders are left as they are");
    }
    if !start() {
        return Got::Failed;
    }
    until(READING, is_ready);
    if window().is_some() { Got::Works } else { Got::Failed }
}

/// Waits until `done`, at most `long`.
fn until(long: Duration, done: impl Fn() -> bool) -> bool {
    let began = Instant::now();
    while !done() {
        if began.elapsed() >= long {
            return false;
        }
        thread::sleep(Duration::from_millis(250));
    }
    true
}

/// Has it know the sizes of folders too. It reads its settings when it starts and writes them when
/// it ends, so it ends for that, and is not started again here.
fn count_folders(file: &str) -> Option<()> {
    let ini = PathBuf::from(env::var_os("APPDATA")?).join(r"Everything\Everything.ini");
    let mut owner = 0;
    // SAFETY: Plain calls; the handle is held until the end of this.
    let program = unsafe {
        GetWindowThreadProcessId(window()?, Some(&mut owner));
        Owned::new(OpenProcess(PROCESS_SYNCHRONIZE, false, owner).ok()?)
    };
    run_hidden(file, "-exit", false, ENDING).ok()?;
    // SAFETY: As above.
    if unsafe { WaitForSingleObject(*program, ENDING) } != WAIT_OBJECT_0 {
        return None;
    }
    replace(&ini, &with_folder_sizes(&fs::read_to_string(&ini).ok()?)?).ok()
}

/// `None` if there is nothing to change.
fn with_folder_sizes(ini: &str) -> Option<String> {
    let line = |value| format!("\nindex_folder_size={value}\r\n");
    ini.contains(&line(0)).then(|| ini.replacen(&line(0), &line(1), 1))
}

/// The best `most` files for what was typed, all of them below `folder` if there is one, and none
/// that is `hidden`. `None` if Everything does not answer.
pub fn find(text: &str, folder: Option<&str>, hidden: &Hidden, most: usize) -> Option<Vec<Hit>> {
    if !is_ready() {
        return None;
    }
    let window = Listener::new()?;
    // A mark that is not closed would take the rest along.
    let close = if text.matches('"').count() % 2 == 1 { "\"" } else { "" };
    let text = format!("{}{close}", text.trim());
    // It says nothing about the hidden folders themselves, only about what is in them.
    let ask = |what: &str| {
        let mut hits = window.ask(what)?;
        hits.retain(|hit| !hidden.hides(&hit.path.to_string_lossy()));
        Some(hits)
    };
    let below = folder.map_or(String::new(), |folder| format!(r#"path:"{}\" "#, folder.trim_end_matches('\\')));
    let below = below + &hidden.as_query();
    let mut hits = best(&text, ask(&format!("{below}<{text}>{CROWD}"))?, most);
    if hits.len() < most {
        let more = best(&text, ask(&format!("{below}<{text}>"))?, most);
        hits.extend(more.into_iter().filter(|hit| !hits.contains(hit)).collect::<Vec<_>>());
        hits.truncate(most);
    }
    // Among many it may be too old to be looked at.
    let named = named(&text).and_then(|named| ask(&format!("{below}{named}"))).unwrap_or_default();
    Some(lead(named, hits, most))
}

/// Asks for what is named just so, with any ending. `None` if `text` is more than a name.
fn named(text: &str) -> Option<String> {
    let text = text.trim();
    let is_name = !text.is_empty() && !text.contains(['"', '*', '?', '<', '>', '|', ':', '\\', '/', '!']);
    is_name.then(|| format!(r#"<wfn:"{text}"|wfn:"{text}.*">"#))
}

/// Puts a few of `named` before the others: those in the fewest folders, as programs keep theirs
/// deep down.
fn lead(mut named: Vec<Hit>, others: Vec<Hit>, most: usize) -> Vec<Hit> {
    named.sort_by_key(|hit| hit.path.components().count());
    named.truncate(NAMED);
    named.extend(others.into_iter().filter(|hit| !named.contains(hit)).collect::<Vec<_>>());
    named.truncate(most);
    named
}

/// Those whose names fit best come first, among them the ones changed last.
fn best(text: &str, mut hits: Vec<Hit>, most: usize) -> Vec<Hit> {
    let text = plain(text);
    hits.sort_by_cached_key(|hit| {
        let name = hit.path.file_name().unwrap_or(hit.path.as_os_str()).to_string_lossy();
        // Not by how long the name is.
        rank(&text, &plain(&name)).map_or(u32::MAX, |rank| rank / 1000)
    });
    hits.truncate(most);
    hits
}

/// The window that hears the answer.
struct Listener(HWND);

impl Drop for Listener {
    fn drop(&mut self) {
        // SAFETY: Made on this thread.
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

impl Listener {
    fn new() -> Option<Self> {
        let class = w!("TaskbarDockAnswer");
        // SAFETY: Registering twice fails harmlessly; the window goes with `self`, on this thread.
        unsafe {
            let instance: HINSTANCE = GetModuleHandleW(None).ok()?.into();
            RegisterClassW(&WNDCLASSW {
                lpfnWndProc: Some(hears),
                lpszClassName: class,
                hInstance: instance,
                ..Default::default()
            });
            let (style, parent) = (WINDOW_STYLE(0), Some(HWND_MESSAGE));
            let window =
                CreateWindowExW(WINDOW_EX_STYLE(0), class, None, style, 0, 0, 0, 0, parent, None, Some(instance), None);
            window.ok().map(Self)
        }
    }

    fn ask(&self, text: &str) -> Option<Vec<Hit>> {
        let ask = [self.0.0 as usize as u32, ANSWER, 0, 0, LOOKED, WANTED, NEWEST_FIRST];
        let mut query: Vec<u8> = ask.iter().flat_map(|part| part.to_le_bytes()).collect();
        query.extend(text.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
        HEARD.take();
        let about = COPYDATASTRUCT { dwData: QUERY2, cbData: query.len() as u32, lpData: query.as_mut_ptr().cast() };
        // SAFETY: Windows copies the question for the other program. The answer comes as a
        // message, for which this thread waits no longer than its patience lasts.
        unsafe {
            let there = window()?;
            let (me, about) = (WPARAM(self.0.0 as usize), LPARAM((&raw const about) as isize));
            let mut took = 0;
            let wait = PATIENCE.as_millis() as u32;
            SendMessageTimeoutW(there, WM_COPYDATA, me, about, SMTO_ABORTIFHUNG, wait, Some(&mut took));
            let timer = (took != 0).then(|| SetTimer(Some(self.0), 1, wait, None))?;
            let mut message = MSG::default();
            while HEARD.with_borrow(Option::is_none) && GetMessageW(&mut message, None, 0, 0).as_bool() {
                if message.message == WM_TIMER {
                    break;
                }
                DispatchMessageW(&message);
            }
            let _ = KillTimer(Some(self.0), timer);
        }
        read(&HEARD.take()?)
    }
}

unsafe extern "system" fn hears(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA {
        // SAFETY: Windows passes one of these, and as many bytes as it says.
        let about = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if about.dwData == ANSWER as usize && !about.lpData.is_null() {
            // SAFETY: As above.
            let data = unsafe { std::slice::from_raw_parts(about.lpData.cast::<u8>(), about.cbData as usize) };
            HEARD.set(Some(data.to_vec()));
            // Whoever waits for a message does not wake up for one that was sent.
            // SAFETY: A plain call.
            let _ = unsafe { PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0)) };
            return LRESULT(1);
        }
    }
    // SAFETY: The rest is for Windows.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

/// Reads an answer: five numbers, then for each file its kind and where in the answer it
/// is told: the letters of its path, those with a zero at the end, and its size.
fn read(data: &[u8]) -> Option<Vec<Hit>> {
    let number = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let (count, told) = (number(4)?, number(12)?);
    if told != WANTED {
        return None;
    }
    let hit = |n: usize| {
        let (kind, at) = (number(20 + 8 * n)?, number(24 + 8 * n)? as usize);
        let end = (at + 4).checked_add(2 * number(at)? as usize)?;
        let units: Vec<u16> = data.get(at + 4..end)?.as_chunks().0.iter().map(|two| u16::from_le_bytes(*two)).collect();
        let size = u64::from_le_bytes(*data.get(end + 2..)?.first_chunk()?);
        let path = PathBuf::from(String::from_utf16_lossy(&units));
        // All ones: it does not know.
        Some(Hit { path, is_folder: kind & FOLDER != 0, size: Some(size).filter(|size| *size != u64::MAX) })
    };
    (0..count.min(LOOKED) as usize).map(hit).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(files: &[(&str, u32, u64)]) -> Vec<u8> {
        let mut data: Vec<u8> = [9, files.len() as u32, 0, WANTED, 1].iter().flat_map(|n| n.to_le_bytes()).collect();
        let mut told = Vec::new();
        for (path, kind, size) in files {
            let at = 20 + 8 * files.len() + told.len();
            data.extend([*kind, at as u32].iter().flat_map(|n| n.to_le_bytes()));
            told.extend((path.encode_utf16().count() as u32).to_le_bytes());
            told.extend(path.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
            told.extend(size.to_le_bytes());
        }
        [data, told].concat()
    }

    #[test]
    fn an_answer_is_read_and_a_broken_one_is_not() {
        let whole = answer(&[(r"D:\Ảnh", 1, u64::MAX), (r"D:\a.txt", 0, 1234)]);
        let hits = read(&whole).unwrap();
        assert_eq!(hits[0], Hit { path: r"D:\Ảnh".into(), is_folder: true, size: None });
        assert_eq!(hits[1], Hit { path: r"D:\a.txt".into(), is_folder: false, size: Some(1234) });
        for end in 0..whole.len() {
            assert_eq!(read(&whole[..end]), None, "{end}");
        }
        // One that points out of itself.
        let mut wild = whole.clone();
        wild[24..28].fill(0xff);
        assert_eq!(read(&wild), None);
    }

    #[test]
    fn names_that_fit_better_come_first_then_the_newer_ones() {
        let hit = |path: &str| Hit { path: path.into(), is_folder: false, size: None };
        let hits = [r"D:\x\cũ báo.txt", r"D:\baocao\z.txt", r"D:\Báo cáo quý một.docx", r"D:\báo.txt"].map(hit);
        let best = best("bao", hits.to_vec(), 3);
        assert_eq!(best, [hits[2].clone(), hits[3].clone(), hits[0].clone()]);
    }

    #[test]
    fn only_the_switch_for_folder_sizes_is_turned() {
        let ini = "; index_folder_size=0\r\n[Everything]\r\nindex_folder_size=0\r\nindex_size=0\r\nname=Ảnh\r\n";
        let on = "; index_folder_size=0\r\n[Everything]\r\nindex_folder_size=1\r\nindex_size=0\r\nname=Ảnh\r\n";
        assert_eq!(with_folder_sizes(ini).unwrap(), on);
        for left_alone in [on, "", "[Everything]\r\nindex_folder_size=01\r\n"] {
            assert_eq!(with_folder_sizes(left_alone), None, "{left_alone}");
        }
    }

    #[test]
    fn what_is_named_just_so_is_asked_for_by_itself() {
        assert_eq!(named(" Báo cáo ").unwrap(), r#"<wfn:"Báo cáo"|wfn:"Báo cáo.*">"#);
        for no_name in ["", "  ", "*.pdf", "a|b", "ext:pdf", r"D:\x", "\"a b\"", "<a>", "a?"] {
            assert_eq!(named(no_name), None, "{no_name}");
        }
    }

    #[test]
    fn what_is_named_just_so_leads_and_comes_once() {
        let hit = |path: &str| Hit { path: path.into(), is_folder: false, size: None };
        let named = [r"D:\a\b\c\cv.pdf", r"D:\a\b\cv", r"D:\cv.pdf", r"D:\a\cv.pdf"].map(hit);
        let others = [r"D:\cv mới.pdf", r"D:\cv.pdf"].map(hit);
        let all = lead(named.to_vec(), others.to_vec(), 4);
        assert_eq!(all, [r"D:\cv.pdf", r"D:\a\cv.pdf", r"D:\a\b\cv", r"D:\cv mới.pdf"].map(hit));
        assert_eq!(lead(Vec::new(), others.to_vec(), 4), others);
    }

    #[test]
    #[ignore = "asks the installer of Windows, which asks the network"]
    fn windows_knows_what_is_to_be_installed() {
        let about = "show --id voidtools.Everything --exact --source winget --installer-type nullsoft \
            --accept-source-agreements --disable-interactivity";
        assert_eq!(run_hidden(&winget().unwrap(), about, false, 60_000).unwrap(), 0);
        assert!(!GET.contains("  "), "one space between them");
    }

    #[test]
    #[ignore = "asks the program of this computer"]
    fn everything_answers() {
        assert!(is_ready() && file().is_some());
        let began = std::time::Instant::now();
        for text in ["a", "b", "win", "báo cáo"] {
            let began = std::time::Instant::now();
            find(text, None, &Hidden::default(), 12).unwrap();
            println!("{:?}", began.elapsed());
        }
        let hits = find("notepad.exe", None, &Hidden::default(), 12).expect("it does not run");
        println!(
            "{} hits in {:?}, {} with a size",
            hits.len(),
            began.elapsed(),
            hits.iter().filter(|h| h.size.is_some()).count()
        );
        assert!(hits.iter().any(|hit| hit.path.exists()));
        // Hundreds of newer files have that in their names.
        let system = PathBuf::from(env::var_os("SystemRoot").unwrap()).join("System32");
        assert!(
            find("system32", None, &Hidden::default(), 12).unwrap()[..NAMED]
                .iter()
                .any(|hit| hit.path.as_os_str().eq_ignore_ascii_case(&system))
        );
        // As many are found elsewhere, and none in a folder that is hidden.
        let hidden = Hidden::read(vec![env::var("SystemRoot").unwrap().to_uppercase()]);
        let hits = find("system32", None, &hidden, 12).unwrap();
        println!("{} without that folder", hits.len());
        assert!(!hits.iter().any(|hit| hidden.hides(&hit.path.to_string_lossy())));
        assert!(!find("notepad.exe", None, &hidden, 12).unwrap().iter().any(|hit| hit.path.starts_with(&system)));
    }
}
