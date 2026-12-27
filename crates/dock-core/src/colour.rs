//! Colours that were picked from the screen, and how they are written.

/// So many are remembered.
pub const COLOURS: usize = 24;

/// Such as "#1E90FF".
pub fn hex_text([r, g, b]: [u8; 3]) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// Such as "30, 144, 255".
pub fn rgb_text([r, g, b]: [u8; 3]) -> String {
    format!("{r}, {g}, {b}")
}

pub fn read_hex(text: &str) -> Option<[u8; 3]> {
    let digits =
        text.strip_prefix('#').filter(|digits| digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// Whether dark letters are easier to read on it than light ones.
pub fn is_light([r, g, b]: [u8; 3]) -> bool {
    u32::from(r) * 299 + u32::from(g) * 587 + u32::from(b) * 114 > 150_000
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_written_and_read() {
        let blue = [30, 144, 255];
        assert_eq!((hex_text(blue).as_str(), rgb_text(blue).as_str()), ("#1E90FF", "30, 144, 255"));
        assert_eq!(read_hex("#1E90FF"), Some(blue));
        assert!(["1E90FF", "#1E90F", "#1E90FG", "#+1+1+1", "#éaaaa"].iter().all(|text| read_hex(text).is_none()));
    }

    #[test]
    fn letters_can_be_read_on_it() {
        assert!(is_light([255, 220, 40]) && !is_light([30, 90, 200]));
    }
}
