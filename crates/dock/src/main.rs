//! The dock.
#![windows_subsystem = "windows"]

mod args;
mod badges;
mod banners;
mod bar;
mod beat;
mod board;
mod bubble;
mod content;
mod deck;
mod dye;
#[cfg(test)]
mod fits;
mod flights;
mod grip;
mod guard;
mod host;
mod measure;
mod menus;
mod news;
mod page;
mod panel_window;
mod panels;
mod renew;
mod samples;
mod scene;
mod settings;
mod shelf;
mod sources;
mod start;
mod start_page;
mod switcher;
mod tale;
mod text_field;
mod update;
mod widgets;

use std::process::ExitCode;

use dock_system::{
    below::{HELPER, serve},
    diary::{self, watch_crashes},
    home::be_test_copy,
    icons, log,
};
use windows::Win32::System::Threading::{GetCurrentProcess, HIGH_PRIORITY_CLASS, SetPriorityClass};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    watch_crashes();
    if let Some(done) = guard::run(&args) {
        return if done { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if args.first().is_some_and(|first| first == HELPER) {
        // The dock notices when it ends too soon, and says so.
        return if serve(args.into_iter().skip(1)).is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    if args.first().is_some_and(|first| first == icons::HELPER) {
        // As above.
        return if icons::help().is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE };
    }
    let done = args::parse(args.into_iter()).map_err(Into::into).and_then(|args| {
        if args.test_copy {
            be_test_copy();
        }
        diary::begin();
        host::run(args)
    });
    if let Err(e) = &done {
        println!("{e}");
        log!("dock: stopped: {e}");
    }
    // The threads that wait for a moment of rest have to run once more to end. On a busy computer that
    // took up to ten seconds, and a dock started meanwhile would think that one is running already.
    // SAFETY: Concerns only this process, which is at its end.
    let _ = unsafe { SetPriorityClass(GetCurrentProcess(), HIGH_PRIORITY_CLASS) };
    if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
