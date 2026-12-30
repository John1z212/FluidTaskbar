//! What the dock writes down: `FluidTaskbar.log` beside the program, one file that a user can send
//! when something is wrong. It tells of the computer, the settings, what the user did with the dock
//! and what failed, but never of titles, texts, names or paths of the user's things.

use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, TryLockError},
};

use windows::{
    Win32::{
        Foundation::HMODULE,
        System::{
            Diagnostics::Debug::{EXCEPTION_POINTERS, RtlCaptureStackBackTrace, SetUnhandledExceptionFilter},
            LibraryLoader::*,
            SystemInformation::GetLocalTime,
        },
    },
    core::PCWSTR,
};

use crate::home::{data_dir, is_test_copy};

/// Beyond so many bytes the older part of the file goes, and this much of it stays.
const LIMIT: usize = 2 << 20;
const KEEP: usize = 1 << 20;
/// As far back as the way to a crash is told.
const DEEP: usize = 40;

#[derive(Default)]
struct Diary {
    /// What the computer is like. It has to be in the file, whatever goes.
    about: String,
    /// The last line, and how often it came again since.
    last: String,
    again: u32,
}

static DIARY: Mutex<Diary> = Mutex::new(Diary { about: String::new(), last: String::new(), again: 0 });

/// Writes one line down, like `println!`. Never titles, texts or names of the user's things.
#[macro_export]
macro_rules! log {
    ($($text:tt)+) => { $crate::diary::line(&format!($($text)+)) };
}

/// Where that is. What tests do is of no use to anybody who reads about the dock in use.
pub fn file() -> io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    // Cargo builds its tests into one of these.
    let tests = exe.parent().is_some_and(|dir| dir.ends_with("deps") || dir.ends_with("out"));
    let tests = tests || is_test_copy();
    Ok(data_dir()?.with_file_name(if tests { "FluidTaskbar-test.log" } else { "FluidTaskbar.log" }))
}

/// A log that cannot be written is no reason to stop.
pub fn line(text: &str) {
    let mut diary = match DIARY.try_lock() {
        Ok(diary) => diary,
        Err(TryLockError::Poisoned(diary)) => diary.into_inner(),
        // Another thread writes. One that crashes while it writes itself would wait for ever.
        Err(TryLockError::WouldBlock) => return write(&stamped(&clean(text))),
    };
    let text = clean(text);
    if text == diary.last {
        diary.again += 1;
        return;
    }
    let again = std::mem::take(&mut diary.again);
    let before = if again > 0 { stamped(&format!("(the last line {again} times more)")) } else { String::new() };
    let all = before + &stamped(&text);
    diary.last = text;
    if let Ok(file) = file() {
        let _ = shorten(&file, &diary.about, (LIMIT, KEEP));
    }
    write(&all);
}

/// Writes down what the computer is like, once more whenever the file gets shorter.
pub fn about(text: &str) {
    line(text);
    DIARY.lock().unwrap_or_else(|e| e.into_inner()).about = stamped(&clean(text));
}

/// Takes over the file that older versions wrote inside their folder.
pub fn begin() {
    if let (Ok(file), Ok(data)) = (file(), data_dir())
        && !is_test_copy()
    {
        if !file.exists() {
            let _ = fs::rename(data.join("dock.log"), file);
        }
        let _ = fs::remove_file(data.join("dock.old.log"));
    }
}

fn stamped(text: &str) -> String {
    // SAFETY: Only reads the clock.
    let t = unsafe { GetLocalTime() };
    let day = format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay);
    let time = format!("{:02}:{:02}:{:02}.{:03}", t.wHour, t.wMinute, t.wSecond, t.wMilliseconds);
    format!("{day} {time} [{}] {text}\n", std::process::id())
}

fn write(text: &str) {
    if let Ok(mut file) = file().and_then(|file| OpenOptions::new().create(true).append(true).open(file)) {
        // All at once: the guard writes there as well.
        let _ = file.write_all(text.as_bytes());
    }
}

/// Leaves the newest lines, below what the computer is like.
fn shorten(file: &Path, about: &str, (limit, keep): (usize, usize)) -> io::Result<()> {
    if fs::metadata(file)?.len() <= limit as u64 {
        return Ok(());
    }
    let all = fs::read(file)?;
    let from = all.len().saturating_sub(keep);
    let from = all[from..].iter().position(|byte| *byte == b'\n').map_or(all.len(), |end| from + end + 1);
    let half = file.with_extension("half");
    let written = fs::write(&half, [about.as_bytes(), &all[from..]].concat()).and_then(|()| fs::rename(&half, file));
    // The disk may be full: then the longer file stays.
    written.inspect_err(|_| drop(fs::remove_file(&half)))
}

/// Windows and the libraries sometimes put a path into what they say about a failure, and that may
/// hold the name of the user.
fn clean(text: &str) -> String {
    let (mut out, mut rest) = (String::with_capacity(text.len()), text);
    while let Some(at) = path_in(rest) {
        out.push_str(&rest[..at]);
        out.push_str("(a path)");
        // The colon of the drive does not end it.
        rest = &rest[at + 2..];
        // Another one does, unless a second path begins there.
        let ends = |(at, sign)| match sign {
            ':' => !rest[at..].starts_with(":\\") && !rest[at..].starts_with(":/"),
            _ => "\"'`<>|\n(".contains(sign),
        };
        let end = rest.char_indices().find(|one| ends(*one)).map_or(rest.len(), |(at, _)| at);
        rest = &rest[end..];
    }
    out + rest
}

