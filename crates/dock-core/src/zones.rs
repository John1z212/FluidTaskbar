//! What stands at the left, in the middle and at the right of the bar, in the order the user wants.

use serde_json::{Value, json};

use crate::{
    file::{Object, Reader},
    speech::told,
    widgets::{Place, Widget, Widgets},
};

/// One thing the user can move along the bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Block {
    Start,
    /// All of the apps.
    Apps,
    Widget(Widget),
    /// The button for the small icons that are not on the bar.
    Drawer,
    /// The button for the widgets that are not on the bar.
    Store,
    /// The button for the settings.
    Settings,
    Clock,
}

/// Those with names of their own in the file, and what the user calls them.
const NAMES: [(Block, &str, (&str, &str)); 6] = [
    (Block::Start, "start", ("Nút Start", "Start button")),
    (Block::Apps, "apps", ("Hàng app", "Apps")),
    (Block::Drawer, "drawer", ("Khay hệ thống", "System tray")),
    (Block::Store, "store", ("Kho tiện ích", "Widgets")),
    (Block::Settings, "settings", ("Nút Cài đặt", "Settings button")),
    (Block::Clock, "clock", ("Đồng hồ", "Clock")),
];

impl Block {
    fn known(self) -> Option<&'static (Block, &'static str, (&'static str, &'static str))> {
        NAMES.iter().find(|(block, ..)| *block == self)
    }

    fn key(self) -> &'static str {
        if let Self::Widget(widget) = self { widget.key() } else { self.known().map_or("", |(_, key, _)| key) }
    }

    pub fn name(self) -> &'static str {
        if let Self::Widget(widget) = self { widget.name() } else { self.known().map_or("", |(.., name)| told(*name)) }
    }

    fn read(value: &Value) -> Option<Self> {
        let key = value.as_str()?;
        let known = NAMES.iter().find(|(_, known, _)| *known == key).map(|(block, ..)| *block);
        known.or_else(|| Widget::read(value).map(Self::Widget))
    }
}

/// Which way a block goes from where it stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Way {
    /// Past its neighbour in the same zone.
    Before,
    After,
    /// Over to the next zone.
    Left,
    Right,
}

/// What the user moved. Whatever is not in here has its usual place.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zones([Vec<Block>; 3]);

impl Zones {
    /// Everything that is on the bar, once.
    pub fn all(&self, widgets: &Widgets) -> [Vec<Block>; 3] {
        let there = |block: &Block| !matches!(block, Block::Widget(widget) if widgets.place(*widget) != Place::Dock);
        let mut all = self.0.each_ref().map(|zone| zone.iter().copied().filter(there).collect::<Vec<_>>());
        let find = |all: &[Vec<Block>; 3], block| {
            all.iter().enumerate().find_map(|(zone, list)| Some((zone, list.iter().position(|b| *b == block)?)))
        };
        // Start before the apps, the widgets before the drawer, then the button for the others beside
        // that of the settings, and the clock at the very end.
        if find(&all, Block::Start).is_none() {
            let (zone, at) = find(&all, Block::Apps).unwrap_or((1, 0));
            all[zone].insert(at, Block::Start);
        }
        if find(&all, Block::Apps).is_none() {
            let (zone, at) = find(&all, Block::Start).unwrap_or((1, 0));
            all[zone].insert(at + 1, Block::Apps);
        }
        if find(&all, Block::Clock).is_none() {
            all[2].push(Block::Clock);
        }
        if find(&all, Block::Settings).is_none() {
            let (zone, at) = find(&all, Block::Clock).unwrap_or((2, 0));
            all[zone].insert(at, Block::Settings);
        }
        if find(&all, Block::Store).is_none() {
            let (zone, at) = find(&all, Block::Settings).unwrap_or((2, 0));
            all[zone].insert(at, Block::Store);
        }
        if find(&all, Block::Drawer).is_none() {
            let (zone, at) = find(&all, Block::Store).unwrap_or((2, 0));
            all[zone].insert(at, Block::Drawer);
        }
        for widget in widgets.at(Place::Dock).map(Block::Widget) {
            if find(&all, widget).is_none() {
                let (zone, at) = find(&all, Block::Drawer).unwrap_or((2, 0));
                all[zone].insert(at, widget);
            }
        }
        all
    }

    /// Takes a block to the `at`th place of a zone, counted without the block itself.
    pub fn put(&mut self, widgets: &Widgets, block: Block, zone: usize, at: usize) {
        let mut all = self.all(widgets);
        all.iter_mut().for_each(|list| list.retain(|known| *known != block));
        let list = &mut all[zone.min(2)];
        list.insert(at.min(list.len()), block);
        self.0 = all;
    }

    /// Where a block stands: the zone and the place in it.
    pub fn find(&self, widgets: &Widgets, block: Block) -> Option<(usize, usize)> {
        let all = self.all(widgets);
        all.iter().enumerate().find_map(|(zone, list)| Some((zone, list.iter().position(|known| *known == block)?)))
    }

