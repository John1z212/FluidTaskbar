//! Reads how much Claude Code was used. Its files grow to hundreds of megabytes, so only
//! what is new is read, on a thread that gives way to everything else.

use std::{
    fs::{self, File},
    io::{self, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use dock_core::{claude::Ledger, file};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN};

/// Files that nobody has written to for longer have nothing about the last days.
const OLD: Duration = Duration::from_secs(9 * 86_400);
/// So much is read at once.
const PART: usize = 4 << 20;
/// A line longer than this is a picture or the like, and no answer.
const LONGEST: usize = 32 << 20;

/// Where the files are. `None` if Claude Code was never used here.
pub fn home() -> Option<PathBuf> {
    let set = std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from);
    let usual = std::env::var_os("USERPROFILE").map(|home| Path::new(&home).join(".claude"));
    set.into_iter().chain(usual).map(|home| home.join("projects")).find(|dir| dir.is_dir())
}

/// Reads what is new. What was read so far is kept in `kept`. Only for a thread that ends soon.
pub fn count(dir: &Path, kept: Option<&Path>, mut known: Ledger, today: i64, east: i64) -> Ledger {
    // SAFETY: Concerns only this thread.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
    if known == Ledger::default()
        && let Some(text) = kept.and_then(|kept| fs::read_to_string(kept).ok())
        // One of a version that did not look for when a week ends: all is read again.
        && text.contains("\"week\"")
    {
        known = Ledger::read(&text);
    }
    let before = known.clone();
    read_new(dir, &mut known, today, east);
    if known != before
        && let Some(kept) = kept
    {
        // Without it everything is read once more, no worse.
        let _ = file::replace(kept, &known.write());
    }
    known
}

fn read_new(dir: &Path, known: &mut Ledger, today: i64, east: i64) {
    let mut files = Vec::new();
    find(dir, 4, &mut files);
    let name = |file: &PathBuf| file.strip_prefix(dir).unwrap_or(file).to_string_lossy().into_owned();
    let names: Vec<String> = files.iter().map(name).collect();
    for (path, name) in files.iter().zip(&names) {
        // One that is just being written to is read again the next time.
        let _ = read_file(path, name, known, east);
    }
    known.tidy(today, &names);
}

fn find(dir: &Path, deeper: u32, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(about) = entry.metadata() else { continue };
        let (path, now) = (entry.path(), SystemTime::now());
        let is_new = || about.modified().ok().and_then(|at| now.duration_since(at).ok()).is_none_or(|age| age < OLD);
        if about.is_dir() && deeper > 0 {
            find(&path, deeper - 1, files);
        } else if path.extension().is_some_and(|e| e == "jsonl") && is_new() {
            files.push(path);
        }
    }
}

fn read_file(path: &Path, name: &str, known: &mut Ledger, east: i64) -> io::Result<()> {
    let mut file = File::open(path)?;
    let end = file.metadata()?.len();
    // Shorter than it was, it was written anew.
    let mut at = Some(known.place(name)).filter(|at| *at <= end).unwrap_or(0);
    file.seek(SeekFrom::Start(at))?;
    let mut rest: Vec<u8> = Vec::new();
    while at + (rest.len() as u64) < end {
        let had = rest.len();
        rest.resize(had + PART, 0);
        let got = file.read(&mut rest[had..])?;
        rest.truncate(had + got);
        if got == 0 {
            break;
        }
        // Up to the last whole line.
        let whole = rest.iter().rposition(|b| *b == b'\n').map(|at| at + 1);
        if let Some(whole) = whole.or((rest.len() > LONGEST).then_some(rest.len())) {
            at += whole as u64;
            known.take(name, String::from_utf8_lossy(&rest[..whole]).lines(), at, east);
            rest.drain(..whole);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use dock_core::dates::day_number;

    use super::*;

    fn line(id: &str) -> String {
        let usage = r#""usage":{"output_tokens":5}"#;
        let message = format!(r#"{{"id":"{id}","model":"claude-a",{usage}}}"#);
        format!(r#"{{"type":"assistant","timestamp":"2026-12-24T03:00:00Z","message":{message}}}"#) + "\n"
    }

    #[test]
    fn only_what_is_new_is_read() {
        let dir = std::env::temp_dir().join(format!("dock-claude-{}", std::process::id()));
        fs::create_dir_all(dir.join("a")).unwrap();
        let path = dir.join("a").join("x.jsonl");
        let (mut known, today) = (Ledger::default(), day_number(2026, 12, 24));
        let whole = line("1");
        // The second one is not finished.
        fs::write(&path, format!("{whole}{}", &line("2")[..40])).unwrap();
        read_new(&dir, &mut known, today, 0);
        assert_eq!((known.day(today).answers, known.place("a\\x.jsonl")), (1, whole.len() as u64));
        let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
        file.write_all(&line("2").as_bytes()[40..]).unwrap();
        read_new(&dir, &mut known, today, 0);
        read_new(&dir, &mut known, today, 0);
        assert_eq!((known.day(today).answers, known.day(today).wrote), (2, 10));
        // The version before did not write down when: that is only in what was read already.
        let (kept, old) = (dir.join("kept.json"), known.write().replace("\"week\"", "\"other\""));
        fs::write(&kept, old).unwrap();
        fs::write(&path, line("3")).unwrap();
        assert_eq!(count(&dir, Some(&kept), Ledger::default(), today, 0).day(today).answers, 1);
        fs::remove_dir_all(&dir).unwrap();
        read_new(&dir, &mut known, today, 0);
        assert_eq!(known.place("a\\x.jsonl"), 0);
    }
}
