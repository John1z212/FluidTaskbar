//! Where everything stands on the bar, at 96 dpi.

use crate::{WindowId, apps::AppKey, tray, widgets::Widget};

/// Nobody can read a shorter title.
const SHORTEST: f32 = 36.0;
/// Free space at both ends of the bar.
pub const PADDING: f32 = 8.0;
/// Smaller than this an icon is hard to hit and hard to tell apart.
const SMALLEST: f32 = 34.0;
/// An icon keeps this far from the edges of its cell, together.
const CLEAR: f32 = 4.0;
/// The line between two zones, with the space around it.
const LINE: f32 = 15.0;
/// Two pieces of glass are at least so far apart, with the free space at their ends.
const APART: f32 = 2.0 * PADDING + 8.0;
/// The buttons of the drawer, of the widgets, and of the settings.
const DRAWER: f32 = 34.0;
/// The small icon of a program in the background.
const SMALL: f32 = 30.0;
/// Widgets go off the bar before icons get closer than this part of what is wanted.
const TIGHT: f32 = 0.85;

/// What the user can put into a zone, and how wide it is unless that is known here.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Part {
    Start,
    /// All of the apps.
    Apps,
    /// This one of them, or a window of it with at most so much room for its title.
    App(usize),
    Window(usize, WindowId, f32),
    Widget(Widget, f32),
    Tray(tray::Key),
    /// Shows the small icons that are not on the bar.
    Drawer,
    /// Shows the widgets that are not.
    Store,
    Settings,
    Clock(f32),
    /// Tells of a newer version of the dock. No user puts it anywhere: it comes and goes by itself.
    Update(f32),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum ItemKey {
    Start,
    App(AppKey),
    /// A window of an app, if they do not share its icon.
    Window(AppKey, WindowId),
    Widget(Widget),
    Tray(tray::Key),
    Drawer,
    Store,
    Settings,
    Clock,
    Update,
    /// Between the middle and the zone at this end.
    Line(End),
    /// Free space on this side of the middle, on a bar that is wider than what stands on it.
    Gap(End),
}

