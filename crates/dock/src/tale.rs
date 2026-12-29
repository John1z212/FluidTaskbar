//! What the log tells about the dock at work: the settings, what was opened, movements that were
//! not smooth, and what it costs.

use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use dock_core::{config::Config, row::ItemKey};
use dock_system::log;
use windows::Win32::System::Threading::{GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources};

use crate::{
    bar::Frame,
    measure::{cpu_time, size},
    panels::Panel,
};

/// A step of the loop that takes longer than this is told of: nothing on the dock moves meanwhile.
const HELD_UP: Duration = Duration::from_millis(120);
/// So many beats of the screen without a new frame can be seen.
const SEEN: f32 = 3.5;

/// The frames of one movement, or of a longer time.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Frames {
    count: u32,
    /// How many came too late to look smooth, and the longest wait for one.
    late: u32,
    slowest: Duration,
}

impl Frames {
    fn add(&mut self, interval: Option<Duration>, beat: Duration) {
        self.count += 1;
        let waited = interval.unwrap_or_default();
        self.late += u32::from(waited > beat.mul_f32(SEEN));
        self.slowest = self.slowest.max(waited);
    }
}

pub struct Tale {
    settings: BTreeMap<String, String>,
    panel: Option<Panel>,
    moving: Frames,
    since: Frames,
    /// When the state was written down, and the processor time used by then.
    told: (Instant, Duration),
    begun: Instant,
}

impl Tale {
    pub fn new(config: &Config) -> Self {
        let (settings, now) = (config.plain(), Instant::now());
        let all: Vec<String> = settings.iter().map(|(key, value)| format!("{key}={value}")).collect();
        log!("settings: {}", all.join(" "));
        let (moving, since) = Default::default();
        Self { settings, panel: None, moving, since, told: (now, cpu_time()), begun: now }
    }

    /// What the user has changed.
    pub fn settings(&mut self, config: &Config) {
        let new = config.plain();
        let changed = changes(&self.settings, &new);
        if !changed.is_empty() {
            log!("settings: {}", changed.join(", "));
        }
        self.settings = new;
    }

    pub fn panel(&mut self, open: Option<&Panel>) {
        if open != self.panel.as_ref() {
            log!("panel: {}", open.map_or("closed".into(), name));
            self.panel = open.cloned();
        }
    }

    pub fn frame(&mut self, Frame { interval, .. }: &Frame, beat: Duration) {
        self.moving.add(*interval, beat);
        self.since.add(*interval, beat);
    }

    /// Nothing moves any more.
    pub fn rests(&mut self) {
        let Frames { count, late, slowest } = std::mem::take(&mut self.moving);
        if late > 0 {
            log!("motion: {late} of {count} frames late, the longest wait {} ms", slowest.as_millis());
        }
    }

    /// The dock was busy with this since then.
    pub fn did(&self, what: &str, since: Instant) {
        let took = since.elapsed();
        if took > HELD_UP {
            log!("dock: {} ms for {what}", took.as_millis());
        }
    }

    pub fn state(&mut self) {
        let (now, cpu) = (Instant::now(), cpu_time());
        let cores = std::thread::available_parallelism().map_or(1, |n| n.get()) as f32;
        let used = (cpu - self.told.1).as_secs_f32() / (now - self.told.0).as_secs_f32().max(0.001) / cores * 100.0;
        // SAFETY: Plain questions about this process.
        let [drawn, windows] =
            [GR_GDIOBJECTS, GR_USEROBJECTS].map(|what| unsafe { GetGuiResources(GetCurrentProcess(), what) });
        let ((mb, handles), Frames { count, late, slowest }) = (size(), std::mem::take(&mut self.since));
        log!(
            "state: up {} min, cpu {used:.3} %, {mb:.0} MB, {handles} handles, {drawn} gdi, {windows} user, {count} frames, {late} late, the longest wait {} ms",
            (now - self.begun).as_secs() / 60,
            slowest.as_millis()
        );
        self.told = (now, cpu);
    }
}

fn changes(old: &BTreeMap<String, String>, new: &BTreeMap<String, String>) -> Vec<String> {
    let mut keys: Vec<&String> = old.keys().chain(new.keys()).collect();
    keys.sort();
    keys.dedup();
    let word = |all: &BTreeMap<String, String>, key| all.get(key).cloned().unwrap_or_else(|| "none".into());
    let changed = keys.into_iter().filter(|key| old.get(*key) != new.get(*key));
    changed.map(|key| format!("{key} {} -> {}", word(old, key), word(new, key))).collect()
}

/// Without the app it belongs to.
fn name(panel: &Panel) -> String {
    match panel {
        Panel::Widget(_) | Panel::Menu(_) => format!("{panel:?}"),
        _ => first_word(&format!("{panel:?}")),
    }
}

pub fn item(key: &ItemKey) -> String {
    if let ItemKey::Widget(_) = key { format!("{key:?}") } else { first_word(&format!("{key:?}")) }
}

fn first_word(text: &str) -> String {
    text.chars().take_while(char::is_ascii_alphanumeric).collect()
}

#[cfg(test)]
mod tests {
    use dock_core::{apps::AppKey, widgets::Widget};

    use super::*;

    #[test]
    fn the_log_names_no_app() {
        let app = AppKey::new(None, "secret.exe");
        for said in [
            name(&Panel::App(app.clone())),
            name(&Panel::Windows { of: ItemKey::App(app.clone()), passing: true }),
            item(&ItemKey::App(app.clone())),
            item(&ItemKey::Window(app, 7)),
        ] {
            assert!(["App", "Windows", "Window"].contains(&&*said), "{said}");
        }
        assert_eq!(name(&Panel::Widget(Widget::Music)), "Widget(Music)");
        assert_eq!(item(&ItemKey::Widget(Widget::Music)), "Widget(Music)");
    }

    #[test]
    fn only_what_changed_is_told() {
        let all = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        let (old, new) = (all(&[("a", "1"), ("b", "2"), ("c", "3")]), all(&[("a", "1"), ("b", "5"), ("d", "4")]));
        assert_eq!(changes(&old, &new), ["b 2 -> 5", "c 3 -> none", "d none -> 4"]);
        assert!(changes(&old, &old).is_empty());
    }

    #[test]
    fn a_frame_is_late_once_that_can_be_seen() {
        let (mut frames, beat) = (Frames::default(), Duration::from_millis(7));
        for ms in [None, Some(7), Some(14), Some(40)] {
            frames.add(ms.map(Duration::from_millis), beat);
        }
        assert_eq!(frames, Frames { count: 4, late: 1, slowest: Duration::from_millis(40) });
    }
}
