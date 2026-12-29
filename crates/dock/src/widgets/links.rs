//! What the quick settings open in their own place: the networks around, the Bluetooth devices,
//! and all that plays and hears. Lengths are in units of 1/96 inch.

use dock_core::{
    speech::say,
    wifi::{Lock, Network, can_be_password},
};
use dock_system::{
    bluetooth::{Friend, Kind},
    links::{Link, Net},
};

use super::{
    sheet::{L, R, ROW, Sheet},
    wifi_sign,
};
use crate::{
    content::Content,
    page::{DEEP, FILL, Face, GROOVE, INK, LINE, SOFT, Then, block, id, symbol},
    text_field::TextField,
};

/// No more networks than this are worth a look.
const MOST: usize = 14;
const LOCKED: char = '\u{E72E}';
const NEXT: char = '\u{E76C}';

/// What the panel of the quick settings shows now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Room {
    #[default]
    All,
    Wifi,
    Bluetooth,
    Sound,
    /// The colours that were picked from the screen.
    Colours,
}

/// Half of the panel: a click on it switches, one on its end opens what there is to choose.
pub struct Door<'a> {
    pub sign: char,
    pub name: &'static str,
    pub says: &'a str,
    pub on: bool,
    pub turns: fn(&mut Content, bool),
    pub room: Option<Room>,
}

impl Content {
    /// Goes to another part of the quick settings, or back.
    pub fn enter(&mut self, room: Room) -> Then {
        self.shelf.room = room;
        self.pick_network(None);
        Then::Stay
    }

    /// This network shows what can be done with it.
    fn pick_network(&mut self, picked: Option<Vec<u8>>) {
        self.type_anew();
        (self.shelf.field, self.shelf.picked, self.shelf.auto) = (TextField::secret(), picked, true);
    }

    fn click_network(&mut self, network: &Network) -> Then {
        if self.shelf.picked.as_ref() == Some(&network.id) {
            self.pick_network(None);
        } else if network.on || network.known.is_none() && !network.lock.is_open() {
            self.pick_network(Some(network.id.clone()));
        } else {
            self.pick_network(None);
            self.shelf.join(network.clone(), None);
        }
        Then::Stay
    }

    /// Joins the network whose password was typed.
    pub fn join_typed(&mut self) -> Then {
        let picked = self.shelf.picked.as_ref();
        let network = self.shelf.known.around.list.iter().find(|one| Some(&one.id) == picked).cloned();
        let typed = self.shelf.field.text().to_string();
        if !can_be_password(&typed) {
            self.shelf.wrong = true;
        } else if let Some(network) = network {
            let network = Network { auto: self.shelf.auto, ..network };
            self.pick_network(None);
            self.shelf.join(network, Some(typed));
        }
        Then::Stay
    }
}

/// How wide and how tall a switch is.
const SWITCH: (f32, f32) = (38.0, 22.0);