    /// Where it would be after one step this way. `None` if there is no such place.
    pub fn next(&self, widgets: &Widgets, block: Block, way: Way) -> Option<(usize, usize)> {
        let (zone, at) = self.find(widgets, block)?;
        let all = self.all(widgets);
        match way {
            Way::Before => Some((zone, at.checked_sub(1)?)),
            Way::After => (at + 1 < all[zone].len()).then_some((zone, at + 1)),
            Way::Left => zone.checked_sub(1).map(|zone| (zone, all[zone].len())),
            Way::Right => (zone < 2).then_some((zone + 1, 0)),
        }
    }

    pub fn read(from: &Reader, all: &Object) -> Self {
        let mut zones = Self::default();
        for (list, saved) in zones.0.iter_mut().zip(from.get(all, "zones", Value::as_array).into_iter().flatten()) {
            // One of a newer version may be missing here.
            list.extend(saved.as_array().into_iter().flatten().filter_map(Block::read));
        }
        let mut seen = Vec::new();
        for list in &mut zones.0 {
            list.retain(|block| {
                !seen.contains(block) && {
                    seen.push(*block);
                    true
                }
            });
        }
        zones
    }

    pub fn write(&self, all: &mut Object) {
        let keys = |list: &Vec<Block>| list.iter().map(|block| block.key()).collect::<Vec<_>>();
        all.insert("zones".into(), json!(self.0.each_ref().map(keys)));
    }
}

#[cfg(test)]
mod tests {
    use super::Block::{Apps, Clock, Drawer, Settings, Start, Store};
    use super::*;

    fn widgets(on: &[Widget]) -> Widgets {
        let mut widgets = Widgets::default();
        Widget::ALL.iter().for_each(|w| widgets.put(*w, if on.contains(w) { Place::Dock } else { Place::Off }));
        widgets
    }

    #[test]
    fn at_first_everything_stands_where_it_always_did() {
        let two = widgets(&[Widget::Music, Widget::Net]);
        let all = Zones::default().all(&two);
        let last = [Block::Widget(Widget::Music), Block::Widget(Widget::Net), Drawer, Store, Settings, Clock];
        assert_eq!(all, [vec![], vec![Start, Apps], last.to_vec()]);
    }

    #[test]
    fn a_block_goes_where_it_is_taken_and_the_others_keep_their_order() {
        let one = widgets(&[Widget::Music]);
        let music = Block::Widget(Widget::Music);
        let mut zones = Zones::default();
        zones.put(&one, Start, 0, 0);
        zones.put(&one, Clock, 0, 9);
        assert_eq!(zones.all(&one), [vec![Start, Clock], vec![Apps], vec![music, Drawer, Store, Settings]]);
        // One that comes later goes to the usual place, and one that went comes back to its own.
        let more = widgets(&[Widget::Music, Widget::Net]);
        assert_eq!(zones.all(&more)[2], [music, Block::Widget(Widget::Net), Drawer, Store, Settings]);
        zones.put(&one, music, 1, 0);
        assert_eq!(zones.all(&widgets(&[]))[1], [Apps]);
        assert_eq!(zones.all(&one)[1], [music, Apps]);
        assert_eq!(zones.find(&one, Apps), Some((1, 1)));
    }

    #[test]
    fn what_a_file_of_an_older_dock_does_not_know_stands_beside_the_settings() {
        let mut all = Object::new();
        all.insert("zones".into(), json!([["settings", "drawer"], ["start", "apps"], ["clock"]]));
        let zones = Zones::read(&Reader::default(), &all).all(&widgets(&[]));
        assert_eq!(zones[0], [Store, Settings, Drawer]);
    }

    #[test]
    fn a_step_goes_to_the_neighbour_or_the_next_zone_and_stops_at_the_ends() {
        let none = widgets(&[]);
        let mut zones = Zones::default();
        assert_eq!(zones.next(&none, Start, Way::Before), None);
        assert_eq!(zones.next(&none, Start, Way::After), Some((1, 1)));
        assert_eq!(zones.next(&none, Clock, Way::Right), None);
        assert_eq!(zones.next(&none, Drawer, Way::Left), Some((1, 2)));
        assert_eq!(zones.next(&none, Apps, Way::Right), Some((2, 0)));
        let (zone, at) = zones.next(&none, Start, Way::After).unwrap();
        zones.put(&none, Start, zone, at);
        assert_eq!(zones.all(&none)[1], [Apps, Start]);
    }

    #[test]
    fn the_file_is_read_as_it_was_written_and_nothing_is_there_twice() {
        let one = widgets(&[Widget::Music]);
        let mut zones = Zones::default();
        zones.put(&one, Clock, 0, 0);
        let mut all = Object::new();
        zones.write(&mut all);
        assert_eq!(Zones::read(&Reader::default(), &all), zones);
        for odd in [json!([["clock", "clock", "new thing", 3], "x"]), json!([[], [], [], ["clock"]]), json!(7)] {
            all.insert("zones".into(), odd);
            let all = Zones::read(&Reader::default(), &all).all(&one);
            let count = |block| all.iter().flatten().filter(|b| **b == block).count();
            let each = [Start, Apps, Drawer, Store, Settings, Clock, Block::Widget(Widget::Music)];
            assert!(each.into_iter().all(|b| count(b) == 1));
        }
    }
}
