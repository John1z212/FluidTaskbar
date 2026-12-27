//! The brightness of the screen of a laptop.

use windows::{
    Win32::{
        Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE},
        Storage::FileSystem::{CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING},
        System::IO::DeviceIoControl,
    },
    core::{Owned, Result, w},
};

/// Of ntddvdeo.h: which levels there are, which one is set, and setting one.
const LEVELS: u32 = 0x0023_0494;
const GET: u32 = 0x0023_0498;
const SET: u32 = 0x0023_049C;
/// On the battery and plugged in.
const BOTH: u8 = 3;

/// The panel of a laptop. There is none on other computers.
pub struct Brightness {
    screen: Owned<HANDLE>,
    /// In percent.
    levels: Vec<u8>,
}

impl Brightness {
    pub fn new() -> Option<Self> {
        let (access, share) = ((GENERIC_READ | GENERIC_WRITE).0, FILE_SHARE_READ | FILE_SHARE_WRITE);
        // SAFETY: A plain call; `Owned` closes the handle.
        let screen = unsafe {
            Owned::new(
                CreateFileW(w!("\\\\.\\LCD"), access, share, None, OPEN_EXISTING, Default::default(), None).ok()?,
            )
        };
        let mut own = Self { screen, levels: vec![0; 256] };
        let mut levels = [0; 256];
        let count = own.ask(LEVELS, &[], &mut levels).ok()?;
        own.levels = levels[..count.min(256)].to_vec();
        (own.levels.len() > 1).then_some(own)
    }

    fn ask(&self, what: u32, give: &[u8], take: &mut [u8]) -> Result<usize> {
        let mut got = 0;
        let (from, to) = (give.as_ptr().cast(), take.as_mut_ptr().cast());
        let (give, take) = (give.len() as u32, take.len() as u32);
        // SAFETY: Both buffers are as long as said.
        unsafe { DeviceIoControl(*self.screen, what, Some(from), give, Some(to), take, Some(&mut got), None)? };
        Ok(got as usize)
    }

    /// In percent.
    pub fn get(&self) -> Option<u8> {
        let mut now = [0; 3];
        self.ask(GET, &[], &mut now).ok()?;
        // Policy, plugged in, on the battery.
        Some(if now[0] == 1 { now[2] } else { now[1] })
    }

    /// Sets the level nearest to this.
    pub fn set(&self, percent: u8) -> Result<()> {
        let level = nearest(&self.levels, percent);
        self.ask(SET, &[BOTH, level, level], &mut []).map(drop)
    }
}

fn nearest(levels: &[u8], percent: u8) -> u8 {
    levels.iter().copied().min_by_key(|level| (level.abs_diff(percent), *level)).unwrap_or(percent)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_level_is_taken() {
        let near = |percent| nearest(&[100, 0, 10, 50], percent);
        assert_eq!([near(0), near(4), near(6), near(31), near(99), near(30)], [0, 0, 10, 50, 100, 10]);
        assert_eq!(nearest(&[], 7), 7);
    }

    #[test]
    fn it_can_be_read_and_set() {
        let Some(light) = Brightness::new() else { return println!("no such screen here") };
        let Some(now) = light.get() else { return };
        assert!(now <= 100 && light.set(now).is_ok());
        assert_eq!(light.get(), Some(now));
    }
}
