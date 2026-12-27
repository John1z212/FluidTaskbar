//! What programs tell the taskbar about their small icons near the clock, as it comes.

/// Begins every such message.
const MARK: u32 = 0x3475_3423;
const HEAD: usize = 8;
const ADD: u32 = 0;
const MODIFY: u32 = 1;
const DELETE: u32 = 2;
const SET_VERSION: u32 = 4;
const HAS_CALLBACK: u32 = 1;
const HAS_ICON: u32 = 2;
const HAS_TIP: u32 = 4;
const HAS_STATE: u32 = 8;
const HAS_GUID: u32 = 0x20;
const HIDDEN: u32 = 1;
/// From this version on a program hears where it was clicked.
const TELLS_PLACE: u32 = 4;

/// Whose icon it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Own { window: u32, id: u32 },
    Guid([u8; 16]),
}

/// One icon.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub key: Key,
    pub window: u32,
    pub id: u32,
    pub callback: u32,
    /// A handle; it is worth something only as long as the program lives.
    pub icon: u32,
    pub tip: String,
    pub hidden: bool,
    pub version: u32,
}

/// What a message changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    /// This one is new, or has another picture or name.
    Seen(Key),
    Gone(Key),
    /// Nothing that can be seen.
    Nothing,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Tray {
    pub entries: Vec<Entry>,
}

fn number(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}

/// The text of `count` letters there, up to its end.
fn words(bytes: &[u8], at: usize, count: usize) -> Option<String> {
    let (units, _) = bytes.get(at..at + 2 * count)?.as_chunks::<2>();
    let units = units.iter().map(|unit| u16::from_le_bytes(*unit));
    Some(String::from_utf16_lossy(&units.take_while(|unit| *unit != 0).collect::<Vec<_>>()))
}

impl Tray {
    /// Takes over a message. `None` if it is none of these, or is cut off: then nothing changes.
    pub fn hear(&mut self, bytes: &[u8]) -> Option<Change> {
        if number(bytes, 0)? != MARK {
            return None;
        }
        let (what, nid) = (number(bytes, 4)?, bytes.get(HEAD..)?);
        let field = |at| number(nid, at);
        let (window, id, flags) = (field(4)?, field(8)?, field(12)?);
        let has = |flag| flags & flag != 0;
        let key = if has(HAS_GUID) { Key::Guid(nid.get(936..952)?.try_into().ok()?) } else { Key::Own { window, id } };
        let at = self.entries.iter().position(|entry| entry.key == key);
        Some(match (what, at) {
            (ADD | MODIFY, _) => {
                // A program that changes what was there before the dock came shows it that way.
                let new =
                    || Entry { key, window, id, callback: 0, icon: 0, tip: String::new(), hidden: false, version: 0 };
                let was = at.map_or_else(new, |at| self.entries[at].clone());
                let mut now = Entry { window, id, ..was.clone() };
                if has(HAS_CALLBACK) {
                    now.callback = field(16)?;
                }
                if has(HAS_ICON) {
                    now.icon = field(20)?;
                }
                if has(HAS_TIP) {
                    now.tip = words(nid, 24, 128)?;
                }
                if has(HAS_STATE) && field(284)? & HIDDEN != 0 {
                    now.hidden = field(280)? & HIDDEN != 0;
                }
                // The same handle may have another picture by now.
                let seen = has(HAS_ICON) || now != was || what == ADD;
                match at {
                    Some(at) => self.entries[at] = now,
                    None => self.entries.push(now),
                }
                if seen { Change::Seen(key) } else { Change::Nothing }
            }
            (DELETE, Some(at)) => {
                self.entries.remove(at);
                Change::Gone(key)
            }
            (SET_VERSION, Some(at)) => {
                self.entries[at].version = field(800)?;
                Change::Nothing
            }
            _ => Change::Nothing,
        })
    }
}

/// What the user does to an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Left,
    Twice,
    Middle,
    Right,
}

