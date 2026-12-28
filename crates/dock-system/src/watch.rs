//! Threads that follow something and tell only what is new about it.

use std::{
    ffi::c_void,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use dock_core::weather::next_try;
use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx},
            Registry::*,
            Threading::{CreateEventW, INFINITE, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEDEFAULT},
        },
    },
    core::{Owned, PCWSTR, Result},
};

use crate::log;

enum Ask<S> {
    Look,
    /// Tells whether it is worth a look afterwards.
    Do(Box<dyn FnOnce(&mut S) -> bool + Send>),
    Stop,
}

/// Has a `Watch` look again, from any thread.
pub(crate) struct Again<S>(Sender<Ask<S>>);

impl<S> Clone for Again<S> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<S: 'static> Again<S> {
    pub fn look(&self) {
        // Fails only once it has stopped.
        let _ = self.0.send(Ask::Look);
    }

    /// The same after a while.
    pub fn look_in(&self, wait: Duration) {
        let again = self.clone();
        let run = move || {
            thread::sleep(wait);
            again.look();
        };
        if let Err(e) = thread::Builder::new().name("again".into()).spawn(run) {
            log!("again: no thread for it: {e}");
        }
    }

    /// Does something with it, and looks if that tells it is worth it.
    pub fn tell(&self, what: impl FnOnce(&mut S) -> bool + Send + 'static) {
        let _ = self.0.send(Ask::Do(Box::new(what)));
    }
}

/// Has a `Watch` look again when something is written below a key of the user's part of the registry.
pub(crate) struct Written<S> {
    key: Owned<HKEY>,
    /// Set when something was written there, and what waits for that.
    changed: Owned<HANDLE>,
    wait: HANDLE,
    /// What the wait calls. Freed once nothing waits.
    again: *mut Again<S>,
}

unsafe extern "system" fn written<S: 'static>(again: *mut c_void, _: bool) {
    // SAFETY: Lives until the wait is over.
    unsafe { &*again.cast::<Again<S>>() }.look();
}

impl<S: 'static> Written<S> {
    pub fn new(path: PCWSTR, again: &Again<S>) -> Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: Valid outputs; `Owned` closes both. What the wait is given is freed in `drop`.
        unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, path, None, KEY_READ | KEY_NOTIFY, &mut key).ok()?;
            let key = Owned::new(key);
            let changed = Owned::new(CreateEventW(None, false, false, None)?);
            let again = Box::into_raw(Box::new(again.clone()));
            let mut it = Self { key, changed, wait: HANDLE::default(), again };
            let (event, how) = (*it.changed, WT_EXECUTEDEFAULT);
            RegisterWaitForSingleObject(&mut it.wait, event, Some(written::<S>), Some(again.cast()), INFINITE, how)?;
            Ok(it)
        }
    }

    pub fn key(&self) -> HKEY {
        *self.key
    }

    pub fn again(&self) -> &Again<S> {
        // SAFETY: Lives as long as this does.
        unsafe { &*self.again }
    }

    /// Hears of the next change. To be asked before looking, so that nothing is missed in between.
    pub fn ask(&self) {
        let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        // SAFETY: Live handles.
        let _ = unsafe { RegNotifyChangeKeyValue(*self.key, true, what, Some(*self.changed), true) };
    }
}

impl<S> Drop for Written<S> {
    fn drop(&mut self) {
        // SAFETY: Waits for calls that are under way; after that nobody has `again` any more.
        unsafe {
            if !self.wait.is_invalid() {
                let _ = UnregisterWaitEx(self.wait, Some(HANDLE(-1_isize as *mut _)));
            }
            drop(Box::from_raw(self.again));
        }
    }
}

/// Follows something of Windows with `S`, which lives on a thread of its own, until dropped.
pub struct Watch<S>(Again<S>);

