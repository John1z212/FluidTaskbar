//! Where the bar sits.

/// At 96 dpi.
pub const HEIGHT: f32 = 60.0;
/// Between the bar and the edges of the screen, if the user wants nothing else.
pub const MARGIN: f32 = 14.0;

/// A rectangle in screen pixels.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rect {
    pub l: i32,
    pub t: i32,
    pub r: i32,
    pub b: i32,
}

impl Rect {
    /// Every whole pixel that `edges` touch, moved out by `by`.
    pub fn around([l, t, r, b]: [f32; 4], by: f32) -> Rect {
        let (l, t, r, b) = ((l - by).floor(), (t - by).floor(), (r + by).ceil(), (b + by).ceil());
        Rect { l: l as i32, t: t as i32, r: r as i32, b: b as i32 }
    }

    pub fn width(self) -> i32 {
        self.r - self.l
    }

    pub fn height(self) -> i32 {
        self.b - self.t
    }

    /// The smallest rectangle around both.
    pub fn union(self, o: Rect) -> Rect {
        Rect { l: self.l.min(o.l), t: self.t.min(o.t), r: self.r.max(o.r), b: self.b.max(o.b) }
    }

    /// The part inside `o`. Both must overlap.
    pub fn within(self, o: Rect) -> Rect {
        Rect { l: self.l.max(o.l), t: self.t.max(o.t), r: self.r.min(o.r), b: self.b.min(o.b) }
    }

    /// `by` larger on every side.
    pub fn grown(self, by: i32) -> Rect {
        Rect { l: self.l - by, t: self.t - by, r: self.r + by, b: self.b + by }
    }

    pub fn intersects(self, o: Rect) -> bool {
        self.l < o.r && o.l < self.r && self.t < o.b && o.t < self.b
    }

    pub fn edges(self) -> [f32; 4] {
        [self.l, self.t, self.r, self.b].map(|v| v as f32)
    }
}

/// A bar of this width at 96 dpi, centred this far above the bottom of `area` and at least
/// `side` from its sides. `scale` is 1 at 96 dpi.
pub fn bar_rect(area: Rect, width: f32, (edge, side): (f32, f32), scale: f32) -> Rect {
    let px = |v: f32| (v * scale).round() as i32;
    let width = px(width).min(area.width() - 2 * px(side));
    let l = area.l + area.width() / 2 - (width + 1) / 2;
    let b = area.b - px(edge);
    Rect { l, t: b - px(HEIGHT), r: l + width, b }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FULL_HD: Rect = Rect { l: 0, t: 0, r: 1920, b: 1080 };

    #[test]
    fn bar_is_centred_above_the_bottom() {
        assert_eq!(bar_rect(FULL_HD, 760.0, (MARGIN, MARGIN), 1.0), Rect { l: 580, t: 1006, r: 1340, b: 1066 });
    }

    #[test]
    fn bar_scales_with_dpi() {
        assert_eq!(bar_rect(FULL_HD, 760.0, (MARGIN, MARGIN), 1.5), Rect { l: 390, t: 969, r: 1530, b: 1059 });
    }

    #[test]
    fn bar_fits_a_narrow_screen() {
        let bar = bar_rect(Rect { l: 0, t: 0, r: 600, b: 800 }, 760.0, (MARGIN, MARGIN), 1.0);
        assert_eq!((bar.l, bar.r), (14, 586));
    }

    #[test]
    fn bar_is_centred_with_any_width() {
        let bar = bar_rect(FULL_HD, 395.0, (MARGIN, MARGIN), 1.0);
        assert_eq!((bar.l, bar.r), (960 - 198, 960 + 197));
    }

    #[test]
    fn capture_is_clipped_to_the_monitor() {
        let bar = Rect { l: 580, t: 1006, r: 1340, b: 1066 };
        assert_eq!(bar.grown(96).within(FULL_HD), Rect { l: 484, t: 910, r: 1436, b: 1080 });
    }

    #[test]
    fn rects_that_only_touch_do_not_intersect() {
        let a = Rect { l: 0, t: 0, r: 10, b: 10 };
        assert!(a.intersects(Rect { l: 9, t: 9, r: 20, b: 20 }));
        assert!(!a.intersects(Rect { l: 10, t: 0, r: 20, b: 10 }));
    }

    #[test]
    fn it_stands_as_high_as_it_is_set_and_may_reach_from_side_to_side() {
        assert_eq!(bar_rect(FULL_HD, 760.0, (30.0, MARGIN), 1.0), Rect { l: 580, t: 990, r: 1340, b: 1050 });
        assert_eq!(bar_rect(FULL_HD, 1920.0, (0.0, 0.0), 1.0), Rect { l: 0, t: 1020, r: 1920, b: 1080 });
    }
}
