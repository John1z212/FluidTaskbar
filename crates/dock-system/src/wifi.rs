//! The Wi-Fi networks around, and joining and leaving them. Neither their names nor what the user
//! types for them ever gets into the log.

use std::{ffi::c_void, ptr::null_mut, time::Duration};

use dock_core::wifi::{Lock, Network, profile, sorted};
use windows::{
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, HANDLE, WIN32_ERROR},
        NetworkManagement::WiFi::*,
    },
    core::{GUID, HSTRING, PCWSTR, Result},
};

use crate::{
    log,
    watch::{Again, Watch},
};

/// Windows tells of a scan and of a connection in several steps.
const SETTLE: Duration = Duration::from_millis(150);
/// The profile is only for this user. For everybody first, as Windows itself does it.
const OWN: u32 = 2;
/// Those of the reasons of Windows that are about the key.
const ABOUT_KEYS: std::ops::Range<u32> = 0x4_0000..0x5_0000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Around {
    pub list: Vec<Network>,
    /// Windows does not tell, as nobody may know where this computer is.
    pub hidden: bool,
    pub joining: Option<Vec<u8>>,
    /// The one that could not be joined, and whether that was because of the password.
    pub failed: Option<(Vec<u8>, bool)>,
}

pub struct Air {
    windows: HANDLE,
    card: GUID,
    /// Where Windows tells its news to.
    ears: Box<Again<Air>>,
    now: Around,
    /// What Windows was told of the network that is being joined, and has to forget if that fails.
    new: Option<HSTRING>,
}

// SAFETY: The handle is no pointer, and may be used from any thread.
unsafe impl Send for Air {}

fn check(error: u32) -> Result<()> {
    WIN32_ERROR(error).ok()
}

/// Follows the networks around, beginning with a look for new ones.
pub fn watch_air(on: impl Fn(Around) + Send + 'static) -> Watch<Air> {
    let make = |again: &Again<Air>| {
        let (mut windows, mut version) = (HANDLE::default(), 0);
        // SAFETY: Valid outputs; closed in `drop`.
        check(unsafe { WlanOpenHandle(2, None, &mut version, &mut windows) })?;
        let mut air =
            Air { windows, card: GUID::zeroed(), ears: Box::new(again.clone()), now: Around::default(), new: None };
        air.card = air.card()?;
        let ears = (&raw const *air.ears).cast();
        // SAFETY: `ears` stays where it is until the handle is closed, which ends the calls. Without
        // it the news only come later.
        unsafe {
            WlanRegisterNotification(
                air.windows,
                WLAN_NOTIFICATION_SOURCE_ACM,
                false,
                Some(hear),
                Some(ears),
                None,
                None,
            )
        };
        air.scan();
        Ok(air)
    };
    Watch::new("wifi", SETTLE, make, Air::look, on)
}

impl Watch<Air> {
    /// Looks for new ones.
    pub fn scan(&self) {
        self.tell(|air| {
            air.scan();
            false
        });
    }

    /// Joins this one. `password` is only for one that Windows does not know, or knows wrongly.
    pub fn join(&self, network: Network, password: Option<String>) {
        self.tell(move |air| {
            air.now.failed = None;
            air.now.joining = Some(network.id.clone());
            if let Err(e) = air.join(&network, password.as_deref()) {
                log!("wifi: a network could not be joined: {e}");
                air.fail(network.id, false);
            }
            true
        });
    }

    pub fn leave(&self) {
        self.tell(|air| {
            // SAFETY: Plain call with valid inputs.
            let left = check(unsafe { WlanDisconnect(air.windows, &air.card, None) });
            let _ = left.inspect_err(|e| log!("wifi: the network could not be left: {e}"));
            true
        });
    }

    /// Windows no longer joins it by itself, and asks for the password again.
    pub fn forget(&self, known: &str) {
        let known = HSTRING::from(known);
        self.tell(move |air| {
            air.forget(&known);
            true
        });
    }
}