impl<S: 'static> Watch<S> {
    /// `on` hears, on that thread, what `look` finds whenever that is something new. What comes
    /// within `settles` after a change belongs to it.
    pub(crate) fn new<T: Clone + PartialEq + 'static>(
        name: &'static str,
        settles: Duration,
        make: impl FnOnce(&Again<S>) -> Result<S> + Send + 'static,
        look: fn(&mut S) -> T,
        on: impl Fn(T) + Send + 'static,
    ) -> Self {
        let (ask, asked) = channel();
        let again = Again(ask);
        let own = again.clone();
        let run = move || {
            // SAFETY: Concerns only this thread, for its whole life.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            match make(&own) {
                Ok(state) => follow(state, &asked, settles, look, on),
                Err(e) => log!("{name}: Windows does not tell: {e}"),
            }
        };
        if let Err(e) = thread::Builder::new().name(name.into()).spawn(run) {
            log!("{name}: no thread for it: {e}");
        }
        Self(again)
    }

    /// For what Windows does not tell of by itself.
    pub fn look(&self) {
        self.0.look();
    }

    pub(crate) fn tell(&self, what: impl FnOnce(&mut S) -> bool + Send + 'static) {
        self.0.tell(what);
    }
}

impl<S> Drop for Watch<S> {
    fn drop(&mut self) {
        let _ = self.0.0.send(Ask::Stop);
    }
}

fn follow<S, T: Clone + PartialEq>(
    mut state: S,
    asked: &Receiver<Ask<S>>,
    settles: Duration,
    look: fn(&mut S) -> T,
    on: impl Fn(T),
) {
    let (mut last, mut looks) = (None, true);
    loop {
        if std::mem::take(&mut looks) {
            let now = look(&mut state);
            if last.as_ref() != Some(&now) {
                last = Some(now.clone());
                on(now);
            }
        }
        let mut next = asked.recv().unwrap_or(Ask::Stop);
        // Not for ever, if there is always something.
        let end = Instant::now() + 10 * settles;
        loop {
            match next {
                Ask::Look => looks = true,
                Ask::Do(what) => {
                    looks |= what(&mut state);
                    // The dock shows what it asked for already, and has to hear if that failed.
                    last = None;
                }
                Ask::Stop => return,
            }
            match asked.recv_timeout(settles.min(end.saturating_duration_since(Instant::now()))) {
                Ok(more) => next = more,
                Err(_) => break,
            }
        }
    }
}

enum Turn<Q> {
    To(Option<Q>),
    Again,
}

/// Asks the net about one thing after another, or about the same again and again, on a thread
/// of its own until dropped. Without an answer it tries again, less and less often.
pub struct Feed<Q>(Sender<Turn<Q>>);

