//! The small screens in the settings that play the ways of Alt+Tab and Win+Tab, see
//! `dock_core::sample`. They are drawn into the window of the bubble, over the glass, and only
//! while that page is open: with it all of this goes.

use std::time::{Duration, Instant};

use dock_core::{
    cards::{Pose, unit},
    geometry::Rect,
    sample::{COUNT, STEPS, Sample, Scene, window},
    scenery::{Dyes, Look, Show, rounds},
};
use dock_render::{Card, CardStage, FlightPicture, View};
use dock_system::gpu::Device;
use windows::{Win32::Foundation::HWND, core::Result};

/// They are there this long after the page has come to rest, in seconds, and gone sooner.
const COMES: f32 = 0.16;
const GOES: f32 = 0.08;
/// How far the glass below the chosen one reaches out, in points of the space of the cards.
const RIM: f32 = 20.0;

/// One of them, where it is on the screen now.
#[derive(Clone, Copy, PartialEq)]
pub struct Tile {
    pub show: Show,
    pub rect: Rect,
    pub clip: Rect,
    pub alpha: f32,
    /// The pointer is on it.
    pub on: bool,
}

pub struct Samples {
    stage: CardStage,
    pictures: Vec<FlightPicture>,
    tiles: Vec<(Tile, Sample)>,
    there: f32,
    dyes: Option<Dyes>,
    last: Option<Instant>,
    drawn: bool,
}

impl Samples {
    /// `hwnd` lies at `place` on the screen.
    pub fn new(device: &Device, hwnd: HWND, place: Rect) -> Result<Self> {
        let pictures = (0..COUNT).map(|n| {
            let (size, bgra) = window(n);
            FlightPicture::new(device, size, &bgra)
        });
        let (pictures, stage) = (pictures.collect::<Result<_>>()?, CardStage::new(device, hwnd, place)?);
        Ok(Self { stage, pictures, tiles: Vec::new(), there: 0.0, dyes: None, last: None, drawn: false })
    }

    /// Whether there is anything to draw although the page stands still.
    pub fn moves(&self) -> bool {
        self.there < 1.0 || self.tiles.iter().any(|(_, sample)| sample.moves())
    }

    /// Moves on to now and draws what is seen. `chosen`: the ways in use, which play once. `open`:
    /// the page is not on its way out. Returns how long the graphics card took, if it was asked.
    pub fn show(
        &mut self,
        tiles: &[Tile],
        chosen: [Show; 2],
        open: bool,
        dyes: Dyes,
        (beat, speed, fast, calm): (Duration, f32, f32, bool),
    ) -> Result<Option<f32>> {
        let now = Instant::now();
        let dt = self.last.replace(now).map_or(beat, |last| now - last).as_secs_f32();
        let was = self.there;
        self.there = if open { (self.there + dt / COMES).min(1.0) } else { (self.there - dt / GOES).max(0.0) };
        let recoloured = self.dyes.replace(dyes) != Some(dyes);
        let mut changed = recoloured || self.there != was || !self.drawn || self.tiles.len() != tiles.len();
        let mut known = std::mem::take(&mut self.tiles);
        for tile in tiles {
            let was = known.iter().position(|(known, _)| known.show == tile.show).map(|at| known.swap_remove(at));
            let (before, mut sample) = was.map_or_else(
                || {
                    let mut sample = Sample::new(tile.show);
                    // Once, when the page opens.
                    if !self.drawn && !calm && chosen.contains(&tile.show) {
                        sample.play(2);
                    }
                    (None, sample)
                },
                |(tile, sample)| (Some(tile), sample),
            );
            match (before.is_some_and(|before| before.on), tile.on) {
                (false, true) if !calm => sample.play(STEPS),
                (true, false) => sample.rest(),
                _ => {}
            }
            changed |= sample.moves() || before != Some(*tile);
            sample.step(dt.min(0.05) * speed, fast);
            self.tiles.push((*tile, sample));
        }
        if !self.moves() {
            self.last = None;
        }
        if !changed {
            return Ok(None);
        }
        self.drawn = true;
        let (pictures, there) = (&self.pictures, self.there);
        let scenes: Vec<(Tile, Scene, Vec<Card>)> = self
            .tiles
            .iter()
            .filter(|(tile, _)| tile.rect.intersects(tile.clip))
            .map(|(tile, sample)| {
                let scene = sample.scene(tile.rect, tile.alpha * there, dyes);
                let cards = scene.cards.iter().map(|(n, pose)| card(pictures, *tile, *n, *pose)).collect();
                (*tile, scene, cards)
            })
            .collect();
        let views: Vec<View> = scenes
            .iter()
            .map(|(tile, scene, cards)| {
                let unit = unit(Sample::room(tile.rect));
                let clip = Some(tile.rect.within(tile.clip));
                View { below: &scene.below, cards, above: &scene.above, unit, scale: unit, clip, as_one: false }
            })
            .collect();
        self.stage.show(&views, beat)
    }
}

fn card(pictures: &[FlightPicture], tile: Tile, n: Option<usize>, pose: Pose) -> Card<'_> {
    let (unit, Look { round, dark, wet, mirrored }) = (unit(Sample::room(tile.rect)), tile.show.look());
    let picture = n.map(|n| &pictures[n]);
    let wide = picture.map_or(pose.w, |picture| picture.size.0 as f32 * 2.5 * unit);
    // On a screen this small round corners have to be rounder to be seen.
    let corner = if n.is_some() { round * 2.0 * unit * rounds(&pose, wide, wet) } else { 60.0 * unit };
    Card {
        pose,
        picture,
        corner: corner.min(pose.w.min(pose.h) * 0.49),
        rim: if n.is_some() { RIM * unit * pose.near } else { 0.0 },
        dark: if n.is_some() { dark * (1.0 - pose.near) } else { 0.0 },
        wet: if wet && n.is_some() { 1.0 - 0.75 * pose.near } else { 0.0 },
        mirrored: mirrored && n.is_some(),
        title: None,
    }
}