impl Air {
    /// The first one there is: hardly any computer has two.
    fn card(&self) -> Result<GUID> {
        let mut all = null_mut();
        // SAFETY: Valid output, read before it is freed; the list has as many as it says.
        unsafe {
            check(WlanEnumInterfaces(self.windows, None, &mut all))?;
            let first = ((*all).dwNumberOfItems > 0).then(|| (*all).InterfaceInfo[0].InterfaceGuid);
            WlanFreeMemory(all.cast());
            first.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::ERROR_NOT_FOUND))
        }
    }

    fn scan(&self) {
        // SAFETY: Plain call with valid inputs. While it is off there is nothing to find.
        unsafe { WlanScan(self.windows, &self.card, None, None, None) };
    }

    fn look(&mut self) -> Around {
        match self.list() {
            Ok(list) => (self.now.list, self.now.hidden) = (sorted(list), false),
            Err(e) => {
                self.now.list.clear();
                self.now.hidden = e == ERROR_ACCESS_DENIED.into();
            }
        }
        self.now.clone()
    }

    fn list(&self) -> Result<Vec<Network>> {
        let mut all = null_mut();
        // SAFETY: Valid output, read before it is freed; the list has as many as it says.
        unsafe {
            check(WlanGetAvailableNetworkList(self.windows, &self.card, 0, None, &mut all))?;
            let count = (*all).dwNumberOfItems as usize;
            let list = std::slice::from_raw_parts((&raw const (*all).Network).cast::<WLAN_AVAILABLE_NETWORK>(), count);
            // Two computers beside each other are no network one joins from here.
            let list = list.iter().filter(|one| one.dot11BssType == dot11_BSS_type_infrastructure);
            let list = list.map(read).collect();
            WlanFreeMemory(all.cast());
            Ok(list)
        }
    }

    fn join(&mut self, network: &Network, password: Option<&str>) -> Result<()> {
        let known = match (&network.known, password) {
            (Some(known), None) => HSTRING::from(known),
            _ => {
                let told = profile(network, password.unwrap_or_default());
                let told = told
                    .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::ERROR_INVALID_PARAMETER))?;
                let told = HSTRING::from(told);
                let tell = |flags| {
                    let mut why = 0;
                    // SAFETY: The text outlives the call; `why` is a valid output.
                    check(unsafe {
                        WlanSetProfile(self.windows, &self.card, flags, &told, PCWSTR::null(), true, None, &mut why)
                    })
                };
                tell(0).or_else(|_| tell(OWN))?;
                let name = HSTRING::from(&network.name);
                self.new = Some(name.clone());
                name
            }
        };
        let how = WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(known.as_ptr()),
            dot11BssType: dot11_BSS_type_infrastructure,
            ..Default::default()
        };
        // SAFETY: `how` and the name in it outlive the call.
        check(unsafe { WlanConnect(self.windows, &self.card, &how, None) })
    }

    fn forget(&self, known: &HSTRING) {
        // SAFETY: The text outlives the call.
        let gone = check(unsafe { WlanDeleteProfile(self.windows, &self.card, known, None) });
        let _ = gone.inspect_err(|e| log!("wifi: a network could not be forgotten: {e}"));
    }

    fn fail(&mut self, id: Vec<u8>, key: bool) {
        // Or else it would be tried with the wrong password again and again.
        if let Some(new) = self.new.take() {
            self.forget(&new);
        }
        (self.now.joining, self.now.failed) = (None, Some((id, key)));
    }

    /// An attempt came to its end. `why` is 0 if it went well.
    fn ended(&mut self, id: Vec<u8>, why: u32) {
        if self.now.joining.as_ref() != Some(&id) {
            return;
        }
        if why == ERROR_SUCCESS.0 {
            (self.now.joining, self.new) = (None, None);
        } else {
            log!("wifi: a network could not be joined: reason {why:#x}");
            self.fail(id, ABOUT_KEYS.contains(&why));
        }
    }
}

