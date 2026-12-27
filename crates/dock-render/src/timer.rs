//! How long the graphics card works on a frame. Only while measuring.

use dock_system::gpu::{Device, made};
use windows::{Win32::Graphics::Direct3D11::*, core::Result};

/// Answers are read this many frames later, so nothing ever waits for the card.
const SLOTS: usize = 4;

pub(crate) struct Timer {
    device: Device,
    /// Of each frame: a clock around it, its start and its end.
    slots: Vec<[ID3D11Query; 3]>,
    frame: usize,
}

impl Timer {
    pub fn new(device: &Device) -> Result<Self> {
        let query = |kind| {
            let about = D3D11_QUERY_DESC { Query: kind, MiscFlags: 0 };
            // SAFETY: The description and the output are valid.
            made(|out| unsafe { device.d3d.CreateQuery(&about, Some(out)) })
        };
        let stamp = D3D11_QUERY_TIMESTAMP;
        let slot = |_| Ok([query(D3D11_QUERY_TIMESTAMP_DISJOINT)?, query(stamp)?, query(stamp)?]);
        Ok(Self { device: device.clone(), slots: (0..SLOTS).map(slot).collect::<Result<_>>()?, frame: 0 })
    }

    /// Call before a frame's first command. Returns the milliseconds of the frame drawn
    /// `SLOTS` frames ago, if the card kept a steady clock.
    pub fn begin(&mut self) -> Option<f32> {
        let [clock, start, end] = &self.slots[self.frame % SLOTS];
        let answer = || {
            let about: D3D11_QUERY_DATA_TIMESTAMP_DISJOINT = self.read(clock)?;
            let (start, end): (u64, u64) = (self.read(start)?, self.read(end)?);
            let steady = !about.Disjoint.as_bool() && about.Frequency > 0 && end >= start;
            steady.then(|| ((end - start) as f64 / about.Frequency as f64 * 1000.0) as f32)
        };
        let answer = if self.frame < SLOTS { None } else { answer() };
        // SAFETY: Live queries of this device.
        unsafe {
            self.device.ctx.Begin(clock);
            self.device.ctx.End(start);
        }
        answer
    }

    /// Call after its last command.
    pub fn end(&mut self) {
        let [clock, _, end] = &self.slots[self.frame % SLOTS];
        // SAFETY: Live queries of this device.
        unsafe {
            self.device.ctx.End(end);
            self.device.ctx.End(clock);
        }
        self.frame += 1;
    }

    /// `T` must be what this kind of query answers with.
    fn read<T: Default>(&self, query: &ID3D11Query) -> Option<T> {
        let mut data = T::default();
        let (out, size) = (std::ptr::from_mut(&mut data).cast(), size_of::<T>() as u32);
        // SAFETY: `data` has the given size. A query without an answer yet leaves it alone,
        // so its zeros are dropped by the caller.
        unsafe { self.device.ctx.GetData(query, Some(out), size, D3D11_ASYNC_GETDATA_DONOTFLUSH.0 as u32).ok()? };
        Some(data)
    }
}