impl Sheet<'_> {
    /// The way back, a name, and a switch for all of it.
    pub fn head(&mut self, name: &'static str, on: Option<bool>, turns: fn(&mut Content, bool)) {
        let (t, b, middle) = (self.y - 4.0, self.y + 28.0, self.y + 12.0);
        let end = if on.is_some() { R - SWITCH.0 - 12.0 } else { R };
        self.put("back", [L - 8.0, t, end, b], Face::Area).does(|content| content.enter(Room::All));
        self.put("back sign", [L - 2.0, t, L + 14.0, b], symbol('\u{E76B}', 12.0, INK));
        self.left(("title", name), [L + 24.0, t, end, b], name, (15.0, 600, INK));
        if let Some(on) = on {
            self.put("switch", [R - SWITCH.0 - 8.0, t, R + 8.0, b], Face::Area).does(move |content| {
                turns(content, !on);
                Then::Stay
            });
            self.switch("all", middle, on);
        }
        self.y = b + 8.0;
    }

    /// What a switch at the right edge looks like.
    fn switch(&mut self, key: &str, middle: f32, on: bool) {
        let (l, half) = (R - SWITCH.0, SWITCH.1 / 2.0);
        let (bed, ink, x) = if on { (self.accent(1.0), DEEP, R - 11.0) } else { (GROOVE, INK, l + 11.0) };
        self.put(("switch bed", key), [l, middle - half, R, middle + half], block(half, bed));
        self.put(("switch knob", key), [x - 8.0, middle - 8.0, x + 8.0, middle + 8.0], block(8.0, ink));
    }

    /// Whether Windows joins the network above by itself.
    fn by_itself(&mut self, on: bool, turns: fn(&mut Content, bool)) {
        let (t, b) = (self.y, self.y + ROW);
        self.area("by itself", ROW, move |content| {
            turns(content, !on);
            Then::Stay
        });
        self.left(
            "by itself name",
            [L, t, R - SWITCH.0 - 12.0, b],
            say("Tự kết nối", "Connect automatically"),
            (13.0, 400, INK),
        );
        self.switch("by itself", (t + b) / 2.0, on);
        self.y = b + 6.0;
    }

    pub fn door(&mut self, (l, r): (f32, f32), door: &Door) {
        const TALL: f32 = 52.0;
        let Door { sign, name, says, on, turns, room } = *door;
        let (t, b, split) = (self.y, self.y + TALL, if room.is_some() { r - 30.0 } else { r - 6.0 });
        let (ink, soft) = if on { (DEEP, DEEP) } else { (INK, SOFT) };
        let bed = if on { self.accent(0.92) } else { FILL };
        self.put(("tile", name), [l, t, r, b], block(13.0, bed)).does(move |content| {
            turns(content, !on);
            Then::Stay
        });
        self.put(("tile sign", name), [l + 10.0, t, l + 30.0, b], symbol(sign, 16.0, ink));
        self.left(("tile name", name), [l + 38.0, t + 7.0, split - 2.0, t + 27.0], name, (12.5, 600, ink));
        self.left(("tile says", name), [l + 38.0, t + 26.0, split - 2.0, t + 44.0], says, (11.5, 400, soft));
        let Some(room) = room else { return };
        let line = if on { [0.0, 0.0, 0.0, 0.18] } else { LINE };
        self.put(("tile split", name), [split, t + 12.0, split + 1.0, b - 12.0], block(0.0, line));
        self.put(("tile more", name), [split, t, r, b], Face::Area).does(move |content| content.enter(room));
        self.put(("tile more sign", name), [split, t, r, b], symbol(NEXT, 10.0, ink));
    }

    pub fn networks(&mut self) {
        let (on, around) = (self.known.links.wifi, &self.known.around);
        self.head("Wi-Fi", on, |content, on| content.shelf.turn(Link::Wifi, on));
        if on == Some(false) {
            self.nothing(&[say("Wi-Fi đang tắt.", "Wi-Fi is off.")]);
        } else if around.hidden {
            self.nothing(&[
                say("Windows chỉ cho thấy các mạng", "Windows shows the networks only"),
                say("khi Vị trí được bật.", "while Location is on."),
            ]);
            self.link('\u{E81D}', say("Bật Vị trí", "Turn on Location"), "ms-settings:privacy-location");
        } else if around.list.is_empty() {
            self.nothing(&[say("Đang tìm mạng…", "Looking for networks…")]);
        } else {
            self.list(|sheet| around.list.iter().take(MOST).for_each(|network| sheet.network(network)));
        }
        self.line("end");
        self.link('\u{E713}', say("Cài đặt Wi-Fi", "Wi-Fi settings"), "ms-settings:network-wifi");
    }

    fn network(&mut self, network: &Network) {
        let (around, shelf) = (&self.known.around, &self.content.shelf);
        let picked = shelf.picked.as_ref() == Some(&network.id);
        let joining = around.joining.as_ref() == Some(&network.id);
        let failed = around.failed.as_ref().filter(|(id, _)| *id == network.id).map(|(_, key)| *key);
        let (t, b, key) = (self.y, self.y + ROW, id(("network", &network.id)));
        let wanted = network.clone();
        if network.lock == Lock::Other && !network.on && network.known.is_none() {
            // It asks for more than a password, and Windows knows how.
            self.area(key, ROW, |_| {
                dock_system::actions::open("ms-settings:network-wifi", |_| {});
                Then::Leave
            });
        } else {
            self.area(key, ROW, move |content| content.click_network(&wanted));
        }
        let ink = if network.on { self.accent(1.0) } else { INK };
        self.put((key, "sign"), [L, t, L + 20.0, b], symbol(wifi_sign(network.bars), 15.0, ink));
        let says = match failed {
            _ if joining => say("Đang nối…", "Joining…"),
            Some(true) => say("Sai mật khẩu", "Wrong password"),
            Some(false) => say("Không nối được", "Could not join"),
            None if network.on => say("Đã nối", "Connected"),
            None if network.known.is_some() => say("Đã lưu", "Saved"),
            None => "",
        };
        let end = if says.is_empty() { R - 24.0 } else { R - 108.0 };
        self.left(
            (key, "name"),
            [L + 32.0, t, end, b],
            &*network.name,
            (13.0, if network.on { 600 } else { 400 }, INK),
        );
        if !says.is_empty() {
            let colour = if failed.is_some() && !joining { super::HOT } else { SOFT };
            self.right((key, "says"), [R - 106.0, t, R, b], says, (12.0, 400, colour));
        } else if !network.lock.is_open() {
            self.put((key, "lock"), [R - 18.0, t, R, b], symbol(LOCKED, 11.0, SOFT));
        }
        self.y = b;
        if !picked {
            return;
        }
        self.y += 2.0;
        if network.on {
            if network.known.is_some() {
                self.by_itself(network.auto, |content, on| content.shelf.set_auto(on));
            }
            let forgets = (say("Quên mạng", "Forget"), true);
            self.tiles(&[(say("Ngắt", "Disconnect"), false), forgets], |content, forgets| {
                content.shelf.leave_network(forgets);
                content.pick_network(None);
            });
            return;
        }
        self.password();
        self.by_itself(shelf.auto, |content, on| content.shelf.auto = on);
        self.tiles(&[(say("Nối", "Join"), ())], |content, ()| _ = content.join_typed());
    }

    /// Where the password is typed, with an eye that shows it.
    fn password(&mut self) {
        const TALL: f32 = 38.0;
        let (content, t) = (self.content, self.y);
        let (b, eye) = (t + TALL, [R - TALL, t, R, t + TALL]);
        let hint = say("Mật khẩu", "Password");
        let at = [L, t, R - TALL - 8.0, b];
        content.shelf.field.put(&mut self.page, at, LOCKED, hint, content.caret(), self.width);
        let shown = !content.shelf.field.secret;
        let (ink, bed) = if shown { (DEEP, self.accent(0.92)) } else { (INK, FILL) };
        self.put("eye", eye, block(11.0, bed)).does(move |content| {
            content.shelf.field.secret = shown;
            Then::Stay
        });
        self.put("eye sign", eye, symbol('\u{E7B3}', 15.0, ink));
        self.y = b + 6.0;
        if content.shelf.wrong {
            self.example(say("Mật khẩu Wi-Fi có ít nhất 8 ký tự.", "A Wi-Fi password has at least 8 characters."));
        }
    }

    pub fn friends(&mut self) {
        let on = self.known.links.bluetooth;
        self.head("Bluetooth", on, |content, on| content.shelf.turn(Link::Bluetooth, on));
        let known = self.known;
        match &known.friends {
            _ if on == Some(false) => self.nothing(&[say("Bluetooth đang tắt.", "Bluetooth is off.")]),
            None => self.nothing(&[say("Đang tìm thiết bị…", "Looking for devices…")]),
            Some(list) if list.is_empty() => {
                self.nothing(&[say("Chưa ghép thiết bị nào.", "No device is paired yet.")]);
            }
            Some(list) => self.list(|sheet| list.iter().for_each(|friend| sheet.friend(friend))),
        }
        self.line("end");
        self.link('\u{E710}', say("Thêm thiết bị", "Add a device"), "ms-settings:bluetooth");
    }

    fn friend(&mut self, friend: &Friend) {
        let (t, b, key, on, which) =
            (self.y, self.y + ROW, id(("friend", friend.id, &friend.name)), friend.on, friend.id);
        let busy = self.content.shelf.calls == Some((which, !on));
        if friend.sounds {
            self.area(key, ROW, move |content| {
                content.shelf.connect(which, !on);
                Then::Stay
            });
        }
        let sign = match friend.kind {
            Kind::Sound => '\u{E7F6}',
            Kind::Mouse => '\u{E962}',
            Kind::Keyboard => '\u{E92E}',
            Kind::Pad => '\u{E7FC}',
            Kind::Phone => '\u{E8EA}',
            Kind::Other => '\u{E702}',
        };
        let ink = if on { self.accent(1.0) } else { INK };
        self.put((key, "sign"), [L, t, L + 20.0, b], symbol(sign, 15.0, ink));
        self.left((key, "name"), [L + 32.0, t, R - 108.0, b], &*friend.name, (13.0, if on { 600 } else { 400 }, INK));
        let says = match friend.battery {
            _ if busy && on => say("Đang ngắt…", "Letting go…").into(),
            _ if busy => say("Đang nối…", "Connecting…").into(),
            Some(percent) => format!("{percent}%"),
            None if on => say("Đã nối", "Connected").into(),
            None if friend.sounds => say("Bấm để nối", "Click to connect").into(),
            None => String::new(),
        };
        self.right((key, "says"), [R - 106.0, t, R, b], says, (12.0, 400, SOFT));
        self.y = b;
    }

    pub fn sound_room(&mut self) {
        self.head(say("Âm thanh", "Sound"), None, |_, _| {});
        self.sound();
    }
}

/// What stands on the door to the networks.
pub fn wifi_says(net: &Net, on: bool) -> &str {
    match net {
        _ if !on => say("Đang tắt", "Off"),
        Net::Wifi(_, name) if !name.is_empty() => name,
        _ => say("Chưa nối", "No network"),
    }
}

/// What stands on the door to the devices.
pub fn friends_say(friends: Option<&[Friend]>, on: bool) -> String {
    let mut there = friends.unwrap_or_default().iter().filter(|friend| friend.on);
    match (there.next(), there.count()) {
        _ if !on => say("Đang tắt", "Off").into(),
        (Some(friend), 0) => friend.name.clone(),
        (Some(_), more) => dock_core::says!("{} thiết bị", "{} devices", more + 1),
        (None, _) => say("Chưa nối", "No device").into(),
    }
}