impl Drop for Air {
    fn drop(&mut self) {
        // SAFETY: What `watch_air` opened. It waits for a call that is going on.
        unsafe { WlanCloseHandle(self.windows, None) };
    }
}

fn read(one: &WLAN_AVAILABLE_NETWORK) -> Network {
    let id = bytes(&one.dot11Ssid);
    let known = String::from_utf16_lossy(&one.strProfileName);
    let known = known.split('\0').next().unwrap_or_default();
    Network {
        name: String::from_utf8_lossy(&id).into_owned(),
        id,
        bars: Network::bars(one.wlanSignalQuality),
        lock: Lock::of(one.dot11DefaultAuthAlgorithm.0),
        cipher: one.dot11DefaultCipherAlgorithm.0,
        on: one.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        known: (one.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE != 0 && !known.is_empty()).then(|| known.into()),
    }
}

fn bytes(id: &DOT11_SSID) -> Vec<u8> {
    id.ucSSID.iter().take(id.uSSIDLength as usize).copied().collect()
}

/// Windows has news, on a thread of its own.
unsafe extern "system" fn hear(news: *mut L2_NOTIFICATION_DATA, ears: *mut c_void) {
    // SAFETY: Windows gives a valid `news` for the time of the call, and `ears` as it was told.
    let (news, ears) = unsafe { (&*news, &*ears.cast::<Again<Air>>()) };
    let code = WLAN_NOTIFICATION_ACM(news.NotificationCode as i32);
    if code == wlan_notification_acm_connection_complete || code == wlan_notification_acm_connection_attempt_fail {
        if news.pData.is_null() || (news.dwDataSize as usize) < size_of::<WLAN_CONNECTION_NOTIFICATION_DATA>() {
            return;
        }
        // SAFETY: These two come with that, and it is as large as that; perhaps not aligned.
        let data = unsafe { news.pData.cast::<WLAN_CONNECTION_NOTIFICATION_DATA>().read_unaligned() };
        ears.tell(move |air| {
            air.ended(bytes(&data.dot11Ssid), data.wlanReasonCode);
            true
        });
    } else if [
        wlan_notification_acm_scan_complete,
        wlan_notification_acm_scan_list_refresh,
        wlan_notification_acm_disconnected,
    ]
    .contains(&code)
    {
        ears.look();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::channel;

    use super::*;

    /// Joins nothing, and says no names: they are the user's.
    #[test]
    fn the_networks_around_can_be_read() {
        let (tell, told) = channel();
        let air = watch_air(move |around| tell.send(around).unwrap_or(()));
        let Ok(around) = told.recv_timeout(Duration::from_secs(5)) else { return println!("no Wi-Fi here") };
        println!("{} networks, hidden: {}", around.list.len(), around.hidden);
        assert!(around.list.iter().filter(|one| one.on).count() <= 1);
        assert!(around.list.iter().all(|one| !one.id.is_empty() && (1..=4).contains(&one.bars)));
        assert_eq!((around.joining, around.failed), (None, None));
        air.look();
    }

    /// As the dock does it once somebody clicks a known network. The computer is offline for a moment.
    #[test]
    #[ignore = "joins the network this computer is in once more"]
    fn the_network_in_use_can_be_joined_again() {
        let (tell, told) = channel();
        let air = watch_air(move |around| tell.send(around).unwrap_or(()));
        let next = || told.recv_timeout(Duration::from_secs(20)).expect("Windows says how it went");
        let is_on = |around: &Around| around.list.iter().find(|one| one.on && one.known.is_some()).cloned();
        let mut around = next();
        while is_on(&around).is_none() {
            around = next();
        }
        let network = is_on(&around).unwrap();
        air.join(network.clone(), None);
        let start = std::time::Instant::now();
        let mut began = false;
        loop {
            around = next();
            assert_eq!(around.failed, None);
            began |= around.joining.as_ref() == Some(&network.id);
            if began && around.joining.is_none() && is_on(&around).is_some_and(|one| one.id == network.id) {
                break println!("joined after {:.1} s", start.elapsed().as_secs_f32());
            }
        }
    }
}
