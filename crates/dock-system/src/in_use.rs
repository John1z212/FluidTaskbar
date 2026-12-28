//! Which apps use the camera or the microphone now, as Windows writes it down for its own
//! settings.

use std::time::Duration;

use windows::{
    Win32::System::{
        Registry::*,
        SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64},
    },
    core::{HSTRING, Owned, PCWSTR, PWSTR, w},
};

use crate::{
    programs::{any_runs, app_name, name_of},
    watch::{Watch, Written},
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

pub struct Store(Written<Self>);

pub fn watch_in_use(on: impl Fn(InUse) + Send + 'static) -> Watch<Store> {
    Watch::new("in use", SETTLED, |again| Written::new(STORE, again).map(Store), Store::look, on)
}

impl Store {
    fn look(&mut self) -> InUse {
        self.0.ask();
        InUse { camera: users(self.0.key(), "webcam"), mic: users(self.0.key(), "microphone") }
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
