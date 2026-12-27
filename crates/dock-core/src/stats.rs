//! Frame times, to tell whether the glass is smooth and light enough.

/// Collects frame times in milliseconds.
#[derive(Clone, Debug, Default)]
pub struct FrameStats {
    intervals: Vec<f32>,
    gpu: Vec<f32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Summary {
    pub frames: usize,
    pub p50: f32,
    pub p95: f32,
    pub max: f32,
    pub gpu_p95: f32,
}

impl FrameStats {
    /// `interval_ms` since the frame before, `gpu_ms` the graphics card took.
    /// Either may be unknown for a frame.
    pub fn push(&mut self, interval_ms: Option<f32>, gpu_ms: Option<f32>) {
        self.intervals.extend(interval_ms);
        self.gpu.extend(gpu_ms);
    }

    pub fn summary(&self) -> Summary {
        Summary {
            frames: self.intervals.len(),
            p50: percentile(&self.intervals, 0.50),
            p95: percentile(&self.intervals, 0.95),
            max: percentile(&self.intervals, 1.0),
            gpu_p95: percentile(&self.gpu, 0.95),
        }
    }
}

/// A longer time between two frames than this many beats is a rest, not a delay.
pub const REST_BEATS: u32 = 30;

/// What became of the frames on the screen itself.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct OnScreen {
    /// Shown exactly one beat after the one before.
    pub even: u32,
    /// Beats in which an old frame stayed because the next was not there.
    pub late: u32,
    /// Frames replaced by a newer one before anyone saw them.
    pub lost: u32,
    pub last: Option<(u32, u32)>,
}

impl OnScreen {
    /// Frame number `frame` was the last to appear, at beat number `beat`.
    pub fn push(&mut self, frame: u32, beat: u32) {
        if let Some((last_frame, last_beat)) = self.last.replace((frame, beat)) {
            let (frames, beats) = (frame.wrapping_sub(last_frame), beat.wrapping_sub(last_beat));
            // A new swapchain begins to count at one.
            if frames == 0 || frame < last_frame || beats >= REST_BEATS {
                return;
            }
            self.even += frames.min(beats);
            self.late += beats.saturating_sub(frames);
            self.lost += frames.saturating_sub(beats);
        }
    }
}

/// The smallest value that at least the share `p` of all values do not exceed.
fn percentile(values: &[f32], p: f64) -> f32 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f32::total_cmp);
    let rank = (p * sorted.len() as f64).ceil() as usize;
    sorted.get(rank.saturating_sub(1)).copied().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_window_picture_counts_its_frames_from_the_start() {
        let mut s = OnScreen::default();
        s.push(500, 1000);
        s.push(1, 1004);
        assert_eq!((s.even, s.late, s.lost), (0, 0, 0));
        s.push(2, 1005);
        assert_eq!((s.even, s.late, s.lost), (1, 0, 0));
    }

    #[test]
    fn percentiles_use_every_frame() {
        let mut s = FrameStats::default();
        for i in 1..=100 {
            s.push(Some(i as f32), Some(1.0));
        }
        let r = s.summary();
        assert_eq!((r.frames, r.p50, r.p95, r.max, r.gpu_p95), (100, 50.0, 95.0, 100.0, 1.0));
    }

    #[test]
    fn frames_on_the_screen_are_counted_by_its_beats() {
        let mut s = OnScreen::default();
        // The same answer twice says nothing new.
        for (frame, beat) in [(1, 100), (2, 101), (2, 101), (3, 102)] {
            s.push(frame, beat);
        }
        assert_eq!(s, OnScreen { even: 2, late: 0, lost: 0, last: Some((3, 102)) });
        s.push(4, 104);
        assert_eq!((s.even, s.late, s.lost), (3, 1, 0));
        s.push(6, 105);
        assert_eq!((s.even, s.late, s.lost), (4, 1, 1));
    }

    #[test]
    fn a_rest_is_not_a_late_frame() {
        let mut s = OnScreen::default();
        s.push(1, 100);
        s.push(2, 100 + REST_BEATS);
        s.push(3, 101 + REST_BEATS);
        assert_eq!((s.even, s.late, s.lost), (1, 0, 0));
    }

    #[test]
    fn no_frames_give_zeros() {
        let r = FrameStats::default().summary();
        assert_eq!((r.frames, r.p50, r.p95, r.max, r.gpu_p95), (0, 0.0, 0.0, 0.0, 0.0));
    }
}
