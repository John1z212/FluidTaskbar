//! Hides the taskbar of Windows and always gives it back the way it was.

use std::{
    cell::Cell,
    fmt,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
};

/// What this needs from Explorer. The real one is `explorer::Bars`.
pub trait Shell {
    /// `None` while there is no desktop.
    fn autohide(&self) -> Option<bool>;
    /// True once reading the setting back gives `on`.
    fn set_autohide(&self, on: bool) -> bool;
    /// Makes every taskbar invisible and lets clicks through, or the opposite.
    fn set_ghost(&self, on: bool) -> bool;
    fn ghosted(&self) -> bool;
}

#[derive(Debug)]
pub enum Trouble {
    /// Explorer is not running or is just starting.
    ShellMissing,
    /// The user's setting could not be saved or read.
    Backup(io::Error),
    /// The saved setting makes no sense. The taskbar shows again, but its auto-hide setting
    /// was left alone.
    CorruptBackup,
    /// Windows did not take a change.
    NotConfirmed,
}

impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ShellMissing => write!(f, "Explorer is not ready"),
            Self::Backup(e) => write!(f, "the saved taskbar setting cannot be used: {e}"),
            Self::CorruptBackup => write!(f, "the saved taskbar setting is damaged"),
            Self::NotConfirmed => write!(f, "Windows did not take the change"),
        }
    }
}

/// Hiding changes the user's auto-hide setting, so what it was goes to disk first and stays
/// there until the taskbar is back. Whoever comes next, the guard or a new dock after a
/// crash, can then still undo it.
pub struct Taskbar<S: Shell> {
    shell: S,
    file: PathBuf,
    /// The user's setting as first seen. The guard may delete the file while the dock lives
    /// on; auto-hide is then the dock's doing, not the user's.
    original: Cell<Option<bool>>,
}

impl<S: Shell> Taskbar<S> {
    pub fn new(shell: S, file: PathBuf) -> Self {
        Self { shell, file, original: Cell::new(None) }
    }

    /// Hides the taskbar. Can be called again whenever it came back.
    pub fn hide(&self) -> Result<(), Trouble> {
        let current = self.shell.autohide().ok_or(Trouble::ShellMissing)?;
        let saved = self.saved()?;
        let original = saved.or(self.original.get()).unwrap_or(current);
        if saved.is_none() {
            self.save(original).map_err(Trouble::Backup)?;
        }
        self.original.set(Some(original));
        let gone = (current || self.shell.set_autohide(true)) && (self.shell.ghosted() || self.shell.set_ghost(true));
        if gone { Ok(()) } else { Err(Trouble::NotConfirmed) }
    }

