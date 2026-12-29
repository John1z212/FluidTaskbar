//! The live picture behind the dock, by DXGI desktop duplication.

use std::{
    mem::{replace, size_of},
    slice,
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread,
    time::{Duration, Instant},
};

use dock_core::{geometry::Rect, pace::Pace, retry::backoff};
use windows::{
    Win32::{
        Foundation::{E_NOTIMPL, HWND, RECT},
        Graphics::{
            Direct3D11::*,
            Dwm::DwmFlush,
            Dxgi::{Common::*, *},
            Gdi::HMONITOR,
        },
        UI::WindowsAndMessaging::{SetWindowDisplayAffinity, WDA_EXCLUDEFROMCAPTURE, WDA_NONE},
    },
    core::{Interface, Result},
};

use crate::{
    below::Below,
    gpu::{Backdrop, Device, made},
    log,
};

/// How long one wait for a change of the screen lasts. Nothing runs meanwhile; it ends now and
/// then only to notice that it should stop.
const ACQUIRE_MS: u32 = 500;
/// A duplication that failed sooner than this did not really work.
const SETTLED: Duration = Duration::from_secs(1);
/// Between two pictures while the whole screen moves, see `Capture::sweep`. For each of them
/// Windows misses a beat of the screen.
const SWEEPS: Duration = Duration::from_millis(66);
/// The mip level the fingerprint is made of: 4 by 4 pixels in one.
const PRINT_LEVEL: u32 = 2;
/// After so many failures in a row the screen is captured without the helper.
const UNHELPED: u32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptureEvent {
    /// `Capture::latest` has a new picture.
    Changed,
    /// The screen cannot be captured now: locked, or a UAC prompt.
    Lost,
    /// It can be captured (again).
    Recovered,
}

/// Whether capturing works, and how long to wait after it did not.
#[derive(Debug, Default)]
struct Health {
    live: bool,
    /// Whether the dock has heard that it does not work.
    lost: bool,
    failures: u32,
}

impl Health {
    fn opened(&mut self) -> Option<CaptureEvent> {
        self.lost = false;
        (!std::mem::replace(&mut self.live, true)).then_some(CaptureEvent::Recovered)
    }

    fn failed(&mut self) -> (Option<CaptureEvent>, Duration) {
        let wait = backoff(self.failures);
        self.failures += 1;
        self.live = false;
        ((!std::mem::replace(&mut self.lost, true)).then_some(CaptureEvent::Lost), wait)
    }
}

/// A number for the pixels in `data`: rows of `width` bytes, `pitch` apart.
fn fingerprint(data: &[u8], pitch: usize, width: usize) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for row in data.chunks(pitch) {
        for word in row[..width.min(row.len())].chunks(8) {
            let mut bytes = [0; 8];
            bytes[..word.len()].copy_from_slice(word);
            hash = (hash ^ u64::from_le_bytes(bytes)).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(29);
        }
    }
    hash
}

struct State {
    region: Rect,
    paused: bool,
    swept: bool,
    stopped: bool,
    retry: bool,
    latest: Option<Backdrop>,
}

struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    hurry: AtomicBool,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, change: impl FnOnce(&mut State)) {
        change(&mut self.state());
        self.changed.notify_all();
    }
}

/// Whether others see these windows when they see the screen.
fn show_in_captures(windows: &[isize], on: bool) {
    let affinity = if on { WDA_NONE } else { WDA_EXCLUDEFROMCAPTURE };
    // SAFETY: Fails if the window is gone. The flush waits until the change is on the screen.
    unsafe {
        for window in windows {
            if let Err(e) = SetWindowDisplayAffinity(HWND(*window as *mut _), affinity) {
                log!("capture: Windows does not let the dock choose who sees it: {e}");
            }
        }
        let _ = DwmFlush();
    }
}

/// Captures one part of one monitor on a thread of its own, until dropped.
pub struct Capture(Arc<Shared>);

