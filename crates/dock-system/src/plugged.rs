//! Hears when something is plugged in or pulled out.

use std::{
    collections::HashMap,
    mem::offset_of,
    sync::{Mutex, PoisonError},
};

use windows::{
    Win32::{
        Devices::{DeviceAndDriverInstallation::*, Properties::DEVPROPTYPE},
        Foundation::{DEVPROPKEY, HANDLE},
        UI::WindowsAndMessaging::*,
    },
    core::{GUID, HSTRING, Result},
};

/// Everything on the USB.
const USB: GUID = GUID::from_u128(0xa5dcbf10_6530_11d2_901f_00c04fb951ed);
/// What the device calls itself, its friendly name, and what its driver calls it.
const NAMES: [DEVPROPKEY; 3] = [
    DEVPROPKEY { fmtid: GUID::from_u128(0x540b947e_8b40_45bc_a8a2_6a0b894cbda2), pid: 4 },
    DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 14 },
    DEVPROPKEY { fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0), pid: 2 },
];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plugged {
    /// Empty if it has none.
    pub name: String,
    /// Whether it came, or else went.
    pub came: bool,
}

/// Until dropped, `window` gets `WM_DEVICECHANGE`; `heard` tells what it says.
pub struct PlugWatch(HDEVNOTIFY);

impl PlugWatch {
    pub fn new(window: isize) -> Result<Self> {
        let about = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: USB,
            ..Default::default()
        };
        let window = HANDLE(window as *mut _);
        // SAFETY: Copies the structure, which carries its size.
        let hears =
            unsafe { RegisterDeviceNotificationW(window, (&raw const about).cast(), DEVICE_NOTIFY_WINDOW_HANDLE) };
        hears.map(Self)
    }
}

impl Drop for PlugWatch {
    fn drop(&mut self) {
        // SAFETY: What `new` registered.
        let _ = unsafe { UnregisterDeviceNotification(self.0) };
    }
}

/// # Safety
/// These are the parameters of a `WM_DEVICECHANGE` that Windows sent.
pub unsafe fn heard(what: u32, about: isize) -> Option<Plugged> {
    let came = what == DBT_DEVICEARRIVAL;
    let about = about as *const DEV_BROADCAST_DEVICEINTERFACE_W;
    if !came && what != DBT_DEVICEREMOVECOMPLETE || about.is_null() {
        return None;
    }
    // SAFETY: Each kind begins with its size and its number; that of this one says how long the
    // name at its end is.
    let link = unsafe {
        if (*about.cast::<DEV_BROADCAST_HDR>()).dbch_devicetype != DBT_DEVTYP_DEVICEINTERFACE {
            return None;
        }
        let name = offset_of!(DEV_BROADCAST_DEVICEINTERFACE_W, dbcc_name);
        let most = ((*about).dbcc_size as usize).saturating_sub(name) / 2;
        text(std::slice::from_raw_parts((&raw const (*about).dbcc_name).cast(), most))
    };
    /// One that is gone cannot be asked for its name.
    static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
    let mut known = KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    let (known, device) = (known.get_or_insert_default(), device(&link));
    let name = known.remove(&device).filter(|_| !came).unwrap_or_else(|| name(&device));
    if came {
        known.insert(device, name.clone());
    }
    Some(Plugged { name, came })
}

/// Up to its end.
fn text(units: &[u16]) -> String {
    String::from_utf16_lossy(units.split(|unit| *unit == 0).next().unwrap_or_default())
}

/// `\\?\USB#VID_1&PID_2#3#{...}` belongs to the device `USB\VID_1&PID_2\3`.
fn device(link: &str) -> String {
    let link = link.trim_start_matches(['\\', '?', '.']);
    link.rsplit_once("#{").map_or(link, |(device, _)| device).replace('#', "\\")
}

fn name(device: &str) -> String {
    let mut node = 0;
    // SAFETY: A valid output.
    if unsafe { CM_Locate_DevNodeW(&mut node, &HSTRING::from(device), CM_LOCATE_DEVNODE_PHANTOM) } != CR_SUCCESS {
        return String::new();
    }
    let ask = |key: &DEVPROPKEY| {
        let (mut name, mut kind) = ([0u16; 256], DEVPROPTYPE(0));
        let mut size = size_of_val(&name) as u32;
        // SAFETY: The buffer has the size given.
        let known =
            unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(name.as_mut_ptr().cast()), &mut size, 0) };
        Some(text(&name).trim().to_string()).filter(|name| known == CR_SUCCESS && !name.is_empty())
    };
    NAMES.iter().find_map(ask).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_leads_to_its_device() {
        let link = r"\\?\USB#VID_046D&PID_C52B#5&2c3#{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
        assert_eq!(device(link), r"USB\VID_046D&PID_C52B\5&2c3");
        assert_eq!(name(r"USB\VID_FFFF&PID_FFFF\none"), "");
    }

    #[test]
    fn what_comes_is_named_when_it_goes() {
        // As Windows sends it, with the name behind the rest.
        let link: Vec<u16> = r"\\?\USB#VID_FFFF&PID_FFFF#x#{0}".encode_utf16().chain([0]).collect();
        let mut words = vec![0u32; 32 + link.len()];
        let about = words.as_mut_ptr().cast::<DEV_BROADCAST_DEVICEINTERFACE_W>();
        // SAFETY: The buffer is larger than the structure and the name together.
        unsafe {
            (*about).dbcc_size = (size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() + 2 * link.len()) as u32;
            (*about).dbcc_devicetype = DBT_DEVTYP_DEVICEINTERFACE.0;
            (&raw mut (*about).dbcc_name).cast::<u16>().copy_from_nonoverlapping(link.as_ptr(), link.len());
            let at = about as isize;
            let told = |what| heard(what, at).map(|plugged| plugged.came);
            assert_eq!(
                [told(DBT_DEVICEARRIVAL), told(DBT_DEVICEREMOVECOMPLETE), told(7)],
                [Some(true), Some(false), None]
            );
            (*about).dbcc_devicetype = 2;
            assert_eq!((told(DBT_DEVICEARRIVAL), heard(DBT_DEVICEARRIVAL, 0)), (None, None));
        }
    }
}