/// Where the first path begins: `C:\`, `C:/` or `\\server`. The `s:/` of a web address is none.
fn path_in(text: &str) -> Option<usize> {
    let bytes = text.as_bytes();
    (0..bytes.len()).find(|&at| {
        let alone = at == 0 || !bytes[at - 1].is_ascii_alphanumeric();
        match bytes[at..] {
            [b'\\', b'\\', ..] => true,
            [drive, b':', b'\\' | b'/', ..] => alone && drive.is_ascii_alphabetic(),
            _ => false,
        }
    })
}

/// Has the log tell of every crash: where it was, and the way there. `tools/crash.py` finds the names
/// of those places.
pub fn watch_crashes() {
    std::panic::set_hook(Box::new(|info| {
        let said = info.payload();
        let said = said.downcast_ref::<&str>().copied().or(said.downcast_ref::<String>().map(String::as_str));
        let place =
            info.location().map_or(String::new(), |at| format!("{}:{}", at.file().replace('\\', "/"), at.line()));
        let thread = std::thread::current();
        let thread = thread.name().unwrap_or("?");
        crate::log!("panic: in {thread} at {place}: {}; {}", harmless(said.unwrap_or("?")), way());
    }));
    // SAFETY: The function lives as long as the program.
    unsafe { SetUnhandledExceptionFilter(Some(crashed)) };
}

/// Where a text is cut wrongly, Rust says which text that was.
fn harmless(said: &str) -> &str {
    let end = [" of `", "slicing `"].iter().filter_map(|word| said.find(word)).min();
    &said[..end.unwrap_or(said.len())]
}

extern "system" fn crashed(about: *const EXCEPTION_POINTERS) -> i32 {
    // SAFETY: Windows passes a whole structure that lives during this call.
    let record = unsafe { about.as_ref().and_then(|about| about.ExceptionRecord.as_ref()) };
    if let Some(record) = record {
        let (code, at) = (record.ExceptionCode.0, place_of(record.ExceptionAddress));
        crate::log!("crash: {code:#x} at {at}; {}", way());
    }
    // As without this: Windows ends the program, and the guard starts it again.
    0
}

/// The places in the code that led here, the last one first.
fn way() -> String {
    let mut all = [std::ptr::null_mut(); DEEP];
    // SAFETY: The list is as long as said.
    let count = unsafe { RtlCaptureStackBackTrace(1, &mut all, None) };
    all[..count.into()].iter().map(|at| place_of(*at)).collect::<Vec<_>>().join(" ")
}

/// Such as `dock.exe+0x1f20`.
fn place_of(at: *const std::ffi::c_void) -> String {
    let (mut module, mut name) = (HMODULE::default(), [0; 1024]);
    let how = GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT;
    // SAFETY: Valid outputs; with this flag the "name" is any address.
    let len = unsafe {
        if GetModuleHandleExW(how, PCWSTR(at.cast()), &mut module).is_err() {
            return format!("{at:p}");
        }
        GetModuleFileNameW(Some(module), &mut name) as usize
    };
    let path = PathBuf::from(String::from_utf16_lossy(&name[..len]));
    let file = path.file_name().unwrap_or_default().to_string_lossy();
    format!("{file}+{:#x}", at.addr().wrapping_sub(module.0.addr()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_of_the_user_gets_into_the_file() {
        for (said, kept) in [
            ("wallpaper: gone: not found (0x80070003)", "wallpaper: gone: not found (0x80070003)"),
            (r#"open "C:\Work\Lan Anh\a.txt": denied"#, r#"open "(a path)": denied"#),
            (r"no \\server\share\x: lost", "no (a path): lost"),
            (r"C:\a b\c", "(a path)"),
            (r"từ é:\x tới D:\y", r"từ é:\x tới (a path)"),
            ("open file:///C:/Work/Lan/a.txt", "open file:///(a path)"),
            ("web: https://github.com/x: 404", "web: https://github.com/x: 404"),
            (r"C:\a: gone, D:\b c: gone", "(a path): gone, (a path): gone"),
            ("", ""),
        ] {
            assert_eq!(clean(said), kept);
        }
        assert_eq!(harmless("byte index 3 is not a char boundary; it is inside 'é' of `my title`").find("title"), None);
        assert_eq!(harmless("begin <= end (4 <= 2) when slicing `my title`").find("title"), None);
        assert_eq!(harmless("the len is 3 but the index is 7"), "the len is 3 but the index is 7");
    }

    #[test]
    fn a_long_file_keeps_its_newest_lines_and_what_the_computer_is_like() {
        let file = std::env::temp_dir().join(format!("dock-diary-{}", std::process::id()));
        let lines: String = (0..100).map(|n| format!("line {n}\n")).collect();
        fs::write(&file, &lines).unwrap();
        shorten(&file, "about\n", (lines.len(), 20)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), lines, "not too long yet");
        shorten(&file, "about\n", (lines.len() - 1, 20)).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "about\nline 98\nline 99\n");
        let _ = fs::remove_file(file);
    }

    #[test]
    fn the_way_to_a_crash_leads_through_this_program() {
        let own = std::env::current_exe().unwrap();
        let way = way();
        assert!(way.contains(&*own.file_name().unwrap().to_string_lossy()) && way.contains("+0x"), "{way}");
        assert!(!way.contains('\\'), "{way}");
    }
}