impl Capture {
    /// `dock`: the windows that must not get into the picture. `on` runs on the capture's thread.
    pub fn start(
        device: &Device,
        monitor: HMONITOR,
        region: Rect,
        dock: &[HWND],
        on: impl Fn(CaptureEvent) + Send + 'static,
    ) -> Result<Self> {
        let state = State { region, paused: false, swept: false, stopped: false, retry: false, latest: None };
        let shared = Arc::new(Shared { state: state.into(), changed: Condvar::new(), hurry: false.into() });
        let mut worker = Worker {
            shared: shared.clone(),
            viewer: device.clone(),
            device: None,
            monitor: monitor.0 as isize,
            dock: dock.iter().map(|window| window.0 as isize).collect(),
            below: None,
            unhelped: 0,
            on: Box::new(on),
            health: Health::default(),
            pace: Pace::default(),
        };
        thread::Builder::new().name("capture".into()).spawn(move || worker.run())?;
        Ok(Self(shared))
    }

    pub fn latest(&self) -> Option<Backdrop> {
        self.0.state().latest.clone()
    }

    /// Something changed that may let a lost capture work again.
    pub fn retry(&self) {
        self.0.set(|state| state.retry = true);
    }

    /// Lets go of the screen while nobody sees it: locked, or the monitor is off.
    pub fn pause(&self, on: bool) {
        self.0.set(|state| state.paused = on);
    }

    /// Whether windows as large as the screen fly over it. As long as somebody follows the screen,
    /// Windows makes a copy of all of it for every frame, which then costs the card more than all
    /// the rest; so the glass only asks now and then what lies below it.
    pub fn sweep(&self, on: bool) {
        self.0.set(|state| state.swept = on);
    }

    pub fn set_region(&self, region: Rect) {
        self.0.set(|state| state.region = region);
    }

    /// Whether the dock moves and wants every picture there is.
    pub fn hurry(&self, on: bool) {
        self.0.hurry.store(on, Relaxed);
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.0.set(|state| state.stopped = true);
    }
}

struct Worker {
    shared: Arc<Shared>,
    /// Where the pictures are used.
    viewer: Device,
    /// The one of the last session. Each Alt+Tab opens two, and drivers keep something for good of every
    /// device that draws.
    device: Option<Device>,
    monitor: isize,
    dock: Vec<isize>,
    /// Sees the screen without the dock, while everybody else sees the dock.
    below: Option<Below>,
    /// How often in a row that did not work. After `UNHELPED` times the dock leaves all captures
    /// instead, so that its glass stays live.
    unhelped: u32,
    on: Box<dyn Fn(CaptureEvent) + Send>,
    health: Health,
    pace: Pace,
}

impl Worker {
    fn run(&mut self) {
        while let Some((region, swept)) = self.wait_for_work() {
            let opened = Instant::now();
            let result = self.open(region, swept).and_then(|session| {
                self.health.opened().into_iter().for_each(|event| self.tell(event));
                self.follow(session, region, swept)
            });
            let Err(e) = result else {
                // The textures of that session go now, and not with the next one.
                if let Some(device) = &self.device {
                    // SAFETY: A plain call on a live object of this thread.
                    unsafe { device.ctx.Flush() };
                    device.trim();
                }
                continue;
            };
            // They may be the reason, and new ones cost little.
            (self.below, self.device) = (None, None);
            // Windows ends a duplication for harmless reasons too, such as a new display mode.
            // One that worked is worth another try at once.
            if self.health.live && opened.elapsed() > SETTLED {
                self.health.failures = 0;
                continue;
            }
            let (event, wait) = self.health.failed();
            if let Some(event) = event {
                log!("capture: lost: {e}");
                self.tell(event);
            }
            let mut state = self.shared.state();
            state.retry = false;
            let idle = |state: &mut State| !state.stopped && !state.paused && !state.retry;
            drop(self.shared.changed.wait_timeout_while(state, wait, idle));
        }
        if self.unhelped >= UNHELPED {
            show_in_captures(&self.dock, true);
        }
    }

