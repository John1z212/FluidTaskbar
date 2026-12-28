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
    core::{Error, Owned, PWSTR, Result},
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
    #[test]
    fn the_user_has_a_name() {
        let name = super::user_name();
        assert!(!name.is_empty() && !name.contains('\0'));
    }
}
