//! The notifications Windows has in its list. Windows tells programs without a package nothing
//! about new ones, and to read the whole list takes it more than a second. So this watches the
//! file where they are kept, asks there for their numbers only, and then has Windows read out
//! those that are new. It also tells which of the new ones Windows does not show, as another
//! program has turned that off for all apps to show them itself.

use std::{
    collections::{BTreeMap, HashMap},
    env::var_os,
    ffi::{CStr, CString, c_void},
    fs, io,
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant, SystemTime},
};

use dock_core::{
    notes::{Note, Ways},
    speech::say,
};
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

use crate::{
    activate::{Tellers, ways_of},
    log,
    quiet::is_quiet,
    toasts::is_busy,
};

/// The dock has better things to do when it starts.
const FIRST: Duration = Duration::from_secs(3);
/// How often the time of the file is looked at.
const OFTEN: Duration = Duration::from_millis(500);
/// Windows writes many times for one notification.
const SETTLE: Duration = Duration::from_millis(150);
/// What is older is no news any more when the dock starts, and later on.
const NEW: Duration = Duration::from_secs(10);
const LATE: Duration = Duration::from_secs(60);
/// While Windows takes no notifications, as it asks for a password or shows a film, new ones wait
/// here for so long. This often the dock looks whether that is over.
const WAITS: Duration = Duration::from_secs(60);
const AGAIN: Duration = Duration::from_secs(1);
/// One that Windows does not give out is asked for this often.
const TRIES: u8 = 5;

/// One that has just come, and that the user may be shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fresh {
    pub id: u32,
    /// Windows itself does not show it.
    pub unshown: bool,
    /// An alarm or a call. It also comes to a user who wants quiet, and waits for as long as it
    /// is there.
    pub urgent: bool,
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

/// One in the file of Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Listed {
    id: u32,
    shows: Shows,
    /// When it came. An app may say something else to the user.
    at: Option<SystemTime>,
}

/// Those that have not been told of yet.
#[derive(Default)]
struct Waiting(Vec<(Fresh, Instant)>);

impl Waiting {
    /// Those that can be shown now. When the user wants quiet most never are.
    fn due(&mut self, quiet: bool, busy: bool, now: Instant) -> Vec<Fresh> {
        self.0.retain(|(one, since)| one.urgent || !quiet && now.duration_since(*since) < WAITS);
        if busy { Vec::new() } else { std::mem::take(&mut self.0).into_iter().map(|(one, _)| one).collect() }
    }
}

enum Ask {
    Look,
    Remove(u32),
    Clear,
}