impl<Q: PartialEq + Send + 'static> Feed<Q> {
    /// `ask` tells whether there was an answer. `repeats`: it asks again after one as well.
    pub fn new(
        name: &'static str,
        about: Option<Q>,
        repeats: bool,
        ask: impl FnMut(&Q) -> bool + Send + 'static,
    ) -> Self {
        Self::with(name, about, repeats, next_try, ask)
    }

    fn with(
        name: &'static str,
        mut about: Option<Q>,
        repeats: bool,
        wait: fn(u32) -> Duration,
        mut ask: impl FnMut(&Q) -> bool + Send + 'static,
    ) -> Self {
        let (turn, turned) = channel();
        let run = move || {
            let (mut failures, mut due) = (0, Some(Instant::now()));
            loop {
                if let Some(it) = about.as_ref().filter(|_| due.is_some_and(|due| due <= Instant::now())) {
                    let answered = ask(it);
                    failures = if answered { 0 } else { failures + 1 };
                    due = (repeats || !answered).then(|| Instant::now() + wait(failures));
                }
                let mut next = match due.filter(|_| about.is_some()) {
                    Some(due) => turned.recv_timeout(due.saturating_duration_since(Instant::now())),
                    None => turned.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                // Only the last one counts.
                while let Ok(turn) = next {
                    match turn {
                        Turn::To(new) if new == about => {}
                        Turn::To(new) => (about, failures, due) = (new, 0, Some(Instant::now())),
                        Turn::Again => due = Some(Instant::now()),
                    }
                    next = turned.try_recv().map_err(|_| RecvTimeoutError::Timeout);
                }
                if matches!(next, Err(RecvTimeoutError::Disconnected)) {
                    return;
                }
            }
        };
        if let Err(e) = thread::Builder::new().name(name.into()).spawn(run) {
            log!("{name}: no thread for it: {e}");
        }
        Self(turn)
    }

    pub fn turn_to(&self, about: Option<Q>) {
        let _ = self.0.send(Turn::To(about));
    }

    /// The computer was asleep, or the net is back.
    pub fn again(&self) {
        let _ = self.0.send(Turn::Again);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Weak};

    use super::*;

    const SOON: Duration = Duration::from_secs(5);

    #[test]
    fn only_what_is_new_is_told() {
        let (tell, told) = channel();
        let alive = Arc::new(());
        let gone: Weak<()> = Arc::downgrade(&alive);
        let make = move |_: &Again<(u32, Arc<()>)>| Ok((1, alive));
        let on = move |n| tell.send(n).unwrap_or(());
        let watch = Watch::new("test", Duration::from_millis(5), make, |state| state.0, on);
        assert_eq!(told.recv_timeout(SOON), Ok(1));
        watch.look();
        watch.tell(|state| {
            state.0 = 2;
            true
        });
        assert_eq!(told.recv_timeout(SOON), Ok(2));
        // What was asked for did not happen: the dock has to hear that.
        watch.tell(|_| true);
        assert_eq!(told.recv_timeout(SOON), Ok(2));
        watch.tell(|_| false);
        assert!(told.recv_timeout(Duration::from_millis(60)).is_err());
        drop(watch);
        assert!(told.recv_timeout(SOON).is_err());
        // The state goes right after what tells.
        let end = Instant::now() + SOON;
        while gone.strong_count() > 0 && Instant::now() < end {
            thread::yield_now();
        }
        assert_eq!(gone.strong_count(), 0);
    }

    fn feed(about: Option<u8>, repeats: bool, answers: &'static [bool]) -> (Feed<u8>, Receiver<u8>) {
        let (tell, told) = channel();
        let mut answers = answers.iter().copied().chain(std::iter::repeat(true));
        let ask = move |about: &u8| {
            let _ = tell.send(*about);
            answers.next().unwrap_or(true)
        };
        (
            Feed::with(
                "test",
                about,
                repeats,
                |failures| Duration::from_millis(20 + 1000 * u64::from(failures > 1)),
                ask,
            ),
            told,
        )
    }

    #[test]
    fn nothing_is_asked_before_there_is_a_question() {
        let (feed, told) = feed(None, true, &[]);
        assert!(told.recv_timeout(Duration::from_millis(60)).is_err());
        feed.turn_to(Some(3));
        assert_eq!((told.recv_timeout(SOON), told.recv_timeout(SOON)), (Ok(3), Ok(3)));
        feed.turn_to(None);
        while told.recv_timeout(Duration::from_millis(100)).is_ok() {}
        drop(feed);
        assert!(told.recv_timeout(SOON).is_err());
    }

    #[test]
    fn a_net_that_is_gone_is_asked_less_often() {
        let (feed, told) = feed(Some(1), false, &[false, false, true]);
        assert_eq!((told.recv_timeout(SOON), told.recv_timeout(SOON)), (Ok(1), Ok(1)));
        assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
        feed.again();
        assert_eq!(told.recv_timeout(SOON), Ok(1));
        // It has its answer now, and the same question is no new one.
        feed.turn_to(Some(1));
        assert!(told.recv_timeout(Duration::from_millis(200)).is_err());
        feed.turn_to(Some(2));
        assert_eq!(told.recv_timeout(SOON), Ok(2));
    }
}