    fn open(&mut self, region: Rect, swept: bool) -> Result<Session> {
        if self.below.is_none() && self.unhelped < UNHELPED {
            self.below = Some(Below::new(&self.dock).inspect_err(|_| self.count_unhelped())?);
        }
        // Without the helper there is no other way to see.
        let helped = self.below.is_some();
        // A new one each time: as long as one lives that has followed the screen, Windows goes on
        // making its copies, which is half as much work again for the card.
        let eyes = (!swept || !helped).then(|| self.viewer.sibling()).transpose()?;
        let device = match (&eyes, &self.device) {
            // The pictures of the screen are on that one.
            (Some(eyes), _) if !helped => eyes.clone(),
            (_, Some(device)) => device.clone(),
            _ => self.device.insert(self.viewer.sibling()?).clone(),
        };
        Session::open(eyes, device, &self.viewer, self.monitor, region, u32::from(helped))
    }

    /// The helper could not start or see. Without it the dock itself would be in
    /// the picture, so it leaves all captures: the glass stays live, but others do not see it.
    fn count_unhelped(&mut self) {
        self.unhelped += 1;
        if self.unhelped == UNHELPED {
            log!("capture: nothing sees below the dock, so nobody else sees the dock");
            show_in_captures(&self.dock, false);
        }
    }

    /// Sleeps while paused. `None` once it should end.
    fn wait_for_work(&self) -> Option<(Rect, bool)> {
        let idle = |state: &mut State| !state.stopped && state.paused;
        let state = self.shared.changed.wait_while(self.shared.state(), idle).unwrap_or_else(PoisonError::into_inner);
        (!state.stopped).then_some((state.region, state.swept))
    }

    fn tell(&self, event: CaptureEvent) {
        if !self.shared.state().stopped {
            (self.on)(event);
        }
    }

    /// Reports new pictures until something else is wanted or capturing fails.
    fn follow(&mut self, mut session: Session, region: Rect, swept: bool) -> Result<()> {
        let (mut last, mut first) = (None, true);
        loop {
            let other = |state: &State| state.stopped || state.paused || (state.region, state.swept) != (region, swept);
            if session.output.is_none() && !replace(&mut first, false) {
                let state = self.shared.state();
                let wait = self.shared.changed.wait_timeout_while(state, SWEEPS, |state| !other(state));
                if other(&wait.unwrap_or_else(PoisonError::into_inner).0) {
                    return Ok(());
                }
            }
            // Windows gathers all changes until the next picture is taken, so waiting here loses
            // nothing and costs nothing.
            let hurry = self.below.is_none() && self.shared.hurry.load(Relaxed);
            if session.output.is_some()
                && let Some(wait) = self.pace.wait(Instant::now(), hurry)
            {
                thread::sleep(wait);
            }
            let (touched, screen) = session.next()?;
            // Before the lock, as it takes a while. The dock is never in these.
            let pixels = match &mut self.below {
                Some(helper) if touched => match helper.look(region) {
                    Ok(pixels) => {
                        self.unhelped = 0;
                        Some(pixels)
                    }
                    Err(e) => {
                        self.count_unhelped();
                        return Err(e);
                    }
                },
                _ => None,
            };
            let mut state = self.shared.state();
            if other(&state) {
                return Ok(());
            }
            if !touched {
                // A video elsewhere on the screen is no reason to look all the time.
                self.pace.missed(Instant::now());
                continue;
            }
            state.latest = Some(session.copy(screen.as_ref(), pixels));
            drop(state);
            // Only pictures that differ from the one before count. This also keeps the glass from
            // setting itself off: Windows may report the dock's own frames as changes, but the
            // dock is not in the picture. A card too busy to answer counts as a change.
            let (now, print) = (Instant::now(), session.fingerprint());
            let answer = now.elapsed();
            let new = print.is_none() || print != last;
            last = print.or(last);
            self.pace.took(now, new, answer);
            if new {
                self.tell(CaptureEvent::Changed);
            }
        }
    }
}

