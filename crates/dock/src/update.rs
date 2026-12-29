//! Tells of a newer version of the dock: a pill beside the clock, until the user does something
//! about it. Only a click has the dock fetch that version and start anew as it.

use std::time::{Duration, Instant};

use dock_core::{
    options::Toggle,
    release::{FILE, Published, Release, newer},
    says,
    speech::say,
};
use dock_system::{
    actions::open,
    com::aside,
    guard::{self, RENEW},
    log, renew, web,
};

use crate::{content::Content, page::Then, sources::later};

const NEWEST: (&str, &str) = ("api.github.com", "/repos/John1z212/FluidTaskbar/releases/latest");
const PAGE: &str = "https://github.com/John1z212/FluidTaskbar/releases/latest";
const FILES: &str = "/John1z212/FluidTaskbar/releases/download";
const DAY: Duration = Duration::from_secs(24 * 3600);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    #[default]
    Waits,
    /// So many percent of it are here.
    Comes(usize),
    Failed,
}

#[derive(Default)]
pub struct Update {
    /// The newest version, if it is not this one.
    version: Option<String>,
    /// Whether the dock can fetch it by itself.
    can_fetch: bool,
    stage: Stage,
    /// The version that this one takes itself for.
    mine: String,
    /// The one that is hidden until the dock starts again. It is written down nowhere.
    hidden: Option<String>,
    /// When GitHub answered the last time.
    heard: Option<Instant>,
}

impl Content {
    /// The newer version that the user is to hear of.
    pub fn new_version(&self) -> Option<&str> {
        let Update { version, hidden, .. } = &self.update;
        let wanted = self.config.options[Toggle::Updates] && version != hidden && *version != self.config.skipped;
        version.as_deref().filter(|_| wanted)
    }

    /// Asks which version is the newest, at most once a day. Whoever is not online is asked again
    /// the next time.
    pub fn look_for_update(&mut self, mine: String, now: Instant) {
        self.update.mine.clone_from(&mine);
        if !self.is_fetching() {
            // What the last update left.
            aside("tidy", renew::tidy);
        }
        if !self.config.options[Toggle::Updates] || self.update.heard.is_some_and(|heard| now < heard + DAY) {
            return;
        }
        aside("update", move || {
            let Some(answer) = web::get(NEWEST) else { return };
            let version = newer(&answer, &mine);
            log!("update: {}", version.as_ref().map_or("none", |new| &new.version));
            later(move |content| content.hear_version(version, Instant::now()));
        });
    }

    pub fn hear_version(&mut self, new: Option<Release>, now: Instant) {
        self.update.can_fetch = new.as_ref().is_some_and(|new| new.file.is_some());
        (self.update.version, self.update.heard, self.wants.arrange) = (new.map(|new| new.version), Some(now), true);
    }

    fn is_fetching(&self) -> bool {
        matches!(self.update.stage, Stage::Comes(_))
    }

    /// Whether there is something to click for it.
    pub fn can_update(&self) -> bool {
        self.update.can_fetch && !self.is_fetching()
    }

    /// What stands on the pill.
    pub fn update_words(&self) -> Option<String> {
        let version = self.new_version()?;
        Some(match self.update.stage {
            Stage::Waits => says!("Bản {version}", "Get {version}"),
            Stage::Comes(part) => says!("Đang tải {part} %", "Loading {part} %"),
            Stage::Failed => say("Chưa cập nhật được", "Update failed").into(),
        })
    }

    fn reach(&mut self, stage: Stage) {
        (self.update.stage, self.wants.arrange) = (stage, true);
    }

    /// Fetches the newest version, and has the dock start anew as that one.
    pub fn get_update(&mut self) -> Then {
        if self.is_fetching() {
            return Then::Close;
        }
        self.reach(Stage::Comes(0));
        let mine = self.update.mine.clone();
        aside("update", move || {
            if !renew::can_write() {
                // Only somebody with more rights can put it there.
                return later(|content| {
                    content.reach(Stage::Waits);
                    content.see_update();
                });
            }
            match fetch(&mine) {
                Some(()) => later(Content::start_anew),
                None => later(|content| content.reach(Stage::Failed)),
            }
        });
        Then::Close
    }