    /// Puts the taskbar back the way the user had it.
    pub fn restore(&self) -> Result<(), Trouble> {
        self.shell.autohide().ok_or(Trouble::ShellMissing)?;
        let saved = self.saved().inspect_err(|_| {
            // Better a taskbar with the wrong setting than none.
            self.shell.set_ghost(false);
        })?;
        // The setting first: a taskbar shown while auto-hide is still ours could be taken
        // for the user's own.
        let set = saved.or(self.original.get()).is_none_or(|on| self.shell.set_autohide(on));
        let shown = self.shell.set_ghost(false);
        if !set || !shown {
            return Err(Trouble::NotConfirmed);
        }
        match fs::remove_file(&self.file) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(Trouble::Backup(e)),
            _ => Ok(()),
        }
    }

    /// Whether Explorer shows a taskbar that should be hidden.
    pub fn needs_repair(&self) -> bool {
        self.shell.autohide().is_some() && !self.shell.ghosted()
    }

    /// Whether a taskbar was hidden and never given back.
    pub fn has_backup(&self) -> bool {
        self.file.exists()
    }

    fn saved(&self) -> Result<Option<bool>, Trouble> {
        match fs::read_to_string(&self.file) {
            Ok(text) => match text.trim() {
                "0" => Ok(Some(false)),
                "1" => Ok(Some(true)),
                _ => Err(Trouble::CorruptBackup),
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(Trouble::Backup(e)),
        }
    }

    fn save(&self, original: bool) -> io::Result<()> {
        let mut file = OpenOptions::new().write(true).create_new(true).open(&self.file)?;
        file.write_all(if original { b"1" } else { b"0" })?;
        file.sync_all()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicU32};

    /// Stands in for Explorer, and notes what the backup held when anything changed first.
    #[derive(Default)]
    struct Explorer {
        missing: Cell<bool>,
        autohide: Cell<bool>,
        ghost: Cell<bool>,
        refuses: Cell<bool>,
        file: PathBuf,
        held: RefCell<Vec<Option<String>>>,
    }

    impl Explorer {
        fn changing(&self) {
            self.held.borrow_mut().push(fs::read_to_string(&self.file).ok());
        }
    }

    impl Shell for Rc<Explorer> {
        fn autohide(&self) -> Option<bool> {
            (!self.missing.get()).then(|| self.autohide.get())
        }
        fn set_autohide(&self, on: bool) -> bool {
            self.changing();
            if !self.refuses.get() {
                self.autohide.set(on);
            }
            self.autohide.get() == on
        }
        fn set_ghost(&self, on: bool) -> bool {
            self.changing();
            self.ghost.set(on);
            true
        }
        fn ghosted(&self) -> bool {
            self.ghost.get()
        }
    }

    /// A desktop, its taskbar, and what lies in the file beforehand.
    fn desk(autohide: bool, saved: Option<&str>) -> (Rc<Explorer>, Taskbar<Rc<Explorer>>) {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("dock-taskbar-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("taskbar-original");
        if let Some(text) = saved {
            fs::write(&file, text).unwrap();
        }
        let mut shell = Explorer::default();
        (shell.autohide, shell.file) = (autohide.into(), file.clone());
        let shell = Rc::new(shell);
        (shell.clone(), Taskbar::new(shell, file))
    }

    impl Drop for Explorer {
        fn drop(&mut self) {
            let _ = self.file.parent().map(fs::remove_dir_all);
        }
    }

    fn in_file(shell: &Explorer) -> Option<String> {
        fs::read_to_string(&shell.file).ok()
    }

    #[test]
    fn the_setting_is_on_disk_before_anything_changes() {
        let (shell, bar) = desk(false, None);
        bar.hide().unwrap();
        assert!(shell.autohide.get() && shell.ghost.get());
        assert_eq!(shell.held.borrow()[0].as_deref(), Some("0"));
        // Hiding again keeps what was saved first.
        bar.hide().unwrap();
        assert_eq!(in_file(&shell).as_deref(), Some("0"));
    }

    #[test]
    fn what_a_crash_left_behind_wins() {
        let (shell, bar) = desk(true, Some("0"));
        assert!(bar.has_backup());
        bar.hide().unwrap();
        bar.restore().unwrap();
        assert!(!shell.autohide.get() && !shell.ghost.get() && !bar.has_backup());
    }

    #[test]
    fn a_user_who_hides_the_taskbar_keeps_that() {
        let (shell, bar) = desk(true, None);
        bar.hide().unwrap();
        bar.restore().unwrap();
        assert!(shell.autohide.get() && !shell.ghost.get());
        assert_eq!(in_file(&shell), None);
    }

    #[test]
    fn without_a_saved_setting_nothing_is_hidden() {
        let (shell, bar) = desk(false, None);
        // A folder where the file should be cannot be written.
        fs::create_dir(&shell.file).unwrap();
        assert!(matches!(bar.hide(), Err(Trouble::Backup(_))));
        assert!(shell.held.borrow().is_empty());
    }

    #[test]
    fn the_file_goes_only_when_the_taskbar_is_back() {
        let (shell, bar) = desk(false, None);
        bar.hide().unwrap();
        shell.refuses.set(true);
        assert!(matches!(bar.restore(), Err(Trouble::NotConfirmed)));
        assert_eq!(in_file(&shell).as_deref(), Some("0"));
        shell.refuses.set(false);
        bar.restore().unwrap();
        assert_eq!(in_file(&shell), None);
    }

    #[test]
    fn a_damaged_file_still_shows_the_taskbar() {
        let (shell, bar) = desk(true, Some("x"));
        shell.ghost.set(true);
        assert!(matches!(bar.restore(), Err(Trouble::CorruptBackup)));
        assert!(!shell.ghost.get());
        assert_eq!(in_file(&shell).as_deref(), Some("x"));
    }

    #[test]
    fn a_file_the_guard_deleted_is_written_again_as_it_was() {
        let (shell, bar) = desk(false, None);
        bar.hide().unwrap();
        fs::remove_file(&shell.file).unwrap();
        bar.hide().unwrap();
        assert_eq!(in_file(&shell).as_deref(), Some("0"));
    }

    #[test]
    fn without_explorer_nothing_is_touched() {
        let (shell, bar) = desk(true, Some("0"));
        shell.missing.set(true);
        assert!(matches!(bar.hide(), Err(Trouble::ShellMissing)));
        assert!(matches!(bar.restore(), Err(Trouble::ShellMissing)));
        assert!(shell.held.borrow().is_empty() && !bar.needs_repair());
        assert_eq!(in_file(&shell).as_deref(), Some("0"));
        shell.missing.set(false);
        assert!(bar.needs_repair());
    }
}