impl Entry {
    /// The messages its program waits for, as Windows numbers them: the two parameters of each.
    pub fn answers(&self, click: Click, (x, y): (i32, i32)) -> Vec<(usize, isize)> {
        const SELECT: u32 = 0x400;
        const CONTEXT: u32 = 0x7B;
        let modern = self.version >= TELLS_PLACE;
        let messages: &[u32] = match click {
            Click::Left if modern => &[0x201, 0x202, SELECT],
            Click::Left => &[0x201, 0x202],
            Click::Twice => &[0x203, 0x202],
            Click::Middle => &[0x207, 0x208],
            Click::Right if self.version >= 3 => &[0x204, 0x205, CONTEXT],
            Click::Right => &[0x204, 0x205],
        };
        let place = ((y as u32 & 0xFFFF) << 16 | x as u32 & 0xFFFF) as usize;
        let (first, own) = if modern { (place, self.id << 16) } else { (self.id as usize, 0) };
        messages.iter().map(|what| (first, (own | what) as isize)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(what: u32, id: u32, flags: u32, fill: impl Fn(&mut [u8])) -> Vec<u8> {
        let mut bytes = vec![0; HEAD + 956];
        let mut put = |at: usize, value: u32| bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
        [(0, MARK), (4, what), (HEAD, 956), (HEAD + 4, 77), (HEAD + 8, id), (HEAD + 12, flags)]
            .into_iter()
            .for_each(|(at, value)| put(at, value));
        fill(&mut bytes[HEAD..]);
        bytes
    }

    fn write(nid: &mut [u8], at: usize, value: u32) {
        nid[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }

    #[test]
    fn an_icon_comes_changes_and_goes() {
        let (mut tray, key) = (Tray::default(), Key::Own { window: 77, id: 5 });
        let new = message(ADD, 5, HAS_CALLBACK | HAS_ICON | HAS_TIP, |nid| {
            write(nid, 16, 0x8001);
            write(nid, 20, 42);
            "Âm"
                .encode_utf16()
                .enumerate()
                .for_each(|(n, u)| nid[24 + 2 * n..26 + 2 * n].copy_from_slice(&u.to_le_bytes()));
        });
        assert_eq!(tray.hear(&new), Some(Change::Seen(key)));
        let one = &tray.entries[0];
        assert_eq!((one.callback, one.icon, one.tip.as_str(), one.hidden), (0x8001, 42, "Âm", false));
        let hides = message(MODIFY, 5, HAS_STATE, |nid| {
            write(nid, 280, HIDDEN);
            write(nid, 284, HIDDEN);
        });
        assert_eq!(tray.hear(&hides), Some(Change::Seen(key)));
        assert!(tray.entries[0].hidden && tray.entries[0].tip == "Âm");
        assert_eq!(tray.hear(&hides), Some(Change::Nothing));
        assert_eq!(tray.hear(&message(SET_VERSION, 5, 0, |nid| write(nid, 800, 4))), Some(Change::Nothing));
        assert_eq!(tray.entries[0].version, 4);
        assert_eq!(tray.hear(&message(DELETE, 5, 0, |_| ())), Some(Change::Gone(key)));
        assert_eq!((tray.entries.len(), tray.hear(&message(DELETE, 5, 0, |_| ()))), (0, Some(Change::Nothing)));
    }

    #[test]
    fn what_is_too_short_or_foreign_is_left_alone() {
        let mut tray = Tray::default();
        let new = message(ADD, 5, HAS_TIP, |_| ());
        assert_eq!((tray.hear(&new[..40]), tray.hear(&[0; 964]), tray.hear(&[])), (None, None, None));
        assert!(tray.hear(&new).is_some());
    }

    #[test]
    fn a_program_hears_a_click_the_way_it_asked_for() {
        let entry = |version| Entry {
            key: Key::Own { window: 1, id: 9 },
            window: 1,
            id: 9,
            callback: 1,
            icon: 0,
            tip: String::new(),
            hidden: false,
            version,
        };
        assert_eq!(entry(0).answers(Click::Right, (3, 4)), [(9, 0x204), (9, 0x205)]);
        let place = 4 << 16 | 3;
        assert_eq!(entry(4).answers(Click::Right, (3, 4)).last(), Some(&(place, 9 << 16 | 0x7B)));
        assert_eq!(entry(4).answers(Click::Left, (-1, 0)).last(), Some(&(0xFFFF, 9 << 16 | 0x400)));
    }

    #[test]
    fn a_message_that_is_cut_off_leaves_no_half_an_icon() {
        let mut tray = Tray::default();
        let new = message(ADD, 5, HAS_CALLBACK | HAS_ICON | HAS_TIP, |nid| write(nid, 16, 7));
        for end in 0..HEAD + 24 + 256 {
            assert_eq!(tray.hear(&new[..end]), None, "{end}");
            assert_eq!(tray, Tray::default(), "{end}");
        }
        assert!(tray.hear(&new).is_some());
        let was = tray.clone();
        let other = message(MODIFY, 5, HAS_CALLBACK | HAS_TIP, |nid| write(nid, 16, 8));
        assert_eq!((tray.hear(&other[..HEAD + 100]), &tray), (None, &was));
    }
}
