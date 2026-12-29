//! Which apps keep the computer busy. One question to Windows tells of every process, but
//! takes a few milliseconds: it is asked on a thread of its own, only when told to.

use std::{
    cmp::Reverse,
    collections::HashMap,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation},
    Win32::{Foundation::STATUS_INFO_LENGTH_MISMATCH, System::WindowsProgramming::SYSTEM_PROCESS_INFORMATION},
};

use crate::{
    programs::{Program, name_of, program},
    watch::Watch,
};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Load {
    pub name: String,
    /// Where it lies, and how Windows knows it, as far as it may be asked.
    pub exe: String,
    pub app_id: Option<String>,
    /// Part of the whole processor, from 0 to 1.
    pub cpu: f32,
    /// Bytes nobody else uses.
    pub ram: u64,
}

/// The heaviest first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Busy {
    pub cpu: Vec<Load>,
    pub ram: Vec<Load>,
}

/// So many of each are told.
pub const MOST: usize = 4;

struct Process {
    pid: u32,
    /// When it began: numbers are used again.
    began: i64,
    image: String,
    /// How long it worked, in ticks of 100 ns.
    ran: i64,
    ram: u64,
}

/// Ticks of each process, known by its number and when it began.
type Ran = HashMap<(u32, i64), i64>;

pub struct Looks {
    buffer: Vec<u64>,
    /// What the user calls each program, and what it is.
    names: HashMap<String, (String, Program)>,
    /// How long each process had worked at the last look.
    before: Option<(Instant, Ran)>,
}

/// `on` hears nothing useful after the first look, as it has nothing to compare with.
pub fn watch_busy(on: impl Fn(Busy) + Send + 'static) -> Watch<Looks> {
    let make = |_: &_| Ok(Looks { buffer: vec![0; 64 * 1024], names: HashMap::new(), before: None });
    Watch::new("busy", Duration::ZERO, make, Looks::look, on)
}

impl Looks {
    fn look(&mut self) -> Busy {
        let (now, all) = (Instant::now(), processes(&mut self.buffer));
        let ran = all.iter().map(|one| ((one.pid, one.began), one.ran)).collect();
        let Some((at, had)) = self.before.replace((now, ran)) else { return Busy::default() };
        let cores = thread::available_parallelism().map_or(1, usize::from) as f32;
        let ticks = now.duration_since(at).as_secs_f32().max(0.05) * 1e7 * cores;
        // An app may have many processes.
        let mut apps: HashMap<&str, (u32, Load)> = HashMap::new();
        for one in &all {
            let new = one.ran - had.get(&(one.pid, one.began)).copied().unwrap_or(one.ran);
            let (_, load) = apps.entry(&one.image).or_insert_with(|| (one.pid, Load::default()));
            load.cpu += (new.max(0) as f32 / ticks).min(1.0);
            load.ram += one.ram;
        }
        let mut apps: Vec<_> = apps.into_iter().collect();
        let mut first = |apps: &[(&str, (u32, Load))]| -> Vec<Load> {
            let named = apps.iter().take(MOST).map(|(image, (pid, load))| {
                let named = self.names.entry((*image).into()).or_insert_with(|| named(image, *pid));
                let (name, Program { exe, app_id }) = named;
                Load { name: name.clone(), exe: exe.clone(), app_id: app_id.clone(), ..*load }
            });
            named.collect()
        };
        apps.sort_by(|(_, a), (_, b)| b.1.cpu.total_cmp(&a.1.cpu));
        let cpu = first(&apps);
        apps.sort_by_key(|(_, (_, load))| Reverse(load.ram));
        Busy { cpu, ram: first(&apps) }
    }
}

/// The name an app gives itself, or that of its file: some may not be asked.
fn named(image: &str, pid: u32) -> (String, Program) {
    let program = program(pid);
    let name = name_of(program.app_id.as_deref(), &program.exe);
    let name = if name.is_empty() { image.strip_suffix(".exe").unwrap_or(image).into() } else { name };
    (name, program)
}

fn processes(buffer: &mut Vec<u64>) -> Vec<Process> {
    loop {
        let (size, mut needs) = (size_of_val(&buffer[..]) as u32, 0);
        // SAFETY: The buffer is as large as said, and aligned for what comes.
        let result =
            unsafe { NtQuerySystemInformation(SystemProcessInformation, buffer.as_mut_ptr().cast(), size, &mut needs) };
        if result == STATUS_INFO_LENGTH_MISMATCH && size < 64 << 20 {
            buffer.resize((needs as usize / 8 + 8192).max(buffer.len() * 2), 0);
        } else if result.is_ok() {
            break;
        } else {
            return Vec::new();
        }
    }
    let (mut all, mut at) = (Vec::new(), buffer.as_ptr().cast::<u8>());
    loop {
        // SAFETY: Windows filled the buffer with one entry after another, each telling how
        // far the next one is; the names lie in the buffer, too.
        let (one, image) = unsafe {
            let one = &*at.cast::<SYSTEM_PROCESS_INFORMATION>();
            let (name, long) = (one.ImageName.Buffer.0, usize::from(one.ImageName.Length) / 2);
            let units: &[u16] = if name.is_null() { &[] } else { std::slice::from_raw_parts(name, long) };
            (one, String::from_utf16_lossy(units))
        };
        // Private bytes, two counts, cycles, when it began, and its times.
        let word = |n: usize| i64::from_le_bytes(std::array::from_fn(|i| one.Reserved1[n * 8 + i]));
        let pid = one.UniqueProcessId.0 as usize as u32;
        // The first one only waits.
        if pid != 0 {
            all.push(Process { pid, began: word(3), image, ran: word(4) + word(5), ram: word(0).max(0) as u64 });
        }
        if one.NextEntryOffset == 0 {
            return all;
        }
        // SAFETY: As above.
        at = unsafe { at.add(one.NextEntryOffset as usize) };
    }
}

#[cfg(test)]
mod tests {
    use std::{hint::black_box, sync::mpsc::channel};

    use super::*;

    #[test]
    fn who_works_hard_comes_first() {
        let (tell, told) = channel();
        let watch = watch_busy(move |busy| tell.send(busy).unwrap_or(()));
        assert_eq!(told.recv_timeout(Duration::from_secs(5)), Ok(Busy::default()));
        let start = Instant::now();
        while start.elapsed() < Duration::from_millis(400) {
            black_box(start);
        }
        watch.look();
        let busy = told.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(busy.cpu.len() == MOST && busy.cpu.iter().all(|load| !load.name.is_empty() && load.cpu <= 1.0));
        assert!(busy.cpu.is_sorted_by(|a, b| a.cpu >= b.cpu) && busy.cpu[0].cpu > 0.01);
        assert!(busy.ram.is_sorted_by(|a, b| a.ram >= b.ram) && busy.ram[0].ram > 10 << 20);
    }

    #[test]
    fn this_program_is_among_them() {
        let all = processes(&mut vec![0; 8]);
        let own = all.iter().find(|one| one.pid == std::process::id()).unwrap();
        assert!(own.image.starts_with("dock_system") && own.ram > 1 << 20 && own.began > 0);
    }
}
