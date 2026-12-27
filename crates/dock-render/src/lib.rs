//! Draws the dock: its glass, and the icons and texts on it.

mod flight;
mod glass;
mod shelves;
mod sprites;
mod surface;
mod text;
mod timer;

#[cfg(test)]
#[path = "../tests/help/mod.rs"]
mod help;

pub use flight::{FLIGHT_MARGIN, FlightPainter, FlightPicture, FlightStage};
pub use glass::{Drawn, Glass, GlassParams, MARGIN, UNCUT, reach_of};
pub use sprites::{Look, Quad, SpriteKey, Sprites};
pub use text::{Align, TextBlock, TextLine};
