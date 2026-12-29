//! Which programs run, and what they are called.

use std::{mem::size_of, path::Path};

use windows::{
    Win32::{
        Foundation::{ERROR_SUCCESS, HANDLE},
        Storage::{FileSystem::*, Packaging::Appx::GetApplicationUserModelId},
        System::{Com::CoTaskMemFree, Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
        UI::Shell::{IShellItem, SHCreateItemFromParsingName, SIGDN_NORMALDISPLAY},
    },
    core::{HSTRING, Owned, PCWSTR, PWSTR},
};

/// Whether this user runs a program whose file name is `wanted`.
pub fn any_runs(mut wanted: impl FnMut(&str) -> bool) -> bool {
    // Services of the same name run for everyone, in a session of their own.
    let session = |pid| {
        let mut id = 0;
        // SAFETY: A valid output.
        unsafe { ProcessIdToSessionId(pid, &mut id) }.ok().map(|()| id)
    };
    let own = session(std::process::id());
    // SAFETY: The list is owned here, and the entry carries its size.
    unsafe {
        let Ok(all) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let all: Owned<HANDLE> = Owned::new(all);
        let mut entry = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(*all, &mut entry).is_ok();
        while more {
            let name = PCWSTR(entry.szExeFile.as_ptr()).to_string().unwrap_or_default();
            if wanted(&name) && session(entry.th32ProcessID) == own {
                return true;
            }
            more = Process32NextW(*all, &mut entry).is_ok();
        }
    }
    false
}

/// Empty where Windows does not tell.
#[derive(Debug, Default)]
pub struct Program {
    pub exe: String,
    pub app_id: Option<String>,
}

pub fn program(pid: u32) -> Program {
    let mut found = Program::default();
    let (mut path, mut len) = ([0; 1024], 1024);
    let (mut id, mut id_len) = ([0; 512], 512);
    // SAFETY: Valid outputs of the given sizes; `Owned` closes the handle.
    unsafe {
        let Ok(process) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return found };
        let process: Owned<HANDLE> = Owned::new(process);
        if QueryFullProcessImageNameW(*process, PROCESS_NAME_WIN32, PWSTR(path.as_mut_ptr()), &mut len).is_ok() {
            found.exe = String::from_utf16_lossy(&path[..len as usize]);
        }
        if GetApplicationUserModelId(*process, &mut id_len, Some(PWSTR(id.as_mut_ptr()))) == ERROR_SUCCESS {
            found.app_id = Some(String::from_utf16_lossy(&id[..id_len.saturating_sub(1) as usize]));
        }
    }
    found
}

/// What the user calls it.
pub fn name_of(app_id: Option<&str>, exe: &str) -> String {
    let stem = || Path::new(exe).file_stem().map(|stem| stem.to_string_lossy().into_owned());
    app_id.and_then(app_name).or_else(|| description(exe)).or_else(stem).unwrap_or_default()
}

/// The name under which Start knows an app.
pub(crate) fn app_name(id: &str) -> Option<String> {
    // SAFETY: A plain call with a text that outlives it.
    let item = unsafe { SHCreateItemFromParsingName(&HSTRING::from(format!("shell:AppsFolder\\{id}")), None) };
    display_name(&item.ok()?)
}

pub fn display_name(item: &IShellItem) -> Option<String> {
    // SAFETY: The name is ours to free.
    unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(|name| take(name)) }
}

/// Copies a text that Windows made for us, and frees it.
///
/// # Safety
/// `text` is null or one to be freed with `CoTaskMemFree`.
pub(crate) unsafe fn take(text: PWSTR) -> String {
    if text.is_null() {
        return String::new();
    }
    // SAFETY: As promised.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast()));
        copy
    }
}

/// The name a program gives itself.
fn description(exe: &str) -> Option<String> {
    let path = HSTRING::from(exe);
    // SAFETY: `data` has the size Windows asked for, and what points into it is read before
    // it goes.
    unsafe {
        let size = GetFileVersionInfoSizeW(&path, None);
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(&path, None, size, data.as_mut_ptr().cast()).ok()?;
        let query = |what: &str| {
            let (mut at, mut len) = (std::ptr::null_mut(), 0);
            let found = VerQueryValueW(data.as_ptr().cast(), &HSTRING::from(what), &mut at, &mut len).as_bool();
            (found && len > 0).then_some((at, len))
        };
        let (languages, _) = query("\\VarFileInfo\\Translation").filter(|(_, len)| *len >= 4)?;
        let [language, page] = languages.cast::<[u16; 2]>().read_unaligned();
        let (text, _) = query(&format!("\\StringFileInfo\\{language:04x}{page:04x}\\FileDescription"))?;
        PCWSTR(text.cast()).to_string().ok().map(|text| text.trim().to_string()).filter(|text| !text.is_empty())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn this_program_runs_and_others_do_not() {
        let own = std::env::current_exe().unwrap().file_name().unwrap().to_string_lossy().into_owned();
        assert!(any_runs(|name| name == own));
        assert!(!any_runs(|name| name == "no such program.exe"));
        assert!(!any_runs(|name| name.eq_ignore_ascii_case("services.exe")), "that one serves everyone");
    }

    #[test]
    fn a_program_tells_its_name() {
        assert_eq!(name_of(None, "C:\\Windows\\explorer.exe"), "Windows Explorer");
        assert_eq!(name_of(None, "C:\\no\\Tool.exe"), "Tool");
        assert_eq!(program(std::process::id()).exe, std::env::current_exe().unwrap().to_string_lossy());
        assert_eq!(program(0).exe, "");
    }
}
