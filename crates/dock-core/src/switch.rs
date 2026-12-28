//! Goes from window to window while Alt is held: which one comes next, and where their pictures
//! stand. Lengths are in units of 1/96 inch.

use std::ops::Range;

use crate::WindowId;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Left,
    Right,
    Up,
    Down,
}

/// What the keys ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// Tab with Alt held, for the first time. `back`: with Shift.
    Begin {
        back: bool,
    },
    /// Tab with the Windows key: all windows at once.
    Spread,
    /// Tab once more. `again`: it is held down and comes by itself.
    On {
        back: bool,
        again: bool,
    },
    Toward(Way),
    /// To the next page of windows, or the one before.
    Page {
        back: bool,
    },
    /// Closes the window that is chosen.
    Close,
    /// Alt came up, or Enter was pressed: this one it is.
    Choose,
    Cancel,
}

/// The windows in the order in which they were used, the last one first.
#[derive(Debug, Default)]
pub struct Used(Vec<WindowId>);

impl Used {
    pub fn came_to_front(&mut self, window: WindowId) {
        self.put_away(window);
        self.0.insert(0, window);
    }

    /// It was minimised or closed: where it stands among the windows counts again.
    pub fn put_away(&mut self, window: WindowId) {
        self.0.retain(|used| *used != window);
    }

    /// `windows`, given from the top one down, in the order in which Tab goes through them.
    /// Those that were never seen in front come last. Forgets the ones that are gone.
    pub fn order(&mut self, windows: &[WindowId]) -> Vec<WindowId> {
        self.0.retain(|used| windows.contains(used));
        let rest = windows.iter().filter(|window| !self.0.contains(window));
        self.0.iter().chain(rest).copied().collect()
    }
}

/// What is shown of the windows if there are too many for one look.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sheet {
    pub shown: Range<usize>,
    /// Which of the pages this is, from 0 on, and how many there are, at least one.
    pub page: usize,
    pub pages: usize,
}

/// The windows to choose from, and the one that is chosen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Switch {
    windows: Vec<WindowId>,
    at: usize,
}

impl Switch {
    /// Starts at the one after the window in `front`, or at the last one if it goes `back`.
    /// `None` if there is no window.
    pub fn new(windows: Vec<WindowId>, front: Option<WindowId>, back: bool) -> Option<Self> {
        let last = windows.len().checked_sub(1)?;
        let starts_in_front = front.is_some() && windows.first().copied() == front;
        let at = if back { last } else { usize::from(starts_in_front).min(last) };
        Some(Self { windows, at })
    }

    /// All of them at once, the one in use chosen. There may be none.
    pub fn all(windows: Vec<WindowId>) -> Self {
        Self { windows, at: 0 }
    }

    pub fn windows(&self) -> &[WindowId] {
        &self.windows
    }

    pub fn at(&self) -> usize {
        self.at
    }

    pub fn chosen(&self) -> Option<WindowId> {
        self.windows.get(self.at).copied()
    }

    /// One on. From the last one it goes on with the first, but not while the key is held:
    /// there it stops.
    pub fn step(&mut self, back: bool, again: bool) {
        let count = self.windows.len().max(1);
        self.at = match (back, again) {
            (false, false) => (self.at + 1) % count,
            (true, false) => (self.at + count - 1) % count,
            (false, true) => (self.at + 1).min(count - 1),
            (true, true) => self.at.saturating_sub(1),
        };
    }

    /// The page with the chosen one, if at most so many are shown at once. All pages are about
    /// equally full.
    pub fn sheet(&self, most: usize) -> Sheet {
        let count = self.windows.len();
        let pages = count.div_ceil(most.max(1)).max(1);
        let (each, more) = (count / pages, count % pages);
        // The first ones hold one more.
        let start = |page: usize| page * each + page.min(more);
        let page = (0..pages).rev().find(|page| start(*page) <= self.at).unwrap_or(0);
        Sheet { shown: start(page)..start(page + 1), page, pages }
    }

    /// Goes to the first one of the next page, or to the `last` one of the page before.
    pub fn turn_page(&mut self, back: bool, last: bool, most: usize) {
        let Sheet { shown, pages, .. } = self.sheet(most);
        if pages > 1 {
            let count = self.windows.len();
            self.at = if back { (shown.start + count - 1) % count } else { shown.end % count };
            if back && !last {
                self.at = self.sheet(most).shown.start;
            }
        }
    }

    /// Up and down go to the one nearest above and below in `laid`, where the windows from
    /// `first` on lie.
    pub fn toward(&mut self, way: Way, laid: &Laid, first: usize) {
        let next = match way {
            Way::Left => return self.step(true, false),
            Way::Right => return self.step(false, false),
            Way::Up => laid.beside(self.at.wrapping_sub(first), -1),
            Way::Down => laid.beside(self.at.wrapping_sub(first), 1),
        };
        self.at = next.map(|next| next + first).filter(|next| *next < self.windows.len()).unwrap_or(self.at);
    }

