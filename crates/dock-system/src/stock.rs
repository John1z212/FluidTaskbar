//! How full the disks are, and what is in the recycle bin. Windows may take its time for
//! both, so nothing here is for the thread that draws.

use std::{collections::HashSet, fs, mem::size_of};

use windows::{
    Win32::{
        Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW},
        UI::Shell::{SHEmptyRecycleBinW, SHQUERYRBINFO, SHQueryRecycleBinW},
    },
    core::{HSTRING, PCWSTR},
};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Disk {
    /// Such as 'C'.
    pub letter: char,
    /// Empty if nobody named it.
    pub name: String,
    /// Bytes.
    pub free: u64,
    pub all: u64,
}

const REMOVABLE: u32 = 2;
const FIXED: u32 = 3;

pub fn disks() -> Vec<Disk> {
    // SAFETY: Takes nothing.
    let drives = unsafe { GetLogicalDrives() };
    (0..26u8).filter(|n| drives >> n & 1 == 1).filter_map(|n| disk(char::from(b'A' + n))).collect()
}

/// `None` for what is far away or empty: asking those can take half a minute.
fn disk(letter: char) -> Option<Disk> {
    let root = HSTRING::from(format!("{letter}:\\"));
    let (mut free, mut all, mut name) = (0, 0, [0; 64]);
    // SAFETY: Valid outputs of the sizes given.
    unsafe {
        if ![REMOVABLE, FIXED].contains(&GetDriveTypeW(&root)) {
            return None;
        }
        GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut all), None).ok()?;
        let _ = GetVolumeInformationW(&root, Some(&mut name), None, None, None, None);
    }
    let name = name.split(|unit| *unit == 0).next().unwrap_or_default();
    Some(Disk { letter, name: String::from_utf16_lossy(name), free, all })
}

/// How many things lie in the bins of these disks. Next to each lies a small file that says
/// where it came from; to count those is a hundred times quicker than to ask Windows.
pub fn thrown(disks: &[Disk]) -> u64 {
    let users = disks.iter().filter_map(|disk| fs::read_dir(format!("{}:\\$Recycle.Bin", disk.letter)).ok());
    // Those of other users cannot be opened.
    let own = users.flatten().flatten().filter_map(|user| fs::read_dir(user.path()).ok());
    let count = |files: fs::ReadDir| {
        let names: HashSet<String> = files.flatten().map(|f| f.file_name().to_string_lossy().into_owned()).collect();
        // Some were left behind without the thing itself.
        let whole = |name: &&str| names.contains(&format!("$R{name}"));
        names.iter().filter_map(|name| name.strip_prefix("$I")).filter(whole).count() as u64
    };
    own.map(count).sum()
}

/// How many bytes the bin holds. Windows opens every file for it.
pub fn weigh_bin() -> Option<u64> {
    let mut about = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
    // SAFETY: The structure carries its size. No name means every disk.
    unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut about) }.ok().map(|()| about.i64Size.max(0) as u64)
}

/// Windows asks the user first. Returns once that is over. The calling thread needs COM.
pub fn empty_bin() {
    // SAFETY: A plain call. Refused by the user or empty already: both are fine.
    let _ = unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), 0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disks_and_bin_are_as_windows_says() {
        let disks = disks();
        let system = std::env::var("SystemDrive").unwrap();
        assert!(disks.iter().any(|disk| system.starts_with(disk.letter)));
        assert!(disks.iter().all(|disk| disk.free <= disk.all && disk.all > 0));
        let mut about = SHQUERYRBINFO { cbSize: size_of::<SHQUERYRBINFO>() as u32, ..Default::default() };
        // SAFETY: As above.
        unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut about) }.unwrap();
        assert_eq!(thrown(&disks), about.i64NumItems as u64);
    }
}
