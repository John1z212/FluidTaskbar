//! What the input methods of Japanese, Chinese and Korean write at the moment, and what else they
//! could write.

/// What an input method tells of itself, in the words of Windows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Typing {
    pub open: bool,
    /// `IME_CMODE_…`
    pub bits: u32,
}

const NATIVE: u32 = 0x1;
const KATAKANA: u32 = 0x2;
const WIDE: u32 = 0x8;
const SYMBOLS: u32 = 0x400;

#[derive(Debug, PartialEq, Eq)]
pub struct Mode {
    /// What Windows shows for it, too.
    pub sign: &'static str,
    /// In Vietnamese and in English.
    pub name: (&'static str, &'static str),
    bits: u32,
}

/// Something that is on or off beside the mode.
#[derive(Debug)]
pub struct Switch {
    /// In Vietnamese and in English.
    pub name: (&'static str, &'static str),
    bit: u32,
}

#[derive(Debug)]
pub struct Method {
    pub modes: &'static [Mode],
    pub switches: &'static [Switch],
    /// The bits that tell the modes apart.
    told_by: u32,
    /// It is closed while it writes plain letters.
    closes: bool,
}

const WIDE_LETTERS: Switch =
    Switch { name: ("Chữ và số rộng gấp đôi", "Double-width letters and numbers"), bit: WIDE };

static JAPANESE: Method = Method {
    modes: &[
        Mode { sign: "あ", name: ("Hiragana", "Hiragana"), bits: NATIVE | WIDE },
        Mode { sign: "カ", name: ("Katakana", "Katakana"), bits: NATIVE | KATAKANA | WIDE },
        Mode { sign: "ｶ", name: ("Katakana nửa rộng", "Half-width katakana"), bits: NATIVE | KATAKANA },
        Mode { sign: "Ａ", name: ("Chữ Latinh rộng", "Full-width letters"), bits: WIDE },
        Mode { sign: "A", name: ("Chữ Latinh (romaji)", "Plain letters (romaji)"), bits: 0 },
    ],
    switches: &[],
    told_by: NATIVE | KATAKANA | WIDE,
    closes: true,
};

static CHINESE: Method = Method {
    modes: &[
        Mode { sign: "中", name: ("Tiếng Trung", "Chinese"), bits: NATIVE | SYMBOLS },
        Mode { sign: "英", name: ("Tiếng Anh", "English"), bits: 0 },
    ],
    switches: &[Switch { name: ("Dấu câu tiếng Trung", "Chinese punctuation"), bit: SYMBOLS }, WIDE_LETTERS],
    told_by: NATIVE,
    closes: false,
};

static KOREAN: Method = Method {
    modes: &[
        Mode { sign: "가", name: ("Hangul", "Hangul"), bits: NATIVE },
        Mode { sign: "A", name: ("Chữ Latinh", "Plain letters"), bits: 0 },
    ],
    switches: &[WIDE_LETTERS],
    told_by: NATIVE,
    closes: false,
};

/// `layout`: as Windows counts them. Its low half is the language.
pub fn method(layout: isize) -> Option<&'static Method> {
    match layout & 0x3FF {
        0x04 => Some(&CHINESE),
        0x11 => Some(&JAPANESE),
        0x12 => Some(&KOREAN),
        _ => None,
    }
}

/// The page of the settings of Windows that is about this one.
pub fn settings(layout: isize) -> &'static str {
    match layout & 0xFFFF {
        0x0804 => "ms-settings:regionlanguage-chsime-pinyin",
        0x0411 => "ms-settings:regionlanguage-jpnime",
        0x0412 => "ms-settings:regionlanguage-korime",
        _ => "ms-settings:regionlanguage",
    }
}

impl Method {
    /// `None` for something no input method of Windows says.
    pub fn mode(&self, now: Typing) -> Option<&'static Mode> {
        let bits = if self.closes && !now.open { 0 } else { now.bits & self.told_by };
        self.modes.iter().find(|mode| mode.bits & self.told_by == bits)
    }

    /// What to tell it for this mode. What the user set beside that stays.
    pub fn turned_to(&self, mode: &Mode, now: Typing) -> Typing {
        if self.closes && mode.bits == 0 {
            return Typing { open: false, ..now };
        }
        let all = self.modes.iter().fold(0, |all, mode| all | mode.bits);
        Typing { open: now.open || mode.bits != 0, bits: now.bits & !all | mode.bits }
    }
}

impl Switch {
    pub fn is_on(&self, now: Typing) -> bool {
        now.bits & self.bit != 0
    }

    pub fn flipped(&self, now: Typing) -> Typing {
        Typing { bits: now.bits ^ self.bit, ..now }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const JAPAN: isize = 0x0411_0411;
    const CHINA: isize = 0x0804_0804;
    const KOREA: isize = 0x0412_0412;

    fn sign(layout: isize, open: bool, bits: u32) -> Option<&'static str> {
        method(layout)?.mode(Typing { open, bits }).map(|mode| mode.sign)
    }

    #[test]
    fn a_mode_has_the_sign_windows_shows() {
        // What Windows says of the Japanese one: 16 more while it is typed in Latin letters.
        for (bits, says) in [(25, "あ"), (27, "カ"), (19, "ｶ"), (24, "Ａ"), (16, "A"), (9, "あ")] {
            assert_eq!(sign(JAPAN, true, bits), Some(says), "{bits}");
        }
        assert_eq!(sign(JAPAN, false, 25), Some("A"), "closed it writes plain letters");
        assert_eq!(
            [sign(CHINA, true, 0x401), sign(CHINA, false, 1), sign(CHINA, true, 0)],
            ["中", "中", "英"].map(Some)
        );
        assert_eq!([sign(KOREA, true, 1), sign(KOREA, true, 0)], ["가", "A"].map(Some));
        assert_eq!(sign(JAPAN, true, 1), None);
        // Taiwan has another number, and English and Vietnamese have nothing to choose.
        assert_eq!(sign(0x0404_0404, true, 1), Some("中"));
        assert!(method(0x0409_0409).is_none() && method(0x042A_042A).is_none());
    }

    #[test]
    fn every_mode_can_be_reached_from_every_other() {
        for layout in [JAPAN, CHINA, KOREA] {
            let method = method(layout).unwrap();
            for (from, open) in method.modes.iter().flat_map(|mode| [(mode, true), (mode, false)]) {
                for to in method.modes {
                    let was = Typing { open, bits: from.bits | 0x10 };
                    let now = method.turned_to(to, was);
                    assert_eq!(method.mode(now), Some(to), "{} to {}", from.sign, to.sign);
                    assert_eq!(now.bits & 0x10, 0x10, "how it is typed stays");
                }
            }
        }
    }

    #[test]
    fn a_switch_leaves_the_mode_alone() {
        for layout in [CHINA, KOREA] {
            let method = method(layout).unwrap();
            for (mode, switch) in method.modes.iter().flat_map(|mode| method.switches.iter().map(move |s| (mode, s))) {
                let was = method.turned_to(mode, Typing::default());
                let now = switch.flipped(was);
                assert_eq!((method.mode(now), switch.is_on(now)), (Some(mode), !switch.is_on(was)));
                assert_eq!(switch.flipped(now), was);
            }
        }
    }
}
