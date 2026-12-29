//! `--stats`: what the dock costs, second by second.

use std::{
    fmt::Write as _,
    fs, io,
    mem::{size_of, take},
    path::PathBuf,
    time::{Duration, Instant},
};

use dock_core::stats::{FrameStats, OnScreen};
use windows::Win32::{
    Foundation::FILETIME,
    System::{ProcessStatus::*, Threading::*},
};

use crate::bar::Frame;

/// What happened in one second.
#[derive(Clone, Copy, Debug, Default)]
struct Second {
    frames: u32,
    /// The longest time between two frames, in milliseconds.
    slowest: f32,
    /// Percent of the time the graphics card drew the bar.
    gpu: f32,
    /// New pictures of the screen behind the dock.
    pictures: u32,
    /// Percent of the whole machine.
    cpu: f32,
    /// Private memory.
    mb: f32,
    handles: u32,
    /// See `OnScreen`.
    late: u32,
    lost: u32,
}

pub struct Recorder {
    file: PathBuf,
    frames: FrameStats,
    shown: OnScreen,
    now: Second,
    seconds: Vec<Second>,
    ticked: Instant,
    cpu: Duration,
}

impl Recorder {
    pub fn new(file: PathBuf) -> Self {
        let (frames, shown, now) = Default::default();
        Self { file, frames, shown, now, seconds: Vec::new(), ticked: Instant::now(), cpu: cpu_time() }
    }

    pub fn frame(&mut self, Frame { interval, drawn }: &Frame) {
        self.now.frames += 1;
        let interval = interval.map(|i| i.as_secs_f32() * 1000.0);
        self.now.slowest = self.now.slowest.max(interval.unwrap_or(0.0));
        self.frames.push(interval, drawn.gpu_ms);
        self.now.gpu += drawn.gpu_ms.unwrap_or(0.0) / 10.0;
        if let Some((frame, beat)) = drawn.shown {
            let (late, lost) = (self.shown.late, self.shown.lost);
            self.shown.push(frame, beat);
            self.now.late += self.shown.late - late;
            self.now.lost += self.shown.lost - lost;
        }
    }

    pub fn picture(&mut self) {
        self.now.pictures += 1;
    }

    /// Call once a second.
    pub fn tick(&mut self) {
        let (cpu, elapsed) = (cpu_time(), self.ticked.elapsed());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        self.now.cpu = (cpu - self.cpu).as_secs_f32() / elapsed.as_secs_f32() / cores as f32 * 100.0;
        (self.now.mb, self.now.handles) = size();
        self.seconds.push(take(&mut self.now));
        (self.cpu, self.ticked) = (cpu, Instant::now());
        // A long run may end with the computer being shut down.
        if self.seconds.len().is_multiple_of(60) {
            let _ = self.save();
        }
    }

    pub fn save(&self) -> io::Result<()> {
        fs::write(&self.file, self.report())
    }

    fn report(&self) -> String {
        let (s, on) = (self.frames.summary(), &self.shown);
        let mut out = format!(
            "{{\n\"frames\": {}, \"p50\": {:.3}, \"p95\": {:.3}, \"max\": {:.3}, \"gpu_p95\": {:.3},\n\"even\": {}, \"late\": {}, \"lost\": {},\n\"seconds\": [\n",
            s.frames, s.p50, s.p95, s.max, s.gpu_p95, on.even, on.late, on.lost
        );
        for (i, s) in self.seconds.iter().enumerate() {
            let comma = if i + 1 < self.seconds.len() { "," } else { "" };
            let _ = writeln!(
                out,
                "{{\"frames\": {}, \"slowest\": {:.1}, \"pictures\": {}, \"cpu\": {:.3}, \"gpu\": {:.2}, \"mb\": {:.2}, \"handles\": {}, \"late\": {}, \"lost\": {}}}{comma}",
                s.frames, s.slowest, s.pictures, s.cpu, s.gpu, s.mb, s.handles, s.late, s.lost
            );
        }
        out + "]\n}\n"
    }
}

/// Processor time this program has used so far.
pub fn cpu_time() -> Duration {
    let mut t = [FILETIME::default(); 4];
    let [created, ended, kernel, user] = &mut t;
    // SAFETY: Valid outputs, and the handle of this process needs no closing.
    let _ = unsafe { GetProcessTimes(GetCurrentProcess(), created, ended, kernel, user) };
    let ticks = |t: &FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
    Duration::from_nanos((ticks(&t[2]) + ticks(&t[3])) * 100)
}

/// Private memory in MB, and open handles.
pub fn size() -> (f32, u32) {
    let mut memory = PROCESS_MEMORY_COUNTERS_EX::default();
    let (bytes, mut handles) = (size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32, 0);
    // SAFETY: The extended structure starts with the plain one and its size is given, which is
    // how Windows tells them apart.
    unsafe {
        let _ = GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut memory).cast::<PROCESS_MEMORY_COUNTERS>(), bytes);
        let _ = GetProcessHandleCount(GetCurrentProcess(), &mut handles);
    }
    (memory.PrivateUsage as f32 / 1_048_576.0, handles)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_is_what_the_tools_read() {
        let mut recorder = Recorder::new(PathBuf::new());
        let drawn = dock_render::Drawn { gpu_ms: Some(2.0), shown: None };
        recorder.frame(&Frame { interval: Some(Duration::from_millis(7)), drawn });
        recorder.picture();
        recorder.tick();
        recorder.tick();
        let report = recorder.report();
        assert!(
            report.starts_with("{\n\"frames\": 1, \"p50\": 7.000, \"p95\": 7.000, \"max\": 7.000, \"gpu_p95\": 2.000,")
        );
        assert!(
            report.contains("{\"frames\": 1, \"slowest\": 7.0, \"pictures\": 1, \"cpu\": ")
                && report.contains("\"gpu\": 0.20,")
        );
        assert_eq!((report.matches("},\n").count(), report.ends_with("}\n]\n}\n")), (1, true));
        assert!(size().0 > 0.1 && size().1 > 0);
    }
}
