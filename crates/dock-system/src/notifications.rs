//! The notifications Windows has in its list. Windows tells programs without a package nothing
//! about new ones, and to read the whole list takes it more than a second. So this watches the
//! file where they are kept, asks there for their numbers only, and then has Windows read out
//! those that are new. It also tells which of the new ones Windows does not show, as another
//! program has turned that off for all apps to show them itself.

use std::{
    collections::BTreeMap,
    env::var_os,
    ffi::{CStr, c_void},
    fs, io,
    path::{Path, PathBuf},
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
    Win32::System::{
        Com::{COINIT_MULTITHREADED, CoInitializeEx},
        Threading::*,
    },
    core::Result,
};

use crate::{log, quiet::is_quiet, toasts::is_busy};

/// The dock has better things to do when it starts.
const FIRST: Duration = Duration::from_secs(3);
/// How often the time of the file is looked at.
const OFTEN: Duration = Duration::from_millis(500);
/// Windows writes many times for one notification.
const SETTLE: Duration = Duration::from_millis(150);
/// What is older is no news any more.
const NEW: Duration = Duration::from_secs(10);

/// One that has just come, and that the user may be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fresh {
    pub id: u32,
    /// Windows itself does not show it.
    pub unshown: bool,
}

/// What Windows does with a new one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shows {
    Yes,
    /// Not of any app.
    None,
    /// Not of this one, as the user wants it.
    NotThis,
}

enum Ask {
    Look,
    Remove(u32),
    Clear,
}

/// Reads on a thread of its own.
pub struct Notifications(Sender<Ask>);

