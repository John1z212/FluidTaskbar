//! Windows' own "do not disturb". There is no documented way to ask for it or set it; its
//! settings page uses this, unchanged since Windows 10.

use windows::{
    Win32::System::Com::{CLSCTX_ALL, CoCreateInstance},
    core::{GUID, HRESULT, HSTRING, IUnknown, IUnknown_Vtbl, PCWSTR, PWSTR, Result, interface, w},
};

use crate::programs::take;

const SETTINGS: GUID = GUID::from_u128(0xf53321fa_34f8_4b7f_b9a3_361877cb94cf);
const EVERYTHING: &str = "Microsoft.QuietHoursProfile.Unrestricted";
const IMPORTANT: PCWSTR = w!("Microsoft.QuietHoursProfile.PriorityOnly");

#[interface("6bff4732-81ec-4ffb-ae67-b6c1bc29631f")]
unsafe trait IQuietHoursSettings: IUnknown {
    unsafe fn profile(&self, name: *mut PWSTR) -> HRESULT;
    unsafe fn set_profile(&self, name: PCWSTR) -> HRESULT;
}

fn settings() -> Result<IQuietHoursSettings> {
    // SAFETY: A plain call; the interface is asked for by its number.
    unsafe { CoCreateInstance(&SETTINGS, None, CLSCTX_ALL) }
}

/// Whether notifications stay silent now. The calling thread needs COM.
pub fn is_quiet() -> Option<bool> {
    let mut name = PWSTR::null();
    // SAFETY: A valid output; the text is ours to free.
    let name = unsafe {
        settings().ok()?.profile(&mut name).ok().ok()?;
        take(name)
    };
    (!name.is_empty()).then(|| name != EVERYTHING)
}

/// Has notifications stay silent, or no longer. Returns whether Windows did it.
pub fn set_quiet(on: bool) -> bool {
    let all = HSTRING::from(EVERYTHING);
    let name = if on { IMPORTANT } else { PCWSTR(all.as_ptr()) };
    // SAFETY: The text outlives the call.
    settings().is_ok_and(|settings| unsafe { settings.set_profile(name) }.is_ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::with_com;

    #[test]
    fn windows_says_whether_it_is_quiet_and_can_be_told_the_same() {
        with_com(|| {
            let was = is_quiet().unwrap();
            assert!(set_quiet(was));
            assert_eq!(is_quiet(), Some(was));
        });
    }
}
