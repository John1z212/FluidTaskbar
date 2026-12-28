//! Finds files by name with the index of Windows, and programs that can be run.

use std::{
    fs::Metadata,
    io,
    path::{Path, PathBuf},
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::Duration,
};

use dock_core::{find::words, hidden::Hidden};
use windows::{
    Win32::{
        Storage::{EnhancedStorage::PKEY_ItemNameDisplay, FileSystem::SearchPathW},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            Search::{
                CONDITION_CREATION_DEFAULT,
                Common::{COP_WORD_STARTSWITH, CT_AND_CONDITION},
                ConditionFactory, ICondition, IConditionFactory2,
            },
        },
        UI::Shell::*,
    },
    core::{HSTRING, Result, w},
};

use crate::{
    actions::command_in,
    com::with_com,
    everything::{self, Alone, Hit},
    programs::take,
};

/// The user has stopped typing for as long as this.
const QUIET: Duration = Duration::from_millis(80);
/// How often, and how many times, it is seen whether Everything is back.
const BACK: Duration = Duration::from_secs(1);
const TIMES: usize = 60;
/// So many files of Windows are looked at for some that are not hidden.
const LOOKED_AT: usize = 4000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    /// The number of the question.
    pub serial: u32,
    pub files: Vec<Hit>,
    /// Everything was asked and did not answer, so these are those of Windows.
    pub alone: Option<Alone>,
    /// The text names a program or a place that exists.
    pub run: bool,
}

/// Looks on a thread of its own. Only the last question is answered.
pub struct FileSearch(Sender<Question>);

type Question = (u32, String, Look);

/// Where to look.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Look {
    /// Everything is asked first, and whether only for the user's own files.
    pub everything: Option<bool>,
    pub hidden: Hidden,
}

impl FileSearch {
    /// Finds at most `most` files. `on` hears on that thread.
    pub fn new(most: usize, on: impl Fn(Answer) + Send + 'static) -> io::Result<Self> {
        let (ask, asked) = channel();
        let work = move || {
            let everything = |text: &str, own: bool, hidden: &Hidden| {
                let home = std::env::var("USERPROFILE").ok();
                everything::find(text, home.as_deref().filter(|_| own), hidden, most).ok_or_else(everything::alone)
            };
            let windows = |text: &str, hidden: &Hidden| {
                files(text, hidden, most).unwrap_or_default().into_iter().map(hit).collect()
            };
            serve(&asked, BACK, everything, windows, everything::is_ready, on);
        };
        thread::Builder::new().name("find files".into()).spawn(|| with_com(work))?;
        Ok(Self(ask))
    }

    pub fn ask(&self, serial: u32, text: &str, look: Look) {
        let _ = self.0.send((serial, text.into(), look));
    }
}

