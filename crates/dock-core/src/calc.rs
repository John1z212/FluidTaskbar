//! Works out what the user types, written the Vietnamese way, "1.500.000 x 10%", or the
//! English way, "1,500,000 x 10%".

use crate::speech::{english, figures, say};

use std::{iter::Peekable, vec::IntoIter};

/// Why there is no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slip {
    /// It is not finished yet, or empty.
    Open,
    Unknown,
    /// Divided by nothing, or too large.
    Endless,
}

/// No sum anybody types is longer or deeper; it keeps the stack small.
const LONGEST: usize = 200;
const DEEPEST: usize = 40;

pub fn calc(text: &str) -> Result<f64, Slip> {
    let mut sum = Sum { signs: signs(text)?.into_iter().peekable(), deep: 0 };
    let (value, _) = sum.terms()?;
    match sum.signs.next() {
        Some(_) => Err(Slip::Unknown),
        None if value.is_finite() => Ok(value),
        None => Err(Slip::Endless),
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Sign {
    Number(f64),
    /// One of `+-*/^%()`.
    Mark(char),
}

fn signs(text: &str) -> Result<Vec<Sign>, Slip> {
    let text = text.trim().trim_end_matches('=');
    if text.chars().count() > LONGEST {
        return Err(Slip::Unknown);
    }
    let (mut signs, mut rest) = (Vec::new(), text);
    while let Some(c) = rest.chars().next() {
        let digits = rest.find(|c: char| !c.is_ascii_digit() && !matches!(c, '.' | ',')).unwrap_or(rest.len());
        let (this, after) = rest.split_at(if digits > 0 { digits } else { c.len_utf8() });
        rest = after;
        signs.push(match c {
            _ if digits > 0 => Sign::Number(number(this).ok_or(Slip::Unknown)?),
            ' ' | '\u{a0}' | '_' => continue,
            '+' | '-' | '*' | '/' | '^' | '%' | '(' | ')' => Sign::Mark(c),
            'x' | 'X' | '×' | '·' => Sign::Mark('*'),
            ':' | '÷' => Sign::Mark('/'),
            '−' | '–' => Sign::Mark('-'),
            _ => return Err(Slip::Unknown),
        });
    }
    Ok(signs)
}

/// What parts thousands in this language does so before three digits, as in "15.000"; else either
/// sign is the one before the parts of a whole.
fn number(text: &str) -> Option<f64> {
    let count = |sign: char| text.matches(sign).count();
    let grouped = |sign: char| {
        let mut parts = text.split(sign);
        let first = parts.next().unwrap_or_default();
        (1..=3).contains(&first.len()) && first != "0" && parts.all(|part| part.len() == 3)
    };
    let plain = match (count('.'), count(',')) {
        (0, 1) if english() && grouped(',') => text.replace(',', ""),
        (0, 0..=1) => text.replace(',', "."),
        (0, _) if grouped(',') => text.replace(',', ""),
        (1, 0) if english() => text.into(),
        (_, 0) if grouped('.') => text.replace('.', ""),
        (1, 0) => text.into(),
        // The last of both parts the whole from the rest.
        (_, 1) if text.rfind(',') > text.rfind('.') => text.replace('.', "").replace(',', "."),
        (1, _) if text.rfind('.') > text.rfind(',') => text.replace(',', ""),
        _ => return None,
    };
    plain.parse().ok()
}

struct Sum {
    signs: Peekable<IntoIter<Sign>>,
    deep: usize,
}

/// A value, and whether it is only a share, such as "10%".
type Part = (f64, bool);

impl Sum {
    /// Takes the next mark if it is one of these.
    fn mark(&mut self, of: &str) -> Option<char> {
        match self.signs.next_if(|sign| matches!(sign, Sign::Mark(mark) if of.contains(*mark)))? {
            Sign::Mark(mark) => Some(mark),
            Sign::Number(_) => None,
        }
    }

    fn terms(&mut self) -> Result<Part, Slip> {
        let (mut value, mut share) = self.factors()?;
        while let Some(mark) = self.mark("+-") {
            let (next, part) = self.factors()?;
            // "200 + 10%" is what a shop means by it.
            let next = if part && !share { value * next } else { next };
            value = if mark == '+' { value + next } else { value - next };
            share &= part;
        }
        Ok((value, share))
    }

    fn factors(&mut self) -> Result<Part, Slip> {
        let (mut value, mut share) = self.power()?;
        loop {
            let mark = self.mark("*/");
            // "2(3+4)"
            if mark.is_none() && self.signs.peek() != Some(&Sign::Mark('(')) {
                return Ok((value, share));
            }
            let (next, _) = self.power()?;
            value = if mark == Some('/') { value / next } else { value * next };
            share = false;
        }
    }

    fn power(&mut self) -> Result<Part, Slip> {
        self.deep += 1;
        if self.deep > DEEPEST {
            return Err(Slip::Unknown);
        }
        let found = match self.signs.next() {
            None => Err(Slip::Open),
            Some(Sign::Mark('-')) => self.power().map(|(value, share)| (-value, share)),
            Some(Sign::Mark('+')) => self.power(),
            Some(Sign::Mark('(')) => {
                let (value, _) = self.terms()?;
                // The last ones may be left out.
                if self.mark(")").is_none() && self.signs.peek().is_some() {
                    return Err(Slip::Unknown);
                }
                self.raised(value)
            }
            Some(Sign::Number(value)) => self.raised(value),
            Some(Sign::Mark(_)) => Err(Slip::Unknown),
        };
        self.deep -= 1;
        found
    }

    fn raised(&mut self, mut value: f64) -> Result<Part, Slip> {
        let mut share = false;
        while self.mark("%").is_some() {
            (value, share) = (value / 100.0, true);
        }
        if self.mark("^").is_some() {
            return Ok((value.powf(self.power()?.0), false));
        }
        Ok((value, share))
    }
}

/// Whole digits with a sign between the thousands.
pub fn grouped(whole: &str) -> String {
    let (sign, digits) = whole.split_at(usize::from(whole.starts_with('-')));
    let digit = |(n, digit): (usize, char)| {
        [(n > 0 && (digits.len() - n).is_multiple_of(3)).then_some(say('.', ',')), Some(digit)]
    };
    sign.chars().chain(digits.chars().enumerate().flat_map(digit).flatten()).collect()
}

/// Such as "1.234.567,89", which `calc` reads again.
pub fn number_text(value: f64) -> String {
    let size = value.abs();
    if size != 0.0 && !(1e-9..1e15).contains(&size) {
        return figures(format!("{value:e}"));
    }
    // Twelve digits are enough to hide what the computer cannot write exactly.
    let whole = if size < 1.0 { 0 } else { size.log10() as usize + 1 };
    let text = format!("{size:.*}", 12_usize.saturating_sub(whole));
    let (front, back) = text.split_once('.').unwrap_or((&text, ""));
    let back = back.trim_end_matches('0');
    let minus = if value < 0.0 && (front != "0" || !back.is_empty()) { "-" } else { "" };
    let comma = if back.is_empty() { "" } else { say(",", ".") };
    format!("{minus}{}{comma}{back}", grouped(front))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(sum: &str) -> String {
        calc(sum).map_or_else(|slip| format!("{slip:?}"), number_text)
    }

    #[test]
    fn sums_come_out_as_on_paper() {
        let all = [
            ("2+3*4", "14"),
            ("(2+3)*4", "20"),
            ("(1,5+2,5)*10%", "0,4"),
            ("2^3^2", "512"),
            ("-2^2", "-4"),
            ("7/2", "3,5"),
            ("12 x 3 : 4", "9"),
            ("2(3+4", "14"),
            ("0,1+0,2", "0,3"),
            ("10-4-3", "3"),
            ("100=", "100"),
        ];
        for (sum, want) in all {
            assert_eq!(text(sum), want, "{sum}");
        }
    }

    #[test]
    fn a_point_parts_thousands_and_a_share_is_of_what_stands_before() {
        assert_eq!(text("15.000*3"), "45.000");
        assert_eq!(text("1.500.000 x 10%"), "150.000");
        assert_eq!(text("1.234,5+0,5"), "1.235");
        assert_eq!(text("1,234.5"), "1.234,5");
        assert_eq!(text("3.14*2"), "6,28");
        assert_eq!(text("0.125*8"), "1");
        assert_eq!(text("200+10%"), "220");
        assert_eq!(text("200-10%"), "180");
        assert_eq!(text("10%+5%"), "0,15");
        assert_eq!(calc(&number_text(1_234_567.89)), Ok(1_234_567.89));
    }

    #[test]
    fn what_makes_no_sense_says_why() {
        assert_eq!([calc(""), calc("2+"), calc("(")], [Err(Slip::Open); 3]);
        assert_eq!([calc("2)"), calc("a+1"), calc("1.2.3"), calc("2 3")], [Err(Slip::Unknown); 4]);
        assert_eq!([calc("1/0"), calc("0/0"), calc("10^999")], [Err(Slip::Endless); 3]);
        assert_eq!(calc(&"(".repeat(150)), Err(Slip::Unknown), "no matter how deep");
        assert_eq!(calc(&"-".repeat(500)), Err(Slip::Unknown));
    }

    #[test]
    fn very_large_and_very_small_ones_stay_short() {
        assert!(text("10^20").len() < 8 && text("1/10^12").len() < 8, "{} {}", text("10^20"), text("1/10^12"));
        assert_eq!([number_text(0.0), number_text(-0.0), number_text(1.0 / 3.0)], ["0", "0", "0,333333333333"]);
    }
}
