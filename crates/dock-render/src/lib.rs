//! Draws the dock: its glass, and the icons and texts on it.

mod cards;
mod flight;
mod fonts;
mod glass;
mod names;
mod shelves;
mod sprites;
mod surface;
mod text;
mod timer;
mod veil;

#[cfg(test)]
#[path = "../tests/help/mod.rs"]
mod help;

pub use cards::{Card, CardStage, Title, View};
pub use flight::{FLIGHT_MARGIN, FlightPainter, FlightPicture, FlightStage};
pub use fonts::{Family, families};
pub use glass::{Drawn, Glass, GlassParams, MARGIN, MELT, UNCUT, reach_of};
pub use names::{Name, Names};
pub use sprites::{Look, Quad, SpriteKey, Sprites};
pub use text::{Align, INK, TextBlock, TextLine};
pub use veil::Film;
