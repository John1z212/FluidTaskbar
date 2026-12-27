//! The notifications Windows has in its list. Windows tells programs without a package nothing
//! about new ones, and to read the whole list takes it more than a second. So this watches the
//! folder where they are kept, asks there for their numbers only, and then has Windows read out
//! those that are new.

use std::{
    collections::BTreeMap,
    env::var_os,
    ffi::c_void,
    io,
    path::PathBuf,
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, Sender, channel},
    thread,
    time::{Duration, SystemTime},
};

use dock_core::notes::Note;
use windows::{
    UI::Notifications::{
        KnownNotificationBindings,
        Management::{UserNotificationListener, UserNotificationListenerAccessStatus},
        NotificationKinds, UserNotification,
    },
    Win32::{
        Foundation::WAIT_OBJECT_0,
        Storage::FileSystem::*,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx},
            Threading::*,
        },
    },
    core::{HSTRING, Result},
};

use crate::log;

/// The dock has better things to do when it starts.
const FIRST: Duration = Duration::from_secs(3);
/// Windows writes many times for one notification.
const SETTLE: Duration = Duration::from_millis(150);

enum Ask {
    Look,
    Remove(u32),
    Clear,
}

/// Reads on a thread of its own.
pub struct Notifications(Sender<Ask>);

impl Notifications {
    /// `on` hears there the whole list whenever it is another one, and `None` if the user does
    /// not let programs read it.
    pub fn new(on: impl Fn(Option<Vec<Note>>) + Send + 'static) -> io::Result<Self> {
        let (ask, asked) = channel();
        let look = ask.clone();
        thread::Builder::new().name("notes".into()).spawn(move || {
            // SAFETY: Both concern only this thread, for its whole life.
            unsafe {
                let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
            }
            thread::sleep(FIRST);
            if let Err(e) = work(&asked, &look, &on) {
                log!("notes: Windows does not give them out: {e}");
                on(None);
            }
        })?;
        Ok(Self(ask))
    }

    /// Looks again, as the user may have changed what programs may read.
    pub fn look(&self) {
        self.tell(Ask::Look);
    }

    pub fn remove(&self, id: u32) {
        self.tell(Ask::Remove(id));
    }

    pub fn clear(&self) {
        self.tell(Ask::Clear);
    }

    fn tell(&self, what: Ask) {
        // Fails only if Windows gave nothing out at all.
        let _ = self.0.send(what);
    }
}

fn work(asked: &Receiver<Ask>, look: &Sender<Ask>, on: &dyn Fn(Option<Vec<Note>>)) -> Result<()> {
    let listener = UserNotificationListener::Current()?;
    let allowed = || listener.GetAccessStatus().is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed);
    if !allowed() {
        listener.RequestAccessAsync()?.join()?;
    }
    let store = folder().and_then(|folder| Some(format!("{}\0", folder.join("wpndatabase.db").to_str()?)));
    let store = store.filter(|store| numbers_in(store).is_some());
    if store.is_some() {
        watch(look.clone());
    } else {
        log!("notes: their numbers cannot be read, they are only looked for when the list is opened");
    }
    let mut known: BTreeMap<u32, Option<Note>> = BTreeMap::new();
    let mut told = None;
    let mut next = Ask::Look;
    loop {
        match next {
            Ask::Look => {}
            Ask::Remove(id) => drop(listener.RemoveNotification(id)),
            Ask::Clear => drop(listener.ClearNotifications()),
        }
        let list = if allowed() {
            let numbers = store.as_deref().and_then(numbers_in).map_or_else(|| numbers(&listener), Ok)?;
            known.retain(|id, _| numbers.contains(id));
            for id in numbers {
                known.entry(id).or_insert_with(|| listener.GetNotification(id).and_then(|n| note(&n)).ok());
            }
            Some(known.values().flatten().cloned().collect::<Vec<_>>())
        } else {
            known.clear();
            None
        };
        if told.as_ref() != Some(&list) {
            on(list.clone());
            told = Some(list);
        }
        let Ok(ask) = asked.recv() else { return Ok(()) };
        next = ask;
    }
}

/// The slow way.
fn numbers(listener: &UserNotificationListener) -> Result<Vec<u32>> {
    listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?.into_iter().map(|note| note.Id()).collect()
}

fn note(from: &UserNotification) -> Result<Note> {
    let binding = from.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let texts = binding.GetTextElements()?.into_iter().map(|text| Ok(text.Text()?.to_string()));
    let (title, text) = parts(texts.collect::<Result<_>>()?);
    // Some come from no app in particular.
    let app = from.AppInfo();
    let name = app.as_ref().ok().and_then(|app| app.DisplayInfo().ok()?.DisplayName().ok());
    let app_id = app.as_ref().ok().and_then(|app| app.AppUserModelId().ok());
    Ok(Note {
        id: from.Id()?,
        app: name.unwrap_or_default().to_string(),
        app_id: app_id.unwrap_or_default().to_string(),
        title,
        text,
        at: time(from.CreationTime()?.UniversalTime),
    })
}

/// The first line is the title, unless there is nothing else.
fn parts(texts: Vec<String>) -> (String, String) {
    let mut texts = texts.iter().map(|text| text.trim()).filter(|text| !text.is_empty());
    (texts.next().unwrap_or_default().into(), texts.collect::<Vec<_>>().join(" "))
}

