//! Which part of the bar must be drawn again.

use crate::geometry::Rect;

/// Pictures the window takes turns with.
pub const BUFFERS: usize = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Areas {
    /// What to draw: this buffer still shows the frame from `BUFFERS` frames ago.
    pub draw: Rect,
    /// What differs from the frame on the screen.
    pub changed: Rect,
}

/// Start with a new one whenever the buffers hold nothing of use.
#[derive(Debug, Default)]
pub struct Dirty {
    /// What changed in the frames before, the latest first.
    before: [Option<Rect>; BUFFERS - 1],
    /// How many buffers have been drawn.
    drawn: usize,
}

impl Dirty {
    /// The next frame differs from the last one in `changed`, in a window that covers `all`.
    /// `None` if nobody can see the difference.
    pub fn next(&mut self, changed: Rect, all: Rect) -> Option<Areas> {
        let changed = match self.drawn {
            0 => all,
            _ if changed.intersects(all) => changed.within(all),
            _ => return None,
        };
        let draw =
            if self.drawn < BUFFERS { all } else { self.before.iter().flatten().fold(changed, |a, r| a.union(*r)) };
        self.drawn = (self.drawn + 1).min(BUFFERS);
        self.before.rotate_right(1);
        self.before[0] = Some(changed);
        Some(Areas { draw, changed })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: Rect = Rect { l: 0, t: 0, r: 800, b: 140 };

    fn at(l: i32) -> Rect {
        Rect { l, t: 40, r: l + 10, b: 100 }
    }

    #[test]
    fn a_new_buffer_is_drawn_whole() {
        let mut dirty = Dirty::default();
        for _ in 0..BUFFERS {
            assert_eq!(dirty.next(at(50), ALL).unwrap().draw, ALL);
        }
        assert_eq!(dirty.next(at(50), ALL).unwrap().draw, at(50));
    }

    #[test]
    fn a_buffer_catches_up_on_the_frames_it_missed() {
        let mut dirty = Dirty::default();
        for _ in 0..BUFFERS {
            dirty.next(at(0), ALL);
        }
        dirty.next(at(100), ALL);
        dirty.next(at(200), ALL);
        let now = dirty.next(at(300), ALL).unwrap();
        assert_eq!(now, Areas { draw: Rect { l: 100, t: 40, r: 310, b: 100 }, changed: at(300) });
    }

    #[test]
    fn nothing_reaches_out_of_the_window() {
        let mut dirty = Dirty::default();
        for _ in 0..BUFFERS {
            dirty.next(ALL, ALL);
        }
        let changed = dirty.next(Rect { l: -20, t: 10, r: 20, b: 300 }, ALL).unwrap().changed;
        assert_eq!(changed, Rect { l: 0, t: 10, r: 20, b: 140 });
        assert_eq!(dirty.next(Rect { l: 0, t: 140, r: 20, b: 300 }, ALL), None);
    }

    #[test]
    fn a_new_size_starts_over() {
        let mut dirty = Dirty::default();
        for _ in 0..BUFFERS {
            dirty.next(at(0), ALL);
        }
        dirty = Dirty::default();
        assert_eq!(dirty.next(at(0), ALL), Some(Areas { draw: ALL, changed: ALL }));
    }
}
