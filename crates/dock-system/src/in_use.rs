//! Which apps use the camera or the microphone now, as Windows writes it down for its own
//! settings.

use std::{ffi::c_void, time::Duration};

use windows::{
    Win32::{
        Foundation::HANDLE,
        System::{
            Registry::*,
            SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64},
            Threading::{CreateEventW, INFINITE, RegisterWaitForSingleObject, UnregisterWaitEx, WT_EXECUTEDEFAULT},
        },
    },
    core::{HSTRING, Owned, PCWSTR, PWSTR, Result, w},
};

use crate::{
    programs::{any_runs, app_name, name_of},
    watch::{Again, Watch},
};

const STORE: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\CapabilityAccessManager\\ConsentStore");
/// Windows writes several times when one begins.
const SETTLED: Duration = Duration::from_millis(250);

/// The names of the apps.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InUse {
    pub camera: Vec<String>,
    pub mic: Vec<String>,
}

pub struct Store {
    key: Owned<HKEY>,
    /// Set when something was written there, and what waits for that.
    changed: Owned<HANDLE>,
    wait: HANDLE,
    /// What the wait calls. Freed once nothing waits.
    again: *mut Again<Store>,
}

pub fn watch_in_use(on: impl Fn(InUse) + Send + 'static) -> Watch<Store> {
    Watch::new("in use", SETTLED, Store::new, Store::look, on)
}

unsafe extern "system" fn written(again: *mut c_void, _: bool) {
    // SAFETY: Lives until the wait is over.
    unsafe { &*again.cast::<Again<Store>>() }.look();
}

impl Store {
    fn new(again: &Again<Store>) -> Result<Self> {
        let mut key = HKEY::default();
        // SAFETY: Valid outputs; `Owned` closes both. What the wait is given is freed in `drop`.
        unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, STORE, None, KEY_READ | KEY_NOTIFY, &mut key).ok()?;
            let changed = Owned::new(CreateEventW(None, false, false, None)?);
            let again = Box::into_raw(Box::new(again.clone()));
            let mut store = Self { key: Owned::new(key), changed, wait: HANDLE::default(), again };
            let (event, how) = (*store.changed, WT_EXECUTEDEFAULT);
            RegisterWaitForSingleObject(&mut store.wait, event, Some(written), Some(again.cast()), INFINITE, how)?;
            Ok(store)
        }
    }

    fn look(&mut self) -> InUse {
        let what = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        // SAFETY: Live handles. Asked before looking, so that nothing is missed in between.
        let _ = unsafe { RegNotifyChangeKeyValue(*self.key, true, what, Some(*self.changed), true) };
        InUse { camera: users(*self.key, "webcam"), mic: users(*self.key, "microphone") }
    }
}

impl Drop for Store {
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

/// The names of the keys below this one.
pub(crate) fn keys(store: HKEY, path: &str) -> Vec<String> {
    let (mut all, mut key) = (Vec::new(), HKEY::default());
    // SAFETY: `Owned` closes the key; the buffer has the size given.
    unsafe {
        if RegOpenKeyExW(store, &HSTRING::from(path), None, KEY_READ, &mut key).is_err() {
            return all;
        }
        let key = Owned::new(key);
        let mut name = [0; 256];
        loop {
            let mut length = name.len() as u32;
            let into = Some(PWSTR(name.as_mut_ptr()));
            if RegEnumKeyExW(*key, all.len() as u32, into, &mut length, None, None, None, None).is_err() {
                return all;
            }
            all.push(String::from_utf16_lossy(&name[..length as usize]));
        }
    }
}

/// A time that was written down. Zero if there is none.
fn time(store: HKEY, path: &str, name: PCWSTR) -> u64 {
    let (mut value, mut size) = (0u64, 8);
    let into = Some((&raw mut value).cast());
    // SAFETY: Eight bytes for a number of eight bytes.
    let known =
        unsafe { RegGetValueW(store, &HSTRING::from(path), name, RRF_RT_REG_QWORD, None, into, Some(&mut size)) };
    if known.is_ok() { value } else { 0 }
}

/// When the computer was started, in ticks of 100 ns since 1601.
fn started() -> u64 {
    // SAFETY: Plain questions.
    let (now, runs) = unsafe { (GetSystemTimeAsFileTime(), GetTickCount64()) };
    (u64::from(now.dwHighDateTime) << 32 | u64::from(now.dwLowDateTime)).saturating_sub(runs * 10_000)
}

fn users(store: HKEY, what: &str) -> Vec<String> {
    let started = started();
    // One that crashed never wrote that it stopped.
    let uses = |path: &str| {
        time(store, path, w!("LastUsedTimeStart")) > started && time(store, path, w!("LastUsedTimeStop")) == 0
    };
    let packages = keys(store, what).into_iter().filter(|family| family != "NonPackaged");
    let packages = packages.filter(|family| uses(&format!("{what}\\{family}")));
    let mut all: Vec<String> = packages.map(|family| package_name(&family)).collect();
    let others = format!("{what}\\NonPackaged");
    for path in keys(store, &others).iter().filter(|path| uses(&format!("{others}\\{path}"))) {
        let file = path.rsplit('#').next().unwrap_or_default();
        if any_runs(|name| name.eq_ignore_ascii_case(file)) {
            all.push(name_of(None, &path.replace('#', "\\")));
        }
    }
    all.sort();
    all.dedup();
    all
}

fn package_name(family: &str) -> String {
    // Without its publisher and the company in front.
    let short = || family.split('_').next().unwrap_or(family).rsplit('.').next().unwrap_or(family).to_string();
    app_name(&format!("{family}!App")).unwrap_or_else(short)
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    #[test]
    fn it_tells_at_once_and_ends() {
        let (tell, told) = channel();
        let watch = watch_in_use(move |now| tell.send(now).unwrap_or(()));
        let now = told.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(now.camera.iter().chain(&now.mic).all(|name| !name.is_empty()));
        drop(watch);
        while told.recv_timeout(Duration::from_secs(5)).is_ok() {}
    }

    #[test]
    fn a_package_has_a_short_name() {
        assert_eq!(package_name("No.Such.Thing_8wekyb3d8bbwe"), "Thing");
    }
}