    /// The new version lies beside this one. Another process changes the two once the dock has ended.
    fn start_anew(&mut self) {
        if self.new_version().is_none() {
            // The user has thought better of it meanwhile.
            log!("update: not wanted any more");
            return self.reach(Stage::Waits);
        }
        let args: Vec<String> = std::env::args().skip(1).collect();
        let begun = renew::step_aside().and_then(|old| guard::spawn_from(&old, RENEW, std::process::id(), 0, &args));
        match begun {
            Ok(()) => {
                log!("update: the dock ends for the new version");
                self.wants.quit = true;
            }
            Err(e) => {
                log!("update: nobody can put it in its place: {e}");
                self.reach(Stage::Failed);
            }
        }
    }

    pub fn see_update(&mut self) -> Then {
        open(PAGE, |_| {});
        Then::Leave
    }

    /// Never tells of this version again.
    pub fn skip_update(&mut self) -> Then {
        (self.config.skipped, self.wants.save) = (self.update.version.clone(), true);
        Then::Close
    }

    pub fn hide_update(&mut self) -> Then {
        (self.update.hidden, self.wants.arrange) = (self.update.version.clone(), true);
        Then::Close
    }
}

/// Asks once more what the newest is: the answer may be a day old. Then lays that beside this one.
fn fetch(mine: &str) -> Option<()> {
    let Release { version, file } = newer(&web::get(NEWEST)?, mine)?;
    let Published { size, sha } = file?;
    log!("update: fetching {version}, {size} bytes");
    let mut told = 0;
    let mut on = |got: usize| {
        let part = got * 10 / size * 10;
        if part > told && part <= 100 {
            told = part;
            later(move |content| content.reach(Stage::Comes(part)));
        }
    };
    let all = web::download(("github.com", &format!("{FILES}/v{version}/{FILE}")), size, &mut on)?;
    renew::keep(&all, &sha).inspect_err(|e| log!("update: it was not kept: {e}")).ok()
}

#[cfg(test)]
mod tests {
    use dock_core::config::Config;

    use super::*;
    use crate::panels::tests::content;

    fn hears(content: &mut Content, version: &str) {
        let file = Some(Published { size: 9, sha: [0; 32] });
        content.hear_version(Some(Release { version: version.into(), file }), Instant::now());
    }

    #[test]
    fn a_version_that_is_skipped_never_comes_back_but_the_next_does() {
        let (mut content, _) = content();
        assert!(content.new_version().is_none());
        hears(&mut content, "1.0.8");
        assert!(content.new_version() == Some("1.0.8") && content.wants.arrange);
        content.skip_update();
        assert!(content.new_version().is_none() && content.wants.save);
        // As the dock starts again.
        content.update = Update::default();
        content.config = Config::read(&content.config.write("{}")).0;
        hears(&mut content, "1.0.8");
        assert!(content.new_version().is_none());
        hears(&mut content, "1.0.9");
        assert_eq!(content.new_version(), Some("1.0.9"));
    }

    #[test]
    fn a_version_that_is_hidden_comes_back_with_the_next_start() {
        let (mut content, _) = content();
        hears(&mut content, "1.0.8");
        let before = content.config.clone();
        content.hide_update();
        hears(&mut content, "1.0.8");
        assert!(content.new_version().is_none(), "not the next day either");
        assert!(content.config == before && !content.wants.save, "nothing of it is kept");
        content.update = Update::default();
        hears(&mut content, "1.0.8");
        assert_eq!(content.new_version(), Some("1.0.8"));
        content.config.options[Toggle::Updates] = false;
        assert!(content.new_version().is_none());
    }

    #[test]
    fn the_pill_tells_how_far_it_is_and_offers_nothing_twice() {
        let (mut content, _) = content();
        assert!(content.update_words().is_none() && !content.can_update());
        hears(&mut content, "1.0.8");
        assert!(content.update_words().unwrap().contains("1.0.8") && content.can_update());
        content.reach(Stage::Comes(40));
        assert!(content.update_words().unwrap().contains("40") && !content.can_update());
        content.wants.arrange = false;
        assert!(content.get_update() == Then::Close && !content.wants.arrange, "it is on its way already");
        content.hide_update();
        content.start_anew();
        assert!(!content.wants.quit && content.can_update(), "it was called off");
        content.update.hidden = None;
        content.reach(Stage::Failed);
        assert!(content.can_update() && content.wants.arrange, "once more");
        content.hear_version(Some(Release { version: "1.0.9".into(), file: None }), Instant::now());
        assert!(content.new_version().is_some() && !content.can_update(), "only the page is left");
    }
}