/// One open duplication and the textures it fills.
struct Session {
    /// Not that of the viewer: while it waits for the screen to change, Windows keeps it locked,
    /// and whoever draws with it would have to wait too.
    device: Device,
    /// `None` if it only asks what lies below the dock.
    output: Option<IDXGIOutputDuplication>,
    /// What that belongs to.
    eyes: Option<Device>,
    /// The region, measured from the monitor's corner.
    region: Rect,
    /// Its first level is as large as the screen, or already half as large if the helper sees it.
    picture: ID3D11Texture2D,
    halved: u32,
    mips: ID3D11ShaderResourceView,
    /// The picture here and for the viewer, half as large, as the glass needs no more of it. They
    /// take turns, so the one in use is left alone while the next is made.
    copies: [(ID3D11Texture2D, Backdrop); 3],
    /// A small copy the processor can read.
    print: ID3D11Texture2D,
    print_size: (u32, u32),
    whole: bool,
    held: bool,
    dirty: Vec<RECT>,
    moves: Vec<DXGI_OUTDUPL_MOVE_RECT>,
}

impl Session {
    fn open(
        eyes: Option<Device>,
        device: Device,
        viewer: &Device,
        monitor: isize,
        region: Rect,
        halved: u32,
    ) -> Result<Self> {
        // SAFETY: Plain calls on live objects.
        let (about, output) = unsafe {
            let adapter = device.d3d.cast::<IDXGIDevice>()?.GetAdapter()?;
            let outputs = (0..).map_while(|i| adapter.EnumOutputs(i).ok());
            let mut known = outputs.filter_map(|output| Some((output.GetDesc().ok()?, output)));
            known.find(|(about, _)| about.Monitor.0 as isize == monitor).ok_or(DXGI_ERROR_NOT_FOUND)?
        };
        if ![DXGI_MODE_ROTATION_IDENTITY, DXGI_MODE_ROTATION_UNSPECIFIED].contains(&about.Rotation) {
            return Err(E_NOTIMPL.into());
        }
        // SAFETY: As above.
        let follow = |eyes: &Device| unsafe { output.cast::<IDXGIOutput1>()?.DuplicateOutput(&eyes.d3d) };
        let output = eyes.as_ref().map(follow).transpose()?;
        let (x, y) = (about.DesktopCoordinates.left, about.DesktopCoordinates.top);
        let size = (region.width() as u32, region.height() as u32);
        let half = ((size.0 >> 1).max(1), (size.1 >> 1).max(1));
        let print_size = ((size.0 >> PRINT_LEVEL).max(1), (size.1 >> PRINT_LEVEL).max(1));
        let picture = empty(&device, if halved > 0 { half } else { size }, |about| {
            about.MipLevels = PRINT_LEVEL + 1 - halved;
            about.MiscFlags = D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32;
        })?;
        let print = empty(&device, print_size, |about| {
            (about.Usage, about.BindFlags) = (D3D11_USAGE_STAGING, 0);
            about.CPUAccessFlags = D3D11_CPU_ACCESS_READ.0 as u32;
        })?;
        Ok(Self {
            output,
            eyes,
            region: Rect { l: region.l - x, t: region.t - y, r: region.r - x, b: region.b - y },
            mips: device.view(&picture)?,
            picture,
            halved,
            copies: [
                twins(&device, viewer, region, half)?,
                twins(&device, viewer, region, half)?,
                twins(&device, viewer, region, half)?,
            ],
            print,
            print_size,
            whole: true,
            held: false,
            dirty: Vec::new(),
            moves: Vec::new(),
            device,
        })
    }