/// Everything may come and go at any time: every question goes to it first and to Windows if it
/// does not answer. Once it is back, the last question is answered again.
fn serve(
    asked: &Receiver<Question>,
    pause: Duration,
    everything: impl Fn(&str, bool, &Hidden) -> std::result::Result<Vec<Hit>, Alone>,
    windows: impl Fn(&str, &Hidden) -> Vec<Hit>,
    is_back: impl Fn() -> bool,
    on: impl Fn(Answer),
) {
    let mut next = asked.recv().ok().and_then(|first| last_of(asked, first));
    let mut looks = TIMES;
    while let Some((serial, text, look)) = next {
        let hidden = &look.hidden;
        let (files, alone) = match look.everything.map(|own| everything(&text, own, hidden)) {
            Some(Ok(files)) => (files, None),
            Some(Err(alone)) => (windows(&text, hidden), Some(alone)),
            None => (windows(&text, hidden), None),
        };
        on(Answer { serial, files, alone, run: can_run(&text) });
        next = loop {
            let waits = alone.is_some() && looks > 0;
            match if waits { asked.recv_timeout(pause) } else { asked.recv().map_err(Into::into) } {
                Ok(newer) => {
                    looks = TIMES;
                    break last_of(asked, newer);
                }
                Err(RecvTimeoutError::Timeout) => {
                    looks -= 1;
                    if is_back() {
                        break Some((serial, text, look));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => break None,
            }
        };
    }
}

/// Waits until no newer question than `last` comes.
fn last_of(asked: &Receiver<Question>, mut last: Question) -> Option<Question> {
    loop {
        match asked.recv_timeout(QUIET) {
            Ok(newer) => last = newer,
            Err(RecvTimeoutError::Timeout) => return Some(last),
            Err(RecvTimeoutError::Disconnected) => return None,
        }
    }
}

fn hit(path: PathBuf) -> Hit {
    let about = path.metadata().ok();
    let is_folder = about.as_ref().is_some_and(Metadata::is_dir);
    Hit { path, is_folder, size: about.filter(|about| !about.is_dir()).map(|about| about.len()) }
}

/// Files and folders of the user with every word at the start of a word of the name.
fn files(text: &str, hidden: &Hidden, most: usize) -> Result<Vec<PathBuf>> {
    let Some(words) = words(text) else { return Ok(Vec::new()) };
    // SAFETY: Plain COM calls with valid arguments; what Windows made is freed.
    unsafe {
        let make: IConditionFactory2 = CoCreateInstance(&ConditionFactory, None, CLSCTX_INPROC_SERVER)?;
        let leaf = |word: &String| -> Result<Option<ICondition>> {
            let (word, how) = (HSTRING::from(word), CONDITION_CREATION_DEFAULT);
            make.CreateStringLeaf(&PKEY_ItemNameDisplay, COP_WORD_STARTSWITH, &word, None, how).map(Some)
        };
        let leaves = words.iter().map(leaf).collect::<Result<Vec<_>>>()?;
        let all: ICondition = make.CreateCompoundFromArray(CT_AND_CONDITION, &leaves, CONDITION_CREATION_DEFAULT)?;
        let search: ISearchFolderItemFactory = CoCreateInstance(&SearchFolderItemFactory, None, CLSCTX_INPROC_SERVER)?;
        search.SetCondition(&all)?;
        let home: IShellItem = SHGetKnownFolderItem(&FOLDERID_Profile, KF_FLAG_DEFAULT, None)?;
        let id = SHGetIDListFromObject(&home)?;
        let places = SHCreateShellItemArrayFromIDLists(&[id.cast_const()]);
        CoTaskMemFree(Some(id.cast()));
        search.SetScope(&places?)?;
        let folder: IShellItem = search.GetShellItem()?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        let next = || {
            let mut item = [None];
            let _ = list.Next(&mut item, None);
            item[0].take()
        };
        let path = |item: IShellItem| item.GetDisplayName(SIGDN_FILESYSPATH).ok().map(|path| take(path).into());
        // Windows cannot be told to leave folders out. A common word may be on endless files there.
        let all = std::iter::from_fn(next).take(LOOKED_AT).filter_map(path);
        Ok(all.filter(|path: &PathBuf| !hidden.hides(&path.to_string_lossy())).take(most).collect())
    }
}

/// Whether the text is the name of a program Windows finds by itself, or a path.
fn can_run(text: &str) -> bool {
    let (text, program) = (text.trim(), command_in(text).0);
    // Asking for a computer on the network can take very long.
    if program.is_empty() || program.starts_with("\\\\") {
        return false;
    }
    let is_place = |text: &str| Path::new(text).is_absolute() && Path::new(text).exists();
    if is_place(text) || program.contains(['\\', ':']) {
        return is_place(text) || is_place(program);
    }
    let program = HSTRING::from(program);
    // SAFETY: Without a buffer it only tells how long the path is.
    [w!(".exe"), w!(".msc"), w!(".cpl")].iter().any(|e| unsafe { SearchPathW(None, &program, *e, None, None) } > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_and_places_can_be_run() {
        for text in
            ["cmd", " regedit ", "notepad D:\\a.txt", "C:\\", "C:\\Windows\\System32", "\"C:\\Windows\\notepad.exe\" a"]
        {
            assert!(can_run(text), "{text}");
        }
        for text in ["", "không có gì", "C:\\no\\such\\place", "\\\\server\\share", "zalo:"] {
            assert!(!can_run(text), "{text}");
        }
    }

    #[test]
    fn windows_steps_in_while_everything_is_away() {
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering::SeqCst},
        };
        let named = |name: &str| vec![Hit { path: name.into(), is_folder: false, size: None }];
        let runs = Arc::new(AtomicBool::new(true));
        let ((ask, asked), (tell, told)) = (channel(), channel());
        let (asks, back) = (runs.clone(), runs.clone());
        thread::spawn(move || {
            let everything =
                move |_: &str, _, _: &Hidden| if asks.load(SeqCst) { Ok(named("all")) } else { Err(Alone::Stopped) };
            let pause = Duration::from_millis(20);
            serve(&asked, pause, everything, |_, _| named("few"), || back.load(SeqCst), |a| drop(tell.send(a)));
        });
        let next = || told.recv_timeout(Duration::from_secs(5)).map(|a| (a.serial, a.files, a.alone)).unwrap();
        let ask =
            |serial| ask.send((serial, "zzqq".into(), Look { everything: Some(false), ..Look::default() })).unwrap();
        ask(1);
        assert_eq!(next(), (1, named("all"), None));
        // Somebody closes it: the next letter is answered by Windows.
        runs.store(false, SeqCst);
        ask(2);
        assert_eq!(next(), (2, named("few"), Some(Alone::Stopped)));
        assert!(told.recv_timeout(Duration::from_millis(100)).is_err(), "nothing new");
        // It is back, and nobody has to type anything.
        runs.store(true, SeqCst);
        assert_eq!(next(), (2, named("all"), None));
        assert!(told.recv_timeout(Duration::from_millis(100)).is_err(), "once is enough");
    }

    #[test]
    #[ignore = "asks the index of this computer"]
    fn windows_leaves_hidden_folders_out() {
        with_com(|| {
            let ask = |hidden: &Hidden| files("a", hidden, 12).unwrap();
            let all = ask(&Hidden::default());
            let folder = all[0].parent().unwrap().to_string_lossy().into_owned();
            let hidden = Hidden::read(vec![folder]);
            let began = std::time::Instant::now();
            let rest = ask(&hidden);
            println!("{} and {} files, {:?}", all.len(), rest.len(), began.elapsed());
            assert!(rest.iter().all(|file| !hidden.hides(&file.to_string_lossy())));
            assert!(!rest.contains(&all[0]));
        });
    }

    #[test]
    fn only_the_last_question_is_answered() {
        let (tell, told) = channel();
        let search = FileSearch::new(3, move |answer| drop(tell.send(answer))).unwrap();
        for (serial, text) in [(1, "a"), (2, "ab"), (3, "zzqqxxyyzz")] {
            search.ask(serial, text, Look::default());
        }
        let answer = told.recv_timeout(Duration::from_secs(10)).unwrap();
        assert_eq!(answer, Answer { serial: 3, ..Answer::default() });
        assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
    }
}