impl Notifications {
    /// `on` hears there the whole list whenever it is another one, and `None` if the user does
    /// not let programs read it, and with it what is new.
    pub fn new(on: impl Fn(Option<Vec<Note>>, Vec<Fresh>) + Send + 'static) -> io::Result<Self> {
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
                on(None, Vec::new());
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

fn work(asked: &Receiver<Ask>, look: &Sender<Ask>, on: &dyn Fn(Option<Vec<Note>>, Vec<Fresh>)) -> Result<()> {
    let mut listener = UserNotificationListener::Current()?;
    let allowed = |listener: &UserNotificationListener| {
        listener.GetAccessStatus().is_ok_and(|s| s == UserNotificationListenerAccessStatus::Allowed)
    };
    if !allowed(&listener) {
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
        let mut fresh = Vec::new();
        let list = if allowed(&listener) {
            let slow = || Ok(numbers(&listener)?.into_iter().map(|id| (id, Shows::Yes)).collect());
            match store.as_deref().and_then(numbers_in).map_or_else(slow, Ok) {
                Ok(numbers) => {
                    known.retain(|id, _| numbers.iter().any(|(one, _)| one == id));
                    for (id, shows) in numbers {
                        if known.contains_key(&id) {
                            continue;
                        }
                        let read = |from: &UserNotificationListener| note(&from.GetNotification(id)?);
                        let mut said = read(&listener);
                        if said.is_err() {
                            // The service of Windows may have begun anew since.
                            listener = UserNotificationListener::Current()?;
                            said = read(&listener);
                        }
                        let is_new = |note: &Note| note.at.elapsed().is_ok_and(|age| age < NEW);
                        if shows != Shows::NotThis && said.as_ref().is_ok_and(is_new) {
                            fresh.push(Fresh { id, unshown: shows == Shows::None });
                        }
                        known.insert(id, said.ok());
                    }
                }
                // While that service is away. It writes as soon as it is back.
                Err(e) if told.is_some() => log!("notes: not read this time: {e}"),
                Err(e) => return Err(e),
            }
            Some(known.values().flatten().cloned().collect::<Vec<_>>())
        } else {
            known.clear();
            None
        };
        if told.as_ref() != Some(&list) {
            if !fresh.is_empty() && (is_quiet() == Some(true) || is_busy()) {
                fresh.clear();
            }
            on(list.clone(), fresh);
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

/// When and how far the file and the one beside it, where Windows writes first, were written.
fn stamp(folder: &Path) -> [Option<(SystemTime, u64)>; 2] {
    ["wpndatabase.db", "wpndatabase.db-wal"].map(|name| {
        let file = fs::metadata(folder.join(name)).ok()?;
        Some((file.modified().ok()?, file.len()))
    })
}

/// Says `Look` a moment after something was written. Windows tells those who watch the folder only
/// once somebody opens the file, which may take minutes, so this looks at the file itself.
fn watch(look: Sender<Ask>) {
    let Some(folder) = folder() else { return };
    let started = thread::Builder::new().name("notes watch".into()).spawn(move || {
        let mut known = stamp(&folder);
        loop {
            thread::sleep(OFTEN);
            if stamp(&folder) == known {
                continue;
            }
            thread::sleep(SETTLE);
            // What is written from here on counts as the next change.
            known = stamp(&folder);
            if look.send(Ask::Look).is_err() {
                break;
            }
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

/// What is asked of the file: the numbers, whether that app has its banners turned off, and
/// whether nearly all have. If only some have, the user wants it so. The second one is for a
/// Windows that keeps this elsewhere.
const ASKS: [&CStr; 2] = [
    c"with b as (select HandlerId, Value = 0 as off from HandlerSettings where SettingKey = 's:banner')
        select Id, coalesce((select off from b where b.HandlerId = n.HandlerId), 0),
            (select 2 * sum(off) > count(*) from b)
        from Notification n where Type = 'toast'",
    c"select Id, 0, 0 from Notification where Type = 'toast'",
];

/// The numbers of all notifications in the file `store`, whose name ends with a zero. What they
/// say is for Windows to give out. Opens the file anew each time, so that nothing is ever in the
/// way of Windows.
fn numbers_in(store: &str) -> Option<Vec<(u32, Shows)>> {
    ASKS.iter().find_map(|ask| asked_of(store, ask))
}

fn asked_of(store: &str, ask: &CStr) -> Option<Vec<(u32, Shows)>> {
    const READ_ONLY: i32 = 1;
    const OK: i32 = 0;
    const ROW: i32 = 100;
    const DONE: i32 = 101;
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
            if let Ok(id) = u32::try_from(sqlite3_column_int64(question, 0)) {
                let shows = match (sqlite3_column_int64(question, 1), sqlite3_column_int64(question, 2)) {
                    (0, _) => Shows::Yes,
                    (_, 0) => Shows::NotThis,
                    _ => Shows::None,
                };
                numbers.push((id, shows));
            }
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
        assert!(slow.iter().all(|id| fast.iter().any(|(one, _)| one == id)), "{slow:?} {fast:?}");
        assert!(asked_of(&store, ASKS[0]).is_some(), "Windows keeps what apps may show elsewhere now");
    }

    #[test]
    fn what_no_app_may_show_is_told_apart_from_what_the_user_turned_off() {
        #[link(name = "winsqlite3", kind = "raw-dylib")]
        unsafe extern "C" {
            fn sqlite3_exec(file: Handle, what: *const u8, each: Handle, with: Handle, error: *mut Handle) -> i32;
        }
        let path = std::env::temp_dir().join(format!("dock-notes-{}.db", std::process::id()));
        let store = format!("{}\0", path.display());
        let write = |what: &str| {
            let (what, mut file) = (format!("{what}\0"), null_mut());
            // SAFETY: Both texts end with a zero, and the file is closed again. 6: write and create.
            unsafe {
                assert_eq!(sqlite3_open_v2(store.as_ptr(), &mut file, 6, null()), 0);
                assert_eq!(sqlite3_exec(file, what.as_ptr(), null_mut(), null_mut(), null_mut()), 0);
                sqlite3_close_v2(file);
            }
        };
        let shows = || numbers_in(&store).unwrap();
        write(
            "create table Notification(Id, HandlerId, Type); insert into Notification values(7,1,'toast'),(8,2,'toast'),(9,1,'tile')",
        );
        assert_eq!(shows(), [(7, Shows::Yes), (8, Shows::Yes)], "without the settings");
        write(
            "create table HandlerSettings(HandlerId, SettingKey, Value);
            insert into HandlerSettings values(1,'s:banner',0),(2,'s:banner',1),(3,'s:banner',1),(1,'s:toast',0)",
        );
        assert_eq!(shows(), [(7, Shows::NotThis), (8, Shows::Yes)], "only this app was turned off");
        write("update HandlerSettings set Value = 0 where HandlerId = 3");
        assert_eq!(shows(), [(7, Shows::None), (8, Shows::Yes)], "one app came after all were turned off");
        std::fs::remove_file(path).unwrap();
    }
}