    /// Waits for the next change of the screen. Whether it reaches into the region, and the screen
    /// if this follows it.
    fn next(&mut self) -> Result<(bool, Option<ID3D11Texture2D>)> {
        let Some(output) = &self.output else { return Ok((true, None)) };
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut screen = None;
        // SAFETY: The outputs are valid; a held frame is given back first.
        unsafe {
            if std::mem::take(&mut self.held) {
                output.ReleaseFrame()?;
            }
            match output.AcquireNextFrame(ACQUIRE_MS, &mut info, &mut screen) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return Ok((false, None)),
                other => other?,
            }
        }
        self.held = true;
        // Only the pointer moved, or the black picture a new duplication can start with.
        if info.LastPresentTime == 0 || !(self.whole || self.touched(info.TotalMetadataBufferSize as usize)?) {
            return Ok((false, None));
        }
        self.whole = false;
        Ok((screen.is_some(), screen.map(|screen| screen.cast()).transpose()?))
    }

    /// Whether the change, which takes so many bytes to describe, reaches into the region.
    fn touched(&mut self, bytes: usize) -> Result<bool> {
        const RECTS: usize = size_of::<RECT>();
        const MOVES: usize = size_of::<DXGI_OUTDUPL_MOVE_RECT>();
        let Some(output) = self.output.as_ref().filter(|_| bytes > 0) else { return Ok(true) };
        self.moves.resize(bytes / MOVES + 1, Default::default());
        self.dirty.resize(bytes / RECTS + 1, Default::default());
        let (mut moved, mut drawn) = (0, 0);
        // SAFETY: Both lists have room for all of it, whichever kind it is.
        unsafe {
            let room = |count: usize, one: usize| (count * one) as u32;
            output.GetFrameMoveRects(room(self.moves.len(), MOVES), self.moves.as_mut_ptr(), &mut moved)?;
            output.GetFrameDirtyRects(room(self.dirty.len(), RECTS), self.dirty.as_mut_ptr(), &mut drawn)?;
        }
        let moved = self.moves[..moved as usize / MOVES].iter().map(|moved| moved.DestinationRect);
        let mut all = self.dirty[..drawn as usize / RECTS].iter().copied().chain(moved);
        Ok(all.any(|r| Rect { l: r.left, t: r.top, r: r.right, b: r.bottom }.intersects(self.region)))
    }

    /// Takes the region out of `screen`, or `pixels` if there are any, which are halved. The picture is complete once
    /// `fingerprint` has answered.
    fn copy(&mut self, screen: Option<&ID3D11Texture2D>, pixels: Option<&[u8]>) -> Backdrop {
        self.copies.rotate_left(1);
        let (copy, seen) = &self.copies[0];
        let [left, top, right, bottom] = [self.region.l, self.region.t, self.region.r, self.region.b].map(|v| v as u32);
        let area = D3D11_BOX { left, top, right, bottom, front: 0, back: 1 };
        let ctx = &self.device.ctx;
        // SAFETY: Textures of this device; `area` lies within the monitor, and `pixels` has all rows
        // of the region without gaps.
        unsafe {
            match (pixels, screen) {
                (Some(pixels), _) => {
                    ctx.UpdateSubresource(&self.picture, 0, None, pixels.as_ptr().cast(), (right - left) / 2 * 4, 0)
                }
                (None, Some(screen)) => ctx.CopySubresourceRegion(&self.picture, 0, 0, 0, 0, screen, 0, Some(&area)),
                // Not without a helper or somebody who follows the screen.
                (None, None) => {}
            }
            ctx.GenerateMips(&self.mips);
            ctx.CopySubresourceRegion(copy, 0, 0, 0, 0, &self.picture, 1 - self.halved, None);
        }
        seen.clone()
    }

    /// A number that stays the same as long as the picture does.
    fn fingerprint(&self) -> Option<u64> {
        let ctx = &self.device.ctx;
        let mut data = D3D11_MAPPED_SUBRESOURCE::default();
        let (w, h) = (self.print_size.0 as usize * 4, self.print_size.1 as usize);
        // SAFETY: Both textures belong to this device and have the same size at this level. The
        // mapped memory holds `h` rows and is read before Unmap.
        unsafe {
            ctx.CopySubresourceRegion(&self.print, 0, 0, 0, 0, &self.picture, PRINT_LEVEL - self.halved, None);
            ctx.Flush();
            for _ in 0..50 {
                let flags = D3D11_MAP_FLAG_DO_NOT_WAIT.0 as u32;
                if ctx.Map(&self.print, 0, D3D11_MAP_READ, flags, Some(&mut data)).is_ok() {
                    let pitch = data.RowPitch as usize;
                    let print = fingerprint(slice::from_raw_parts(data.pData.cast(), pitch * (h - 1) + w), pitch, w);
                    ctx.Unmap(&self.print, 0);
                    return Some(print);
                }
                thread::sleep(Duration::from_micros(500));
            }
        }
        None
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        if let Some(output) = self.output.as_ref().filter(|_| self.held) {
            // SAFETY: A frame is held, so it can be given back.
            let _ = unsafe { output.ReleaseFrame() };
        }
        self.output = None;
        if let Some(eyes) = &self.eyes {
            // Of a device that goes without this the Intel driver keeps 75 KB for good.
            // SAFETY: A plain call on a live object of this thread.
            unsafe { eyes.ctx.Flush() };
            eyes.trim();
        }
    }
}

