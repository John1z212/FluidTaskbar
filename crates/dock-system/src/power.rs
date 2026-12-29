//! Turning the computer off and the like, and whose computer it is.

use windows::{
    Win32::{
        Foundation::{HANDLE, LUID},
        Security::{
            AdjustTokenPrivileges,
            Authentication::Identity::{GetUserNameExW, NameDisplay},
            LUID_AND_ATTRIBUTES, LookupPrivilegeValueW, SE_PRIVILEGE_ENABLED, SE_SHUTDOWN_NAME,
            TOKEN_ADJUST_PRIVILEGES, TOKEN_PRIVILEGES, TOKEN_QUERY,
        },
        System::{
            Power::*,
            Shutdown::*,
            Threading::{GetCurrentProcess, OpenProcessToken},
            WindowsProgramming::GetUserNameW,
        },
    },
    core::{Error, GUID, Owned, PWSTR, Result},
};

use crate::{home::is_test_copy, log};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Power {
    Lock,
    SignOut,
    Sleep,
    Hibernate,
    Restart,
    ShutDown,
}

/// Does it the ordinary way: an app with unsaved work can still ask.
pub fn power(what: Power) -> Result<()> {
    if is_test_copy() {
        log!("power: a test copy leaves out {what:?}");
        return Ok(());
    }
    let why = SHTDN_REASON_MAJOR_OTHER | SHTDN_REASON_FLAG_PLANNED;
    // SAFETY: Plain calls without pointers.
    unsafe {
        match what {
            Power::Lock => LockWorkStation(),
            Power::SignOut => ExitWindowsEx(EWX_LOGOFF, why),
            Power::Sleep | Power::Hibernate => {
                allow_shutdown()?;
                SetSuspendState(what == Power::Hibernate, false, false).then_some(()).ok_or_else(Error::from_thread)
            }
            Power::Restart => allow_shutdown().and_then(|()| ExitWindowsEx(EWX_REBOOT, why)),
            // As Windows does it, so that the next start is quick.
            Power::ShutDown => allow_shutdown().and_then(|()| ExitWindowsEx(EWX_SHUTDOWN | EWX_HYBRID_SHUTDOWN, why)),
        }
    }
}

/// Whether the computer can sleep, and whether it can hibernate.
pub fn can_rest() -> (bool, bool) {
    let mut can = SYSTEM_POWER_CAPABILITIES::default();
    // SAFETY: A valid output.
    let known = unsafe { GetPwrCapabilities(&mut can) };
    (known && (can.SystemS3 || can.AoAc), known && can.SystemS4 && can.HiberFilePresent)
}

/// Keeps the computer and its screen from falling asleep by themselves, as long as this
/// thread lives.
pub fn keep_awake(on: bool) {
    let how = if on { ES_SYSTEM_REQUIRED | ES_DISPLAY_REQUIRED } else { EXECUTION_STATE::default() };
    // SAFETY: A plain call.
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | how) };
}

/// What the computer cares for most: how long the battery lasts, how fast it is, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Saving,
    Balanced,
    Fast,
}

impl Mode {
    const ALL: [(Self, GUID); 3] = [
        (Self::Saving, GUID::from_u128(0x961cc777_2547_4f9d_8174_7d86181b8a7a)),
        (Self::Balanced, GUID::zeroed()),
        (Self::Fast, GUID::from_u128(0xded574b5_45a0_4f42_8737_46345c09c238)),
    ];

    /// The one that follows, round and round.
    pub fn next(self) -> Self {
        Self::ALL[(self as usize + 1) % Self::ALL.len()].0
    }
}

// Not documented, though the settings of Windows have used them since Windows 10.
#[link(name = "powrprof", kind = "raw-dylib")]
unsafe extern "system" {
    fn PowerGetEffectiveOverlayScheme(scheme: *mut GUID) -> u32;
    fn PowerSetActiveOverlayScheme(scheme: *const GUID) -> u32;
}

/// `None` if the computer is in none of them.
pub fn mode() -> Option<Mode> {
    let mut now = GUID::zeroed();
    // SAFETY: A valid output.
    let known = unsafe { PowerGetEffectiveOverlayScheme(&mut now) } == 0;
    Mode::ALL.into_iter().find(|(_, scheme)| known && *scheme == now).map(|(mode, _)| mode)
}

pub fn set_mode(mode: Mode) {
    // SAFETY: The number outlives the call.
    let failed = unsafe { PowerSetActiveOverlayScheme(&Mode::ALL[mode as usize].1) };
    if failed != 0 {
        log!("power: the mode could not be changed: {failed}");
    }
}

/// Every user may turn the computer off, but a program has to say that it wants to.
fn allow_shutdown() -> Result<()> {
    let (mut token, mut id) = (HANDLE::default(), LUID::default());
    // SAFETY: Valid outputs; `Owned` closes the token.
    unsafe {
        OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id)?;
        let right = LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED };
        let rights = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [right] };
        AdjustTokenPrivileges(*token, false, Some(&rights), 0, None, None)
    }
}

/// The name people know the user by, or else the one they sign in with.
pub fn user_name() -> String {
    let (mut name, mut len) = ([0; 256], 256);
    // SAFETY: Both write at most `len` letters; the second counts the zero at the end.
    unsafe {
        if !GetUserNameExW(NameDisplay, Some(PWSTR(name.as_mut_ptr())), &mut len) || len == 0 {
            len = 256;
            len = GetUserNameW(Some(PWSTR(name.as_mut_ptr())), &mut len).map_or(0, |()| len.saturating_sub(1));
        }
    }
    String::from_utf16_lossy(&name[..len as usize])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_modes_go_round_and_windows_takes_the_one_it_has() {
        let all = [Mode::Saving, Mode::Balanced, Mode::Fast];
        assert_eq!(all.map(Mode::next), [Mode::Balanced, Mode::Fast, Mode::Saving]);
        assert!(all.iter().enumerate().all(|(n, mode)| Mode::ALL[n].0 == *mode));
        if let Some(now) = mode() {
            set_mode(now);
            assert_eq!(mode(), Some(now));
        }
    }

    #[test]
    fn the_user_has_a_name() {
        let name = user_name();
        assert!(!name.is_empty() && !name.contains('\0'));
    }
}
