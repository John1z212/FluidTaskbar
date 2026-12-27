//! Finds room for small pictures on a large sheet: they stand on shelves, one next to the
//! other.

/// Every place and every size is a multiple of this.
pub const STEP: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

struct Shelf {
    y: u32,
    height: u32,
    /// From and to, in their order, never touching each other.
    free: Vec<(u32, u32)>,
}

/// The shelves lie below each other without a gap. No bare one is the last.
pub struct Shelves {
    size: (u32, u32),
    all: Vec<Shelf>,
}

impl Shelves {
    pub fn new(size: (u32, u32)) -> Self {
        Self { size, all: Vec::new() }
    }

    pub fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    /// Room for something this large.
    pub fn place(&mut self, w: u32, h: u32) -> Option<Spot> {
        let (w, h) = (w.next_multiple_of(STEP).max(STEP), h.next_multiple_of(STEP).max(STEP));
        let (wide, tall) = self.size;
        if w > wide {
            return None;
        }
        let snug = self.lowest(w, h, h + (h / 4).max(STEP)).filter(|n| !self.is_bare(*n));
        let bare = || (0..self.all.len()).find(|n| self.is_bare(*n) && self.all[*n].height >= h);
        let end = self.all.last().map_or(0, |shelf| shelf.y + shelf.height);
        let n = if let Some(n) = snug {
            n
        } else if let Some(n) = bare() {
            // It is cut to size.
            let Shelf { y, height, .. } = self.all[n];
            self.all[n].height = h;
            if height > h {
                self.all.insert(n + 1, Shelf { y: y + h, height: height - h, free: vec![(0, wide)] });
            }
            n
        } else if end + h <= tall {
            self.all.push(Shelf { y: end, height: h, free: vec![(0, wide)] });
            self.all.len() - 1
        } else {
            self.lowest(w, h, u32::MAX)?
        };
        self.all[n].take(w, h)
    }

    /// The lowest shelf with room, at least `h` and at most `most` high.
    fn lowest(&self, w: u32, h: u32, most: u32) -> Option<usize> {
        let fits = |shelf: &Shelf| (h..=most).contains(&shelf.height) && shelf.free.iter().any(|(a, b)| b - a >= w);
        (0..self.all.len()).filter(|n| fits(&self.all[*n])).min_by_key(|n| self.all[*n].height)
    }

    fn is_bare(&self, n: usize) -> bool {
        self.all.get(n).is_some_and(|shelf| shelf.free == [(0, self.size.0)])
    }

    /// Nothing stands in this place any more.
    pub fn free(&mut self, spot: Spot) {
        let Some(n) = self.all.iter().position(|shelf| shelf.y == spot.y) else { return };
        self.all[n].give(spot.x, spot.x + spot.w);
        // Bare shelves next to each other become one, and none is left at the end.
        for n in [n, n.saturating_sub(1)] {
            if self.is_bare(n) && self.is_bare(n + 1) {
                self.all[n].height += self.all.remove(n + 1).height;
            }
        }
        if self.is_bare(self.all.len() - 1) {
            self.all.pop();
        }
    }
}

impl Shelf {
    fn take(&mut self, w: u32, h: u32) -> Option<Spot> {
        let n = self.free.iter().position(|(from, to)| to - from >= w)?;
        let (x, to) = self.free[n];
        self.free[n].0 += w;
        if x + w == to {
            self.free.remove(n);
        }
        Some(Spot { x, y: self.y, w, h })
    }

    fn give(&mut self, from: u32, to: u32) {
        let n = self.free.partition_point(|(a, _)| *a < from);
        self.free.insert(n, (from, to));
        self.free.dedup_by(|next, last| {
            let touch = last.1 == next.0;
            if touch {
                last.1 = next.1;
            }
            touch
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apart(a: &Spot, b: &Spot) -> bool {
        a.x + a.w <= b.x || b.x + b.w <= a.x || a.y + a.h <= b.y || b.y + b.h <= a.y
    }

    #[test]
    fn pictures_of_one_height_share_a_shelf() {
        let mut shelves = Shelves::new((128, 64));
        let a = shelves.place(50, 17).unwrap();
        let b = shelves.place(56, 22).unwrap();
        assert_eq!((a, b), (Spot { x: 0, y: 0, w: 56, h: 24 }, Spot { x: 56, y: 0, w: 56, h: 24 }));
        assert_eq!(shelves.place(56, 40).map(|s| s.y), Some(24));
        assert!(shelves.place(56, 24).is_some_and(|s| s.y == 24), "no room for a third shelf");
        assert_eq!((shelves.place(20, 20), shelves.place(200, 8)), (None, None));
    }

    #[test]
    fn room_is_used_again() {
        let mut shelves = Shelves::new((128, 64));
        let spots: Vec<Spot> = (0..8).map(|_| shelves.place(64, 16).unwrap()).collect();
        assert_eq!(shelves.place(8, 8), None);
        // Two shelves in the middle become a higher one.
        spots[2..6].iter().for_each(|spot| shelves.free(*spot));
        assert_eq!(shelves.place(128, 32).map(|s| (s.y, s.h)), Some((16, 32)));
        assert_eq!(shelves.place(8, 8), None);
    }

    #[test]
    fn nothing_overlaps_whatever_comes_and_goes() {
        let mut shelves = Shelves::new((1024, 512));
        let (mut there, mut seed, mut refused): (Vec<Spot>, u32, u32) = (Vec::new(), 7, 0);
        let mut dice = |sides: u32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 16) % sides
        };
        for _ in 0..5000 {
            if dice(5) < 2 && !there.is_empty() {
                let gone = there.swap_remove(dice(there.len() as u32) as usize);
                shelves.free(gone);
                continue;
            }
            let (w, h) = [(56, 56), (120, 120), (20 + dice(200), 18 + dice(6))][dice(3) as usize];
            let Some(spot) = shelves.place(w, h) else {
                refused += 1;
                continue;
            };
            assert!(spot.w >= w && spot.h >= h && spot.x + spot.w <= 1024 && spot.y + spot.h <= 512);
            assert!(there.iter().all(|other| apart(other, &spot)), "{spot:?}");
            there.push(spot);
        }
        assert!(refused > 0 && there.len() > 40, "{refused} refused, {} there", there.len());
        there.drain(..).for_each(|spot| shelves.free(spot));
        assert!(shelves.is_empty());
    }
}