/// From steps of 100 ns since 1601.
fn time(ticks: i64) -> SystemTime {
    const TO_1970: i64 = 116_444_736_000_000_000;
    let since = u64::try_from(ticks - TO_1970).unwrap_or_default();
    SystemTime::UNIX_EPOCH + Duration::from_nanos(since.saturating_mul(100))
}

fn folder() -> Option<PathBuf> {
    Some(PathBuf::from(var_os("LOCALAPPDATA")?).join(r"Microsoft\Windows\Notifications"))
}

/// Says `Look` a moment after something was written.
fn watch(look: Sender<Ask>) {
    let Some(folder) = folder() else { return };
    let started = thread::Builder::new().name("notes watch".into()).spawn(move || {
        let what = FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE | FILE_NOTIFY_CHANGE_FILE_NAME;
        // SAFETY: The handle belongs to this thread and is closed at the end.
        unsafe {
            let Ok(change) = FindFirstChangeNotificationW(&HSTRING::from(folder.as_path()), false, what) else {
                log!("notes: their folder cannot be watched");
                return;
            };
            while WaitForSingleObject(change, INFINITE) == WAIT_OBJECT_0 {
                thread::sleep(SETTLE);
                // From here on, what is written counts as the next change.
                if FindNextChangeNotification(change).is_err() || look.send(Ask::Look).is_err() {
                    break;
                }
            }
            let _ = FindCloseChangeNotification(change);
        }
    });
    if let Err(e) = started {
        log!("notes: no thread to watch with: {e}");
    }
}

type Handle = *mut c_void;

// The SQLite that comes with Windows.
#[link(name = "winsqlite3", kind = "raw-dylib")]
unsafe extern "C" {
    fn sqlite3_open_v2(name: *const u8, file: *mut Handle, how: i32, system: *const u8) -> i32;
    fn sqlite3_prepare_v2(file: Handle, ask: *const u8, len: i32, question: *mut Handle, rest: *mut *const u8) -> i32;
    fn sqlite3_step(question: Handle) -> i32;
    fn sqlite3_column_int64(question: Handle, column: i32) -> i64;
    fn sqlite3_finalize(question: Handle) -> i32;
    fn sqlite3_close_v2(file: Handle) -> i32;
}

/// The numbers of all notifications in the file `store`, whose name ends with a zero. What they
/// say is for Windows to give out. Opens the file anew each time, so that nothing is ever in the
/// way of Windows.
fn numbers_in(store: &str) -> Option<Vec<u32>> {
    const READ_ONLY: i32 = 1;
    const OK: i32 = 0;
    const ROW: i32 = 100;
    const DONE: i32 = 101;
    let ask = c"select Id from Notification where Type = 'toast'";
    let (mut file, mut question, mut numbers) = (null_mut(), null_mut(), Vec::new());
    debug_assert!(store.ends_with('\0'));
    // SAFETY: Both texts end with a zero, and what was opened is closed, which has to be done
    // even if opening failed.
    let done = unsafe {
        let mut last = sqlite3_open_v2(store.as_ptr(), &mut file, READ_ONLY, null());
        if last == OK {
            last = sqlite3_prepare_v2(file, ask.as_ptr().cast(), -1, &mut question, null_mut());
        }
        if last == OK {
            last = sqlite3_step(question);
        }
        while last == ROW {
            numbers.extend(u32::try_from(sqlite3_column_int64(question, 0)));
            last = sqlite3_step(question);
        }
        sqlite3_finalize(question);
        sqlite3_close_v2(file);
        last
    };
    (done == DONE).then_some(numbers)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_first_line_is_the_title() {
        let of = |texts: &[&str]| parts(texts.iter().map(|text| text.to_string()).collect());
        assert_eq!(of(&["Mai", " Tối nay? ", "", "Ảnh"]), ("Mai".into(), "Tối nay? Ảnh".into()));
        assert_eq!(of(&["", "Xong"]), ("Xong".into(), String::new()));
        assert_eq!(of(&[]), Default::default());
    }

    #[test]
    fn times_begin_in_1601() {
        assert_eq!(time(116_444_736_000_000_000), SystemTime::UNIX_EPOCH);
        assert_eq!(time(116_444_736_000_000_000 + 15_000_000), SystemTime::UNIX_EPOCH + Duration::from_millis(1500));
        assert_eq!(time(0), SystemTime::UNIX_EPOCH);
    }

    #[test]
    fn a_file_that_is_no_store_gives_nothing() {
        assert_eq!(numbers_in("C:\\no\\such.db\0"), None);
        assert_eq!(numbers_in("C:\\Windows\\explorer.exe\0"), None);
    }

    #[test]
    fn windows_agrees_on_the_numbers() {
        // SAFETY: Only this test's thread.
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        let store = format!("{}\0", folder().unwrap().join("wpndatabase.db").display());
        let slow = numbers(&UserNotificationListener::Current().unwrap()).unwrap();
        let fast = numbers_in(&store).expect("Windows keeps them elsewhere now");
        // One that just ran out may still be in the file.
        assert!(slow.iter().all(|id| fast.contains(id)), "{slow:?} {fast:?}");
    }
}
