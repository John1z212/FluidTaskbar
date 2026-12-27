//! The language the dock speaks. Both texts stand side by side where they are said, so that none
//! can be missing.

use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

choices! {
    /// Each is called what those who read it call it.
    Speech {
        English "en" "English" "English",
        Vietnamese "vi" "Tiếng Việt" "Tiếng Việt",
    }
}

/// Set once the settings were read, and when the user chooses another one.
static ENGLISH: AtomicBool = AtomicBool::new(false);

/// From now on every text is in this language.
pub fn speak(speech: Speech) {
    ENGLISH.store(speech == Speech::English, Relaxed);
}

pub fn english() -> bool {
    ENGLISH.load(Relaxed)
}

pub fn say<T>(vietnamese: T, english: T) -> T {
    if self::english() { english } else { vietnamese }
}

/// Like `say`, for what stands in a table.
pub fn told<T>((vietnamese, english): (T, T)) -> T {
    say(vietnamese, english)
}

/// Like `format!`, with the text in both languages.
#[macro_export]
macro_rules! says {
    ($vietnamese:literal, $english:literal $($rest:tt)*) => {
        if $crate::speech::english() { format!($english $($rest)*) } else { format!($vietnamese $($rest)*) }
    };
}

/// A number written with a point, as it is written in this language.
pub fn figures(number: String) -> String {
    let turned = |c| match c {
        '.' => ',',
        ',' => '.',
        c => c,
    };
    if english() { number } else { number.chars().map(turned).collect() }
}