    /// Chooses this one, if it is among them.
    pub fn choose(&mut self, window: WindowId) -> bool {
        let at = self.windows.iter().position(|other| *other == window);
        self.at = at.unwrap_or(self.at);
        at.is_some()
    }

    /// Leaves out the windows that are gone. Returns whether any is left.
    pub fn keep(&mut self, is_there: impl Fn(WindowId) -> bool) -> bool {
        let before = self.windows[..self.at].iter().filter(|window| is_there(**window)).count();
        let left: Vec<_> = self.windows.iter().copied().filter(|window| is_there(*window)).collect();
        if left.is_empty() {
            return false;
        }
        self.at = before.min(left.len() - 1);
        self.windows = left;
        true
    }

    /// Now these are the windows. Those that were there before keep their order.
    pub fn renew(&mut self, windows: &[WindowId]) {
        let chosen = self.chosen();
        let before = self.windows.iter().take(self.at).filter(|window| windows.contains(window)).count();
        let new = windows.iter().filter(|window| !self.windows.contains(window)).copied().collect::<Vec<_>>();
        self.windows.retain(|window| windows.contains(window));
        self.windows.extend(new);
        let at = self.windows.iter().position(|window| Some(*window) == chosen);
        self.at = at.unwrap_or(before.min(self.windows.len().saturating_sub(1)));
    }
}

/// How tall the pictures are at most, and at least.
const TALL: Range<f32> = 48.0..150.0;
/// How wide a picture may be, in heights of it.
const SHAPES: (f32, f32) = (0.6, 2.0);
/// What a window without a picture gets, in heights.
const PLAIN: f32 = 1.6;
/// The line with the name above a picture.
pub const NAME: f32 = 30.0;
/// Free around a picture, and around all of them.
pub const EDGE: f32 = 8.0;
/// So that a name can be read.
const NARROWEST: f32 = 104.0;

/// So many windows fit into `room` for certain, whatever they look like.
pub fn fits(room: (f32, f32)) -> usize {
    let rows = (room.1 - 2.0 * EDGE) / (TALL.start + NAME + EDGE);
    let columns = (room.0 - 2.0 * EDGE) / (SHAPES.1 * TALL.start + 2.0 * EDGE);
    (rows.max(1.0) as usize) * (columns.max(1.0) as usize)
}

/// Where the windows stand on the tray.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Laid {
    pub size: (f32, f32),
    /// Left, top, right, bottom. The name and the picture lie within, `EDGE` from the sides and
    /// from the bottom.
    pub tiles: Vec<[f32; 4]>,
    rows: Vec<Range<usize>>,
}

impl Laid {
    /// The one in the row `by` further down that is nearest to `at`.
    fn beside(&self, at: usize, by: isize) -> Option<usize> {
        let row = self.rows.iter().position(|row| row.contains(&at))?;
        let there = self.rows.get(row.checked_add_signed(by)?)?.clone();
        let middle = |n: usize| (self.tiles[n][0] + self.tiles[n][2]) / 2.0;
        there.min_by(|a, b| (middle(*a) - middle(at)).abs().total_cmp(&(middle(*b) - middle(at)).abs()))
    }

    /// Where the picture of the `n`th one is.
    pub fn picture(&self, n: usize) -> [f32; 4] {
        let [l, t, r, b] = self.tiles[n];
        [l + EDGE, t + NAME, r - EDGE, b - EDGE]
    }
}

/// Puts windows of these `sizes` next to each other, in as many rows as they need and as large
/// as they fit into `room`. All pictures are equally tall. `None`: a window without a picture.
pub fn lay(sizes: &[Option<(f32, f32)>], room: (f32, f32)) -> Laid {
    let shape = |size: &Option<(f32, f32)>| match size {
        Some((w, h)) if *w > 0.0 && *h > 0.0 => (w / h).clamp(SHAPES.0, SHAPES.1),
        _ => PLAIN,
    };
    let most = room.0 - 2.0 * EDGE;
    let width = |size, tall: f32| (shape(size) * tall + 2.0 * EDGE).max(NARROWEST).min(most);
    let mut tall = TALL.end;
    let (widths, rows) = loop {
        let widths: Vec<f32> = sizes.iter().map(|size| width(size, tall)).collect();
        let rows = wrap(&widths, most);
        if tall <= TALL.start || rows.len() as f32 * (tall + NAME + EDGE) + 2.0 * EDGE <= room.1 {
            break (widths, rows);
        }
        tall = (tall - 6.0).max(TALL.start);
    };
    // The same number of rows, as even as they can be.
    let mut even = rows;
    let mut narrower = most - NARROWEST / 4.0;
    while even.len() > 1 && widths.iter().all(|width| *width <= narrower) {
        let next = wrap(&widths, narrower);
        if next.len() > even.len() {
            break;
        }
        even = next;
        narrower -= NARROWEST / 4.0;
    }
    let width = |row: &Range<usize>| widths[row.clone()].iter().sum::<f32>();
    let widest = even.iter().map(width).fold(0.0, f32::max);
    let mut tiles = Vec::with_capacity(sizes.len());
    let step = tall + NAME + EDGE;
    for (n, row) in even.iter().enumerate() {
        let (mut x, y) = (EDGE + (widest - width(row)) / 2.0, EDGE + n as f32 * step);
        for width in &widths[row.clone()] {
            tiles.push([x, y, x + width, y + step]);
            x += width;
        }
    }
    Laid { size: (widest + 2.0 * EDGE, even.len() as f32 * step + 2.0 * EDGE), tiles, rows: even }
}

