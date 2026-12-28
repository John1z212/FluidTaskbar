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
mod samples;
mod scene;
mod settings;
mod shelf;
mod sources;
mod start;
mod start_page;
mod switcher;
mod text_field;
mod widgets;

use std::process::ExitCode;

use dock_system::{
    below::{HELPER, serve},
    home::be_test_copy,
    icons, log,
};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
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
        host::run(args)
    });
    if let Err(e) = &done {
        println!("{e}");
        log!("dock: stopped: {e}");
    }
    if done.is_ok() { ExitCode::SUCCESS } else { ExitCode::FAILURE }
}
