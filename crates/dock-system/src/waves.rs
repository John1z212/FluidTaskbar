//! Hears what the computer plays, for the columns that dance to it. While all is silent it
//! only looks now and then, and holds nothing that would keep the computer awake.

use std::{
    ptr::null_mut,
    slice::from_raw_parts,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use dock_core::waves::{COLUMNS, Waves};
use windows::{
    Win32::{
        Foundation::E_NOTIMPL,
        Media::Audio::{Endpoints::IAudioMeterInformation, *},
        System::Com::{CLSCTX_ALL, COINIT_MULTITHREADED, CoInitializeEx, CoTaskMemFree},
    },
    core::Result,
};

use crate::{
    log,
    sound::{devices, id_of, player},
};

/// Thirty times a second.
const EACH: Duration = Duration::from_millis(33);
/// How often it looks whether anything is heard again.
const LOOKS: Duration = Duration::from_millis(400);
/// So long it is silent before it stops to listen.
const SILENT: Duration = Duration::from_secs(2);
/// Another device may be the usual one after this long.
const CHECKS: Duration = Duration::from_secs(3);
/// What is held back while nobody asks for it, in ticks of 100 ns.
const HELD: i64 = 2_000_000;
/// Quieter than this is silence.
const HEARD: f32 = 0.0008;

/// Listens on a thread of its own until dropped.
pub struct WaveWatch(Arc<AtomicBool>);

impl WaveWatch {
    /// `on` hears on that thread how high the columns stand, whenever that is another way.
    pub fn new(on: impl Fn([f32; COLUMNS]) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let run = move || {
            // SAFETY: Concerns only this thread, for its whole life.
            let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
            while !stopped.load(Relaxed) {
                // The device went away, or there is none.
                if follow(&stopped, &on).is_err() {
                    thread::sleep(LOOKS);
                }
            }
        };
        if let Err(e) = thread::Builder::new().name("waves".into()).spawn(run) {
            log!("waves: no thread for it: {e}");
        }
        Self(stop)
    }
}

impl Drop for WaveWatch {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

/// Until another device is the usual one.
fn follow(stopped: &AtomicBool, on: &dyn Fn([f32; COLUMNS])) -> Result<()> {
    let all = devices()?;
    let device = player(&all)?;
    let id = id_of(&device)?;
    let mut checked = Instant::now();
    let mut ends = || {
        let checks = checked.elapsed() > CHECKS;
        if checks {
            checked = Instant::now();
        }
        stopped.load(Relaxed) || checks && player(&all).and_then(|now| id_of(&now)).ok().as_ref() != Some(&id)
    };
    // SAFETY: Plain COM call.
    let meter: IAudioMeterInformation = unsafe { device.Activate(CLSCTX_ALL, None)? };
    while !ends() {
        // SAFETY: Plain COM call.
        if unsafe { meter.GetPeakValue() }? > HEARD {
            let heard = listen(&device, &mut ends, on);
            on([0.0; COLUMNS]);
            heard?;
        } else {
            thread::sleep(LOOKS);
        }
    }
    Ok(())
}

/// A stream of what a device plays. Without one the computer may fall asleep.
struct Stream(IAudioClient);

impl Drop for Stream {
    fn drop(&mut self) {
        // SAFETY: Plain COM call.
        let _ = unsafe { self.0.Stop() };
    }
}

/// Until it is silent.
fn listen(device: &IMMDevice, ends: &mut dyn FnMut() -> bool, on: &dyn Fn([f32; COLUMNS])) -> Result<()> {
    // SAFETY: Plain COM calls; the format is freed once it was read.
    let (_stream, capture, channels, rate) = unsafe {
        let client: IAudioClient = device.Activate(CLSCTX_ALL, None)?;
        let format = client.GetMixFormat()?;
        let (channels, rate, bits) = ((*format).nChannels, (*format).nSamplesPerSec, (*format).wBitsPerSample);
        let made = client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, HELD, 0, format, None);
        CoTaskMemFree(Some(format.cast()));
        made?;
        // The mixer of Windows works with floats; anything else would be noise here.
        if bits != 32 {
            return Err(E_NOTIMPL.into());
        }
        let capture: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        (Stream(client), capture, usize::from(channels.max(1)), rate as f32)
    };
    let (mut waves, mut last) = (Waves::new(rate), [f32::NAN; COLUMNS]);
    let (mut heard, mut at) = (Instant::now(), Instant::now());
    while heard.elapsed() < SILENT && !ends() {
        thread::sleep(EACH.saturating_sub(at.elapsed()));
        let dt = at.elapsed().as_secs_f32();
        at = Instant::now();
        // SAFETY: Windows lends the frames until they are released, as many as it says.
        unsafe {
            while capture.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (null_mut(), 0, 0);
                capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                let silent = flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0;
                for frame in from_raw_parts(data.cast::<f32>(), frames as usize * channels).chunks_exact(channels) {
                    let sample = if silent { 0.0 } else { frame.iter().sum::<f32>() / channels as f32 };
                    if sample.abs() > HEARD {
                        heard = at;
                    }
                    waves.hear(sample);
                }
                capture.ReleaseBuffer(frames)?;
            }
        }
        let levels = waves.levels(dt);
        if levels != last {
            last = levels;
            on(levels);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{RecvTimeoutError, channel};

    use super::*;

    #[test]
    fn it_listens_and_ends() {
        let (tell, told) = channel();
        let waves = WaveWatch::new(move |levels| tell.send(levels).unwrap_or(()));
        if let Ok(levels) = told.recv_timeout(Duration::from_millis(700)) {
            assert!(levels.iter().all(|level| (0.0..=1.0).contains(level)));
        }
        drop(waves);
        // A sound device that was asleep takes Windows some seconds.
        let end = loop {
            if let Err(e) = told.recv_timeout(Duration::from_secs(30)) {
                break e;
            }
        };
        assert_eq!(end, RecvTimeoutError::Disconnected);
    }
}