/// A texture without content that is read and drawn to, but for what `change` says.
fn empty(device: &Device, size: (u32, u32), change: impl FnOnce(&mut D3D11_TEXTURE2D_DESC)) -> Result<ID3D11Texture2D> {
    let mut about = D3D11_TEXTURE2D_DESC {
        Width: size.0,
        Height: size.1,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT_B8G8R8A8_UNORM,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32,
        ..Default::default()
    };
    change(&mut about);
    // SAFETY: The description and the output are valid.
    made(|out| unsafe { device.d3d.CreateTexture2D(&about, None, Some(out)) })
}

/// One texture on two devices.
fn twins(device: &Device, viewer: &Device, rect: Rect, size: (u32, u32)) -> Result<(ID3D11Texture2D, Backdrop)> {
    let here = empty(device, size, |about| about.MiscFlags = D3D11_RESOURCE_MISC_SHARED.0 as u32)?;
    // SAFETY: The handle is that of a shared texture, and the output is valid.
    let tex: ID3D11Texture2D =
        made(|out| unsafe { viewer.d3d.OpenSharedResource(here.cast::<IDXGIResource>()?.GetSharedHandle()?, out) })?;
    Ok((here, Backdrop { srv: viewer.view(&tex)?, tex, rect }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lost_capture_waits_longer_each_time() {
        let mut health = Health::default();
        assert_eq!(health.opened(), Some(CaptureEvent::Recovered));
        // It fails five times in a row, then works.
        let (events, waits): (Vec<_>, Vec<_>) = (0..5).map(|_| health.failed()).unzip();
        assert_eq!(waits.iter().sum::<Duration>(), Duration::from_millis(7750));
        assert_eq!(events, [Some(CaptureEvent::Lost), None, None, None, None]);
        assert_eq!([health.opened(), health.opened()], [Some(CaptureEvent::Recovered), None]);
        // Opening alone proves nothing: it may fail again at once.
        assert_eq!(health.failed(), (Some(CaptureEvent::Lost), Duration::from_secs(8)));
    }

    #[test]
    fn a_capture_that_never_worked_is_reported_once() {
        let mut health = Health::default();
        assert_eq!([health.failed().0, health.failed().0], [Some(CaptureEvent::Lost), None]);
        assert_eq!(health.opened(), Some(CaptureEvent::Recovered));
    }

    #[test]
    fn fingerprints_ignore_the_padding_of_a_row() {
        // Two rows of 8 bytes, stored 12 apart.
        let a = [1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 9, 9, 9, 9, 9, 9, 9, 9, 0, 0, 0, 0];
        let mut b = a;
        b[9] = 77;
        assert_eq!(fingerprint(&a, 12, 8), fingerprint(&b, 12, 8));
        b[13] = 1;
        assert_ne!(fingerprint(&a, 12, 8), fingerprint(&b, 12, 8));
    }
}
