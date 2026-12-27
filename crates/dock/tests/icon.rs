//! The program shows its own icon in folders, Task Manager and the list of what starts with Windows.

use windows::{Win32::UI::Shell::ExtractIconExW, core::HSTRING};

#[test]
fn the_program_has_its_icon() {
    let program = HSTRING::from(env!("CARGO_BIN_EXE_dock"));
    // SAFETY: Without places for them, Windows only counts the icons of a file.
    assert_eq!(unsafe { ExtractIconExW(&program, -1, None, None, 0) }, 1);
}