/// Whether an app only puts there again what it has said long ago, in place of `gone`. Most tell
/// Windows to be silent about that, but not in a way that others can see.
fn is_again(note: &Note, gone: &[Note]) -> bool {
    let same = |old: &&Note| (&old.app_id, &old.title, &old.text) == (&note.app_id, &note.title, &note.text);
    gone.iter().filter(same).any(|old| note.at.duration_since(old.at).is_ok_and(|age| age > LATE))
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
    // How often Windows has not given out what is in its list.
    let mut failed: HashMap<u32, u8> = HashMap::new();
    let (mut waiting, mut told, mut tellers) = (Waiting::default(), None, Tellers::default());
    let mut next = Ask::Look;
    loop {
        match next {
            Ask::Look => {}
            Ask::Remove(id) => drop(listener.RemoveNotification(id)),
            Ask::Clear => drop(listener.ClearNotifications()),
        }
        let list = if allowed(&listener) {
            let slow = || {
                let listed = |id| Listed { id, shows: Shows::Yes, at: None };
                Ok(numbers(&listener)?.into_iter().map(listed).collect())
            };
            match store.as_deref().and_then(numbers_in).map_or_else(slow, Ok) {
                Ok(listed) => {
                    let news = if told.is_some() { LATE } else { NEW };
                    let gone = known.extract_if(.., |id, _| listed.iter().all(|one| one.id != *id));
                    let gone: Vec<Note> = gone.filter_map(|(_, note)| note).collect();
                    failed.retain(|id, _| listed.iter().any(|one| one.id == *id));
                    for Listed { id, shows, at } in listed {
                        if known.contains_key(&id) {
                            continue;
                        }
                        let payload = store.as_deref().and_then(|store| payload_of(store, id));
                        let mut read = |from: &UserNotificationListener| {
                            note(&from.GetNotification(id)?, payload.as_deref(), &mut tellers)
                        };
                        let mut said = read(&listener);
                        if said.is_err() {
                            // The service of Windows may have begun anew since.
                            listener = UserNotificationListener::Current()?;
                            said = read(&listener);
                        }
                        let tries = failed.entry(id).or_default();
                        *tries += 1;
                        if said.is_err() && *tries < TRIES {
                            continue;
                        }
                        failed.remove(&id);
                        let is_new = |note: &Note| at.unwrap_or(note.at).elapsed().is_ok_and(|age| age < news);
                        let unshown = shows == Shows::None;
                        if let Ok(note) = said.as_ref()
                            && shows != Shows::NotThis
                            && is_new(note)
                            && !(unshown && is_again(note, &gone))
                        {
                            let fresh = Fresh { id, unshown, urgent: note.ways.urgent };
                            waiting.0.push((fresh, Instant::now()));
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
        let fresh = if waiting.0.is_empty() {
            Vec::new()
        } else {
            waiting.due(is_quiet() == Some(true), is_busy(), Instant::now())
        };
        if told.as_ref() != Some(&list) || !fresh.is_empty() {
            on(list.clone(), fresh);
            told = Some(list);
        }
        next = if waiting.0.is_empty() && failed.is_empty() {
            let Ok(ask) = asked.recv() else { return Ok(()) };
            ask
        } else {
            match asked.recv_timeout(AGAIN) {
                Ok(ask) => ask,
                Err(RecvTimeoutError::Timeout) => Ask::Look,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        };
    }
}

/// The slow way.
fn numbers(listener: &UserNotificationListener) -> Result<Vec<u32>> {
    listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?.into_iter().map(|note| note.Id()).collect()
}

/// `payload`: how its app wrote it, if that is known.
fn note(from: &UserNotification, payload: Option<&str>, tellers: &mut Tellers) -> Result<Note> {
    let binding = from.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?)?;
    let texts = binding.GetTextElements()?.into_iter().map(|text| Ok(text.Text()?.to_string()));
    let (mut title, text) = parts(texts.collect::<Result<_>>()?);
    if title.is_empty() {
        // Only a picture, or nothing at all.
        title = say("Có thông báo mới", "New notification").into();
    }
    // Some come from no app in particular.
    let app = from.AppInfo();
    let name = app.as_ref().ok().and_then(|app| app.DisplayInfo().ok()?.DisplayName().ok());
    let app_id = app.as_ref().ok().and_then(|app| app.AppUserModelId().ok()).unwrap_or_default().to_string();
    let mut ways = payload.and_then(|payload| ways_of(payload).ok()).unwrap_or_default();
    if ways != Ways::default() {
        let home = || Some(PathBuf::from(app.ok()?.Package().ok()?.InstalledPath().ok()?.to_string()));
        ways.teller = tellers.of(&app_id, home);
    }
    Ok(Note {
        id: from.Id()?,
        app: name.unwrap_or_default().to_string(),
        app_id,
        title,
        text,
        ways,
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
    fn sqlite3_column_blob(question: Handle, column: i32) -> *const u8;
    fn sqlite3_column_bytes(question: Handle, column: i32) -> i32;
    fn sqlite3_finalize(question: Handle) -> i32;
    fn sqlite3_close_v2(file: Handle) -> i32;
}

/// What is asked of the file: the numbers, when they came, whether that app has its banners turned off, and
/// whether nearly all have. If only some have, the user wants it so. The second one is for a
/// Windows that keeps this elsewhere.
const ASKS: [&CStr; 2] = [
    c"with b as (select HandlerId, Value = 0 as off from HandlerSettings where SettingKey = 's:banner')
        select Id, ArrivalTime, coalesce((select off from b where b.HandlerId = n.HandlerId), 0),
            (select 2 * sum(off) > count(*) from b)
        from Notification n where Type = 'toast'",
    c"select Id, 0, 0, 0 from Notification where Type = 'toast'",
];

/// The numbers of all notifications in the file `store`, whose name ends with a zero. What they
/// say is for Windows to give out. Opens the file anew each time, so that nothing is ever in the
/// way of Windows.
fn numbers_in(store: &str) -> Option<Vec<Listed>> {
    ASKS.iter().find_map(|ask| asked_of(store, ask))
}

fn asked_of(store: &str, ask: &CStr) -> Option<Vec<Listed>> {
    rows_of(store, ask, |question| {
        // SAFETY: The caller stands on a row.
        let number = |column| unsafe { sqlite3_column_int64(question, column) };
        let (id, ticks) = (u32::try_from(number(0)).ok()?, number(1));
        let shows = match (number(2), number(3)) {
            (0, _) => Shows::Yes,
            (_, 0) => Shows::NotThis,
            _ => Shows::None,
        };
        Some(Listed { id, shows, at: (ticks > 0).then(|| time(ticks)) })
    })
}

/// One as its app wrote it: what it wants to happen with a click stands only there.
fn payload_of(store: &str, id: u32) -> Option<String> {
    let ask = CString::new(format!("select Payload from Notification where Id = {id} and Type = 'toast'")).ok()?;
    let found = rows_of(store, &ask, |question| {
        // SAFETY: The caller stands on a row; the text is there until the next one, and as long
        // as is said.
        unsafe {
            let (text, size) = (sqlite3_column_blob(question, 0), sqlite3_column_bytes(question, 0));
            let size = usize::try_from(size).ok().filter(|_| !text.is_null())?;
            Some(
                String::from_utf8_lossy(std::slice::from_raw_parts(text, size)).trim_matches(['\0', '\u{feff}']).into(),
            )
        }
    });
    found?.pop()
}

/// What `read` makes of each row of the answer.
fn rows_of<T>(store: &str, ask: &CStr, read: impl Fn(Handle) -> Option<T>) -> Option<Vec<T>> {
    const READ_ONLY: i32 = 1;
    const OK: i32 = 0;
    const ROW: i32 = 100;
    const DONE: i32 = 101;
    let (mut file, mut question, mut rows) = (null_mut(), null_mut(), Vec::new());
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
            rows.extend(read(question));
            last = sqlite3_step(question);
        }
        sqlite3_finalize(question);
        sqlite3_close_v2(file);
        last
    };
    (done == DONE).then_some(rows)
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
    fn what_comes_while_windows_asks_for_a_password_is_shown_afterwards() {
        let (begun, fresh) = (Instant::now(), |id| Fresh { id, unshown: true, urgent: false });
        let at = |seconds| begun + Duration::from_secs(seconds);
        let mut waiting = Waiting(vec![(fresh(1), begun)]);
        assert_eq!(waiting.due(false, true, at(20)), []);
        waiting.0.push((fresh(2), at(30)));
        assert_eq!(waiting.due(false, false, at(31)), [fresh(1), fresh(2)]);
        assert_eq!(waiting.due(false, false, at(32)), [], "only once");
        // A whole film is too long, and who wants quiet does not want them later either.
        waiting.0 = vec![(fresh(3), begun), (fresh(4), at(50))];
        assert_eq!(waiting.due(false, true, at(65)), []);
        assert_eq!(waiting.due(false, false, at(70)), [fresh(4)]);
        waiting.0 = vec![(fresh(5), begun)];
        assert_eq!(waiting.due(true, true, at(1)), []);
        assert_eq!(waiting.due(false, false, at(2)), []);
        // An alarm waits for the end of the film, and comes to who wants quiet.
        let alarm = Fresh { urgent: true, ..fresh(6) };
        waiting.0 = vec![(alarm, begun), (fresh(7), at(100))];
        assert_eq!(waiting.due(true, true, at(110)), []);
        assert_eq!(waiting.due(true, false, at(111)), [alarm]);
    }

    #[test]
    fn what_an_app_only_puts_there_again_is_no_news() {
        let note = |id, text: &str, second| Note {
            id,
            app: "Chat".into(),
            app_id: "Chat".into(),
            title: "Mai".into(),
            text: text.into(),
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(second),
            ways: Ways::default(),
        };
        let gone = [note(1, "Tối nay?", 100)];
        assert!(is_again(&note(2, "Tối nay?", 3700), &gone));
        assert!(!is_again(&note(2, "Tối nay?", 130), &gone), "somebody says the same twice");
        assert!(!is_again(&note(2, "Mai nhé", 3700), &gone) && !is_again(&note(2, "Tối nay?", 3700), &[]));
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
        assert!(slow.iter().all(|id| fast.iter().any(|one| one.id == *id)), "{slow:?} {fast:?}");
        assert!(fast.iter().all(|one| one.at.is_some_and(|at| at <= SystemTime::now())), "the times are others now");
        assert!(asked_of(&store, ASKS[0]).is_some(), "Windows keeps what apps may show elsewhere now");
        // Only how many: what they say is for nobody else.
        let read = fast.iter().filter(|one| payload_of(&store, one.id).is_some_and(|text| ways_of(&text).is_ok()));
        assert_eq!(read.count(), fast.len(), "what a click is for is written in another way now");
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
        let shows = || numbers_in(&store).unwrap().iter().map(|one| (one.id, one.shows)).collect::<Vec<_>>();
        write(
            "create table Notification(Id, HandlerId, Type, ArrivalTime);
            insert into Notification values(7,1,'toast',1),(8,2,'toast',1),(9,1,'tile',1)",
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
