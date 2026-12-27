//! Logic of the dock that needs no Windows call, so it can be tested on its own.

#[macro_use]
mod choices;

pub mod air;
pub mod apps;
pub mod calc;
pub mod cities;
pub mod claude;
pub mod clips;
pub mod clock;
pub mod colour;
pub mod config;
pub mod covers;
pub mod dates;
pub mod desk;
pub mod dirty;
pub mod dodge;
pub mod file;
pub mod find;
pub mod flight;
pub mod geometry;
pub mod kept;
pub mod lyrics;
pub mod media;
pub mod mix;
pub mod notes;
pub mod options;
pub mod pace;
pub mod rates;
pub mod retry;
pub mod row;
pub mod signs;
pub mod songs;
pub mod speech;
pub mod spring;
pub mod stain;
pub mod start;
pub mod stats;
pub mod taskband;
pub mod toasts;
pub mod tray;
pub mod typing;
pub mod usage;
pub mod waves;
pub mod weather;
pub mod when;
pub mod widgets;
pub mod wifi;
pub mod zones;

/// A window as Windows numbers them.
pub type WindowId = isize;