impl ItemKey {
    /// The app that this is the icon or a window of.
    pub fn app(&self) -> Option<&AppKey> {
        if let Self::App(app) | Self::Window(app, _) = self { Some(app) } else { None }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum End {
    Left,
    Right,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Cell {
    pub key: ItemKey,
    /// Its left edge, from the left end of the bar.
    pub x: f32,
    pub width: f32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub width: f32,
    /// How large the icons are.
    pub icon: f32,
    /// How much room the title of a window has.
    pub title: f32,
    /// Widgets there was no room for.
    pub dropped: Vec<Widget>,
}

/// How the user wants the icons to stand.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fit {
    /// The side of an icon, and how wide its cell is.
    pub icon: f32,
    pub room: f32,
    /// How wide the bar can be, and whether it always is.
    pub most: f32,
    pub wide: bool,
    /// Whether the zones of a wide bar are pieces of their own.
    pub split: bool,
}

/// The zones at the left, in the middle and at the right, no wider than there is room as long
/// as the icons do not get too small. The last widgets go off the bar before the icons get
/// crowded. On a bar as wide as it can be the middle keeps to the middle and the others to the
/// ends.
pub fn row(zones: [&[Part]; 3], apps: &[AppKey], Fit { icon, room, most, wide, split }: Fit) -> Row {
    let widget = |part: &Part| if let Part::Widget(widget, _) = part { Some(*widget) } else { None };
    let widgets: Vec<Widget> = zones.iter().copied().flatten().filter_map(widget).collect();
    let most = most - 2.0 * PADDING;
    let apart = if wide && split { APART } else { LINE };
    let mut stay = widgets.len();
    let (cell, title, zones) = loop {
        let there = |part: &&Part| match part {
            Part::Widget(widget, _) => widgets[..stay].contains(widget),
            _ => true,
        };
        let shown = zones.map(|zone| zone.iter().filter(there).copied().collect::<Vec<_>>());
        let (mut icons, mut titles, mut longest) = (0, 0, 0.0_f32);
        let mut rest = apart * shown.iter().filter(|zone| !zone.is_empty()).count().max(1) as f32 - apart;
        for part in shown.iter().flatten() {
            match part {
                Part::Start | Part::App(_) => icons += 1,
                Part::Apps => icons += apps.len(),
                Part::Window(.., wide) => (icons, titles, longest) = (icons + 1, titles + 1, longest.max(*wide)),
                Part::Drawer | Part::Store | Part::Settings => rest += DRAWER,
                Part::Tray(_) => rest += SMALL,
                Part::Widget(_, wide) | Part::Clock(wide) | Part::Update(wide) => rest += wide,
            }
        }
        let cell = (most - rest) / icons.max(1) as f32;
        if cell >= room * TIGHT || stay == 0 {
            let cell = cell.clamp(SMALLEST, room);
            // The titles share what the icons leave.
            let title = ((most - rest - cell * icons as f32) / titles.max(1) as f32).min(longest);
            break (cell, if title < SHORTEST { 0.0 } else { title }, shown);
        }
        stay -= 1;
    };
    let [mut left, middle, mut right] = zones.map(|zone| {
        let mut cells = Vec::new();
        for part in zone {
            match part {
                Part::Start => cells.push((ItemKey::Start, cell)),
                Part::Apps => cells.extend(apps.iter().map(|app| (ItemKey::App(app.clone()), cell))),
                Part::App(n) => cells.push((ItemKey::App(apps[n].clone()), cell)),
                Part::Window(n, window, _) => cells.push((ItemKey::Window(apps[n].clone(), window), cell + title)),
                Part::Widget(widget, wide) => cells.push((ItemKey::Widget(widget), wide)),
                Part::Tray(key) => cells.push((ItemKey::Tray(key), SMALL)),
                Part::Drawer => cells.push((ItemKey::Drawer, DRAWER)),
                Part::Store => cells.push((ItemKey::Store, DRAWER)),
                Part::Settings => cells.push((ItemKey::Settings, DRAWER)),
                Part::Clock(wide) => cells.push((ItemKey::Clock, wide)),
                Part::Update(wide) => cells.push((ItemKey::Update, wide)),
            }
        }
        cells
    });
    let mut between = [0.0; 2];
    if !left.is_empty() && !(middle.is_empty() && right.is_empty()) {
        between[0] = apart;
    }
    if !right.is_empty() && !middle.is_empty() {
        between[1] = apart;
    }
    if !(wide && split) {
        let line = |end, wide| (wide > 0.0).then_some((ItemKey::Line(end), wide));
        left.extend(line(End::Left, between[0]));
        right.splice(0..0, line(End::Right, between[1]));
        between = [0.0; 2];
    }
    let [before, inner, after] = [&left, &middle, &right].map(|cells| cells.iter().map(|(_, wide)| wide).sum::<f32>());
    let free = (most - before - inner - after - between[0] - between[1]).max(0.0);
    let first = ((most - inner) / 2.0 - before - between[0]).clamp(0.0, free);
    let gap = |end, width| wide.then_some((ItemKey::Gap(end), width));
    let all = left.into_iter().chain(gap(End::Left, first + between[0])).chain(middle);
    let all = all.chain(gap(End::Right, free - first + between[1]));
    let mut x = PADDING;
    let cells = all.chain(right).map(|(key, width)| {
        x += width;
        Cell { key, x: x - width, width }
    });
    let cells = cells.collect();
    let (icon, dropped) = ((cell * icon / room).min(cell - CLEAR), widgets[stay..].to_vec());
    Row { cells, width: x + PADDING, icon, title, dropped }
}

#[cfg(test)]
mod tests {
    use super::*;

    const USUAL: Fit = Fit { icon: 30.0, room: 48.0, most: 1892.0, wide: false, split: false };

    const ICONS: [Part; 2] = [Part::Start, Part::Apps];
    const CLOCK: [Part; 1] = [Part::Clock(76.0)];
    const MUSIC: Part = Part::Widget(Widget::Music, 170.0);
    const SYSTEM: Part = Part::Widget(Widget::System, 60.0);
    const QUICK: Part = Part::Widget(Widget::Quick, 80.0);
    const WIDGETS: [Part; 5] = [MUSIC, SYSTEM, QUICK, Part::Drawer, Part::Clock(42.0)];

    /// As the dock stands until the user says otherwise.
    fn usual(count: usize, right: &[Part], fit: Fit) -> Row {
        row([&[], &ICONS, right], &apps(count), fit)
    }

    fn apps(n: usize) -> Vec<AppKey> {
        (0..n).map(|i| AppKey::new(None, &format!("{i}.exe"))).collect()
    }

    #[test]
    fn five_apps_and_a_clock() {
        let row = usual(5, &CLOCK, USUAL);
        assert_eq!((row.width, row.icon, row.cells.len()), (395.0, 30.0, 8));
        assert_eq!((row.cells[0].x, row.cells[1].x, row.cells[7].x), (8.0, 56.0, 311.0));
    }

    #[test]
    fn a_crowded_row_shrinks_its_cells() {
        let row = usual(5, &CLOCK, Fit { most: 347.0, ..USUAL });
        assert_eq!((row.width, row.icon, row.cells[1].width), (347.0, 25.0, 40.0));
    }

    #[test]
    fn titles_give_way_before_the_icons_do() {
        let parts = [Part::Start, Part::App(0), Part::Window(1, 7, 100.0), Part::Window(1, 8, 100.0)];
        let titled = |most| row([&[], &parts, &CLOCK], &apps(2), Fit { most, ..USUAL });
        let wide = titled(1892.0);
        assert_eq!(wide.cells[2].key, ItemKey::Window(apps(2)[1].clone(), 7));
        assert_eq!((wide.cells[1].width, wide.cells[2].width), (48.0, 148.0));
        let less = titled(wide.width - 60.0);
        assert_eq!((less.cells[1].width, less.cells[2].width, less.title), (48.0, 118.0, 70.0));
        let none = titled(wide.width - 180.0);
        assert_eq!((none.cells[2].width, none.title), (48.0, 0.0), "too short to read");
    }

    #[test]
    fn cells_never_get_smaller_than_34() {
        assert_eq!(usual(99, &CLOCK, Fit { most: 800.0, ..USUAL }).cells[3].width, 34.0);
    }

    #[test]
    fn icons_are_as_large_and_as_far_apart_as_they_are_set() {
        let row = usual(5, &CLOCK, Fit { icon: 36.0, room: 40.0, ..USUAL });
        assert_eq!((row.icon, row.cells[1].width, row.width), (36.0, 40.0, 347.0));
    }

    #[test]
    fn large_icons_of_many_apps_still_fit_the_screen() {
        for (n, most) in [(20, 1343.0), (30, 1343.0), (20, 1000.0)] {
            let row = usual(n, &CLOCK, Fit { icon: 36.0, room: 64.0, most, ..USUAL });
            assert!(row.width <= most + 0.01, "{n} apps: {}", row.width);
            assert!(row.icon <= row.cells[1].width - 4.0);
        }
    }

    #[test]
    fn on_a_wide_bar_the_icons_stand_in_the_middle_and_the_clock_at_the_end() {
        let row = usual(5, &CLOCK, Fit { wide: true, ..USUAL });
        assert_eq!(row.width, 1892.0);
        let (first, last) = (&row.cells[1], &row.cells[6]);
        assert_eq!((first.key.clone(), first.x + last.x + last.width), (ItemKey::Start, 1892.0));
        let clock = row.cells.last().unwrap();
        assert_eq!((clock.key.clone(), clock.x + clock.width), (ItemKey::Clock, 1884.0));
        assert!(row.cells.iter().all(|cell| cell.width >= 0.0));
    }

    #[test]
    fn a_wide_bar_that_is_full_leaves_no_gaps() {
        // The clock pushes the icons out of the middle before they get smaller.
        let crowded = usual(5, &CLOCK, Fit { wide: true, most: 400.0, ..USUAL });
        assert_eq!((crowded.width, crowded.cells[0].width, crowded.cells[7].width), (400.0, 5.0, 0.0));
        let full = usual(5, &CLOCK, Fit { wide: true, most: 347.0, ..USUAL });
        assert_eq!((full.width, full.cells[0].width, full.icon), (347.0, 0.0, 25.0));
    }

    fn keys(row: &Row) -> Vec<ItemKey> {
        row.cells.iter().map(|cell| cell.key.clone()).filter(|key| !matches!(key, ItemKey::App(_))).collect()
    }

    #[test]
    fn widgets_stand_between_the_apps_and_the_clock() {
        let row = usual(5, &WIDGETS, USUAL);
        let [music, system, quick] = [Widget::Music, Widget::System, Widget::Quick].map(ItemKey::Widget);
        assert_eq!(
            keys(&row),
            [ItemKey::Start, ItemKey::Line(End::Right), music, system, quick, ItemKey::Drawer, ItemKey::Clock]
        );
        assert_eq!((row.width, row.icon, row.dropped.len()), (395.0 + 310.0, 30.0, 0));
    }

    #[test]
    fn a_newer_version_stands_right_before_the_clock_and_takes_nothing_away() {
        let row = usual(5, &[MUSIC, Part::Update(90.0), Part::Clock(42.0)], USUAL);
        let keys = keys(&row);
        assert_eq!(keys[keys.len() - 2..], [ItemKey::Update, ItemKey::Clock]);
        assert_eq!(row.dropped.len(), 0);
    }

    #[test]
    fn what_has_no_room_goes_into_the_drawer_before_icons_get_crowded() {
        let row = usual(5, &WIDGETS, Fit { most: 570.0, ..USUAL });
        assert_eq!(row.dropped, [Widget::System, Widget::Quick]);
        assert_eq!(keys(&row)[2..], [ItemKey::Widget(Widget::Music), ItemKey::Drawer, ItemKey::Clock]);
        assert!(row.width <= 570.0 && row.cells[1].width >= 48.0 * 0.85);
        let full = usual(30, &WIDGETS, Fit { most: 1343.0, ..USUAL });
        assert_eq!(full.dropped.len(), 3);
        assert!(full.width <= 1343.0, "{}", full.width);
    }

    #[test]
    fn pieces_of_glass_keep_apart_and_need_no_line() {
        let split = Fit { wide: true, split: true, ..USUAL };
        let three = row([&[Part::Start], &[Part::Apps], &CLOCK], &apps(3), split);
        assert!(!three.cells.iter().any(|cell| matches!(cell.key, ItemKey::Line(_))));
        let middle = &three.cells[3];
        assert_eq!((three.width, middle.x + middle.width / 2.0), (1892.0, 946.0));
        // Full, they still do not touch, and nothing reaches out of the screen.
        let full = row([&[Part::Start], &[Part::Apps], &CLOCK], &apps(30), Fit { most: 1300.0, ..split });
        let gaps = full.cells.iter().filter(|cell| matches!(cell.key, ItemKey::Gap(_)));
        assert!(gaps.map(|cell| cell.width).eq([24.0; 2]) && full.width <= 1300.0, "{}", full.width);
        // Without a middle there is one gap, not two.
        let ends = row([&[Part::Start], &[], &CLOCK], &[], Fit { most: 156.0, ..split });
        assert_eq!(ends.cells.iter().map(|cell| cell.width).sum::<f32>(), 140.0);
    }

    #[test]
    fn the_user_puts_everything_where_they_want_it() {
        let left = [Part::Clock(76.0), Part::Apps];
        let there = row([&left, &[MUSIC], &[Part::Start]], &apps(2), USUAL);
        let [music, line] = [ItemKey::Widget(Widget::Music), ItemKey::Line(End::Left)];
        assert_eq!(keys(&there), [ItemKey::Clock, line.clone(), music, ItemKey::Line(End::Right), ItemKey::Start]);
        assert_eq!(there.width, 16.0 + 76.0 + 3.0 * 48.0 + 170.0 + 30.0);
        // On a wide bar the middle is in the middle of the screen, the others are at its ends.
        let wide = row([&left, &[MUSIC], &[Part::Start]], &apps(2), Fit { wide: true, ..USUAL });
        let music = wide.cells.iter().find(|cell| cell.key == ItemKey::Widget(Widget::Music)).unwrap();
        assert_eq!(music.x + music.width / 2.0, 1892.0 / 2.0);
        assert_eq!((wide.width, wide.cells.last().map(|cell| cell.x)), (1892.0, Some(1892.0 - 8.0 - 48.0)));
        // An empty zone leaves no line behind.
        let one = row([&[Part::Start, Part::Apps], &[], &[]], &apps(1), USUAL);
        assert_eq!((keys(&one), one.width), (vec![ItemKey::Start], 112.0));
        let ends = row([&[Part::Start], &[], &CLOCK], &[], USUAL);
        assert_eq!(keys(&ends), [ItemKey::Start, line, ItemKey::Clock]);
    }
}