/// Which of these stand in one row if none is wider than `most`.
fn wrap(widths: &[f32], most: f32) -> Vec<Range<usize>> {
    let mut rows: Vec<Range<usize>> = Vec::new();
    let mut used = 0.0;
    for (n, width) in widths.iter().enumerate() {
        match rows.last_mut() {
            Some(row) if used + width <= most + 0.01 => (row.end, used) = (n + 1, used + width),
            _ => {
                rows.push(n..n + 1);
                used = *width;
            }
        }
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    const WIDE: Option<(f32, f32)> = Some((1600.0, 1000.0));

    #[test]
    fn the_last_one_used_comes_first() {
        let mut used = Used::default();
        assert_eq!(used.order(&[1, 2, 3]), [1, 2, 3], "nothing is known yet");
        used.came_to_front(3);
        used.came_to_front(2);
        used.came_to_front(3);
        // 9 lies above all others all the time, and was never used.
        assert_eq!(used.order(&[9, 3, 2, 1]), [3, 2, 9, 1]);
        used.put_away(3);
        assert_eq!(used.order(&[9, 2, 1, 3]), [2, 9, 1, 3], "it was minimised");
        assert_eq!(used.order(&[1]), [1]);
        assert_eq!(used.order(&[1, 2]), [1, 2], "2 was gone meanwhile");
    }

    #[test]
    fn a_first_press_goes_to_the_window_before() {
        let start = |front, back| Switch::new(vec![1, 2, 3], front, back).unwrap().chosen().unwrap();
        assert_eq!(start(Some(1), false), 2);
        assert_eq!(start(Some(1), true), 3);
        // The desktop is in front, or a window that the dock does not list.
        assert_eq!(start(None, false), 1);
        assert_eq!(start(Some(7), false), 1);
        assert_eq!(Switch::new(vec![1], Some(1), false).unwrap().chosen(), Some(1));
        assert_eq!(Switch::new(vec![], None, false), None);
    }

    #[test]
    fn tab_goes_round_and_stops_at_the_end_while_held() {
        let mut switch = Switch::new(vec![1, 2, 3], Some(1), false).unwrap();
        switch.step(false, true);
        switch.step(false, true);
        assert_eq!(switch.chosen(), Some(3));
        switch.step(false, false);
        assert_eq!(switch.chosen(), Some(1));
        switch.step(true, true);
        assert_eq!(switch.chosen(), Some(1));
        switch.step(true, false);
        assert_eq!(switch.chosen(), Some(3));
    }

    #[test]
    fn a_window_that_closes_leaves_the_next_one_chosen() {
        let mut switch = Switch::new(vec![1, 2, 3, 4], Some(1), false).unwrap();
        switch.choose(3);
        assert!(switch.keep(|window| window != 1));
        assert_eq!(switch.chosen(), Some(3), "another one is gone");
        assert!(switch.keep(|window| window != 3));
        assert_eq!(switch.chosen(), Some(4));
        assert!(switch.keep(|window| window != 4));
        assert_eq!(switch.chosen(), Some(2));
        assert!(!switch.keep(|_| false));
        assert!(!switch.choose(9));
        assert_eq!(switch.chosen(), Some(2));
    }

    #[test]
    fn all_windows_stay_in_their_order_when_others_come() {
        let mut all = Switch::all(vec![1, 2, 3]);
        all.choose(2);
        all.renew(&[9, 3, 2, 1]);
        assert_eq!((all.windows(), all.chosen()), (&[1, 2, 3, 9][..], Some(2)));
        all.renew(&[3, 9]);
        assert_eq!((all.windows(), all.chosen()), (&[3, 9][..], Some(3)), "the next one");
        // The last one is closed, or the desktop is empty.
        all.renew(&[]);
        assert_eq!(all.chosen(), None);
        all.step(true, false);
        all.step(false, false);
        all.step(false, true);
        all.toward(Way::Up, &Laid::default(), 0);
        all.turn_page(false, false, 4);
        assert_eq!(all.chosen(), None);
        all.renew(&[5]);
        assert_eq!(all.chosen(), Some(5));
    }

    #[test]
    fn a_few_windows_stand_in_one_row() {
        let laid = lay(&[WIDE, None, Some((400.0, 900.0))], (1700.0, 900.0));
        assert_eq!(laid.rows.len(), 1);
        assert_eq!(laid.size.1, TALL.end + NAME + 3.0 * EDGE);
        for pair in laid.tiles.windows(2) {
            assert_eq!(pair[0][2], pair[1][0]);
        }
        let [l, t, r, b] = laid.picture(0);
        assert_eq!((r - l, b - t), (240.0, 150.0), "as the window is");
    }

    #[test]
    fn too_many_windows_are_turned_like_pages() {
        let mut all = Switch::all((1..=61).collect());
        assert_eq!(all.sheet(60), Sheet { shown: 0..31, page: 0, pages: 2 });
        all.turn_page(false, false, 60);
        assert_eq!((all.chosen(), all.sheet(60).shown), (Some(32), 31..61));
        all.turn_page(true, true, 60);
        assert_eq!(all.chosen(), Some(31), "with the arrow it goes on beside the last one");
        all.turn_page(true, false, 60);
        assert_eq!(all.chosen(), Some(32), "and around");
        for count in 0..200 {
            for most in [1, 16, 24, 60] {
                let (mut all, mut seen) = (Switch::all((0..count).collect()), Vec::new());
                let pages = all.sheet(most).pages;
                for page in 0..pages {
                    let sheet = all.sheet(most);
                    assert!(
                        sheet.page == page
                            && sheet.shown.len() <= most
                            && sheet.shown.contains(&all.at()) == (count > 0)
                    );
                    seen.extend(sheet.shown);
                    all.turn_page(false, false, most);
                }
                assert!(seen.into_iter().eq(0..count as usize), "{count} {most}");
                assert_eq!(all.at(), 0);
            }
        }
    }

    #[test]
    fn what_fits_for_certain_does() {
        for room in [(1800.0, 1000.0), (1000.0, 600.0), (700.0, 900.0), (1340.0, 640.0)] {
            let most = fits(room);
            let laid = lay(&vec![Some((3000.0, 500.0)); most], room);
            assert!(most >= 30 && laid.size.1 <= room.1 + 0.1, "{most} in {room:?}: {:?}", laid.size);
        }
        assert_eq!(fits((0.0, 0.0)), 1);
    }

    #[test]
    fn many_windows_always_fit() {
        for count in 1..60 {
            for room in [(1800.0, 1000.0), (1000.0, 600.0), (700.0, 900.0)] {
                let sizes: Vec<_> = (0..count).map(|n| [WIDE, None, Some((300.0, 900.0))][n % 3]).collect();
                let laid = lay(&sizes, room);
                assert_eq!(laid.tiles.len(), count);
                assert!(laid.size.0 <= room.0 + 0.1, "{count} in {room:?}: {:?}", laid.size);
                if count <= 24 {
                    assert!(laid.size.1 <= room.1 + 0.1, "{count} in {room:?}: {:?}", laid.size);
                }
                for tile in &laid.tiles {
                    assert!(tile[0] >= EDGE - 0.1 && tile[2] <= laid.size.0 - EDGE + 0.1, "{tile:?}");
                }
                assert_eq!(laid.rows.iter().map(ExactSizeIterator::len).sum::<usize>(), count);
            }
        }
    }

    #[test]
    fn rows_are_about_equally_long() {
        let laid = lay(&[WIDE; 8], (1900.0, 1000.0));
        assert_eq!(laid.rows, [0..4, 4..8]);
    }

    #[test]
    fn up_and_down_go_to_the_nearest_one() {
        let laid = lay(&[WIDE; 7], (1200.0, 1000.0));
        assert_eq!(laid.rows, [0..4, 4..7]);
        let mut switch = Switch::new((1..=7).collect(), Some(1), false).unwrap();
        switch.toward(Way::Up, &laid, 0);
        assert_eq!(switch.chosen(), Some(2), "nothing is above");
        switch.toward(Way::Down, &laid, 0);
        assert!([Some(5), Some(6)].contains(&switch.chosen()));
        switch.toward(Way::Up, &laid, 0);
        assert!([Some(1), Some(2)].contains(&switch.chosen()));
        switch.toward(Way::Right, &laid, 0);
        switch.toward(Way::Left, &laid, 0);
        assert!([Some(1), Some(2)].contains(&switch.chosen()));
    }
}
