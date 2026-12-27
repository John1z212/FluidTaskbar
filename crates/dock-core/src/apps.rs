//! Which windows belong to which icon, and what a click on an icon does.

use crate::WindowId;

/// A window that belongs on the taskbar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Window {
    pub id: WindowId,
    /// The app Windows says it belongs to.
    pub app_id: Option<String>,
    /// The app Windows works out for a window that does not say.
    pub known_as: Option<String>,
    pub exe: String,
    /// The name of its app.
    pub name: String,
    pub title: String,
    /// What it says about itself where one program shows several apps, such as the profiles of
    /// a browser: what opens another one, and where its icon lies, as a file and a number.
    pub again: Option<String>,
    pub icon: Option<String>,
}

/// An app that keeps its icon while it is closed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pin {
    pub name: String,
    pub app_id: Option<String>,
    pub exe: Option<String>,
    /// What starts it: a shortcut, a program, `shell:AppsFolder\` and an app id, or a program
    /// between quotation marks and what it is told.
    pub open: String,
    /// Where its own icon lies, if that is not the one of what starts it.
    pub icon: Option<String>,
}

/// Names an app for as long as it is on the dock, and again after a restart.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct AppKey(String);

impl AppKey {
    /// From an app id if there is one, else from the program.
    pub fn new(app_id: Option<&str>, exe: &str) -> Self {
        Self(app_id.unwrap_or(exe).to_lowercase())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub key: AppKey,
    pub name: String,
    /// What starts another one.
    pub open: String,
    pub app_id: Option<String>,
    pub exe: Option<String>,
    pub icon: Option<String>,
    pub pinned: bool,
    /// In the order they were opened.
    pub windows: Vec<WindowId>,
}

impl App {
    fn new(Pin { name, app_id, exe, open, icon }: Pin, pinned: bool) -> Self {
        let key = AppKey::new(app_id.as_deref(), exe.as_deref().unwrap_or(&open));
        Self { key, name, open, app_id, exe, icon, pinned, windows: Vec::new() }
    }

    fn of_window(window: &Window) -> Self {
        // Only packaged apps are sure to be found by their id.
        let packaged = window.app_id.as_ref().filter(|id| id.contains('!'));
        let open = packaged.map(|id| format!("shell:AppsFolder\\{id}")).or_else(|| window.again.clone());
        let open = open.unwrap_or_else(|| window.exe.clone());
        let (name, app_id, exe) = (window.name.clone(), window.app_id.clone(), Some(window.exe.clone()));
        Self::new(Pin { name, app_id, exe, open, icon: window.icon.clone() }, false)
    }

    /// The program itself, if it can be started as such: apps of the Store cannot.
    pub fn program(&self) -> Option<&String> {
        self.exe.as_ref().filter(|exe| !exe.is_empty() && !exe.to_lowercase().contains("\\windowsapps\\"))
    }

    /// Whether a shortcut opens it, which has a name and an icon of its own.
    fn is_shortcut(&self) -> bool {
        self.open.to_lowercase().ends_with(".lnk")
    }

    /// Takes over what the first window that says something says about itself.
    fn learn(&mut self, windows: &[Window]) {
        let own = self.windows.iter().filter_map(|id| windows.iter().find(|window| window.id == *id));
        let told = own.into_iter().find(|window| window.icon.is_some());
        if self.is_shortcut() {
            // Closed, it looks like its shortcut again.
            self.icon = told.and_then(|window| window.icon.clone());
        } else if let Some(window) = told {
            self.icon = window.icon.clone();
            if let Some(again) = &window.again {
                (self.open, self.name) = (again.clone(), window.name.clone());
            }
        }
    }

    /// How surely the window belongs to this app; 0 is not at all.
    fn fits(&self, window: &Window) -> u8 {
        fn small(text: &str) -> impl Iterator<Item = char> {
            text.chars().flat_map(char::to_lowercase)
        }
        let same = |a: &str, b: &str| small(a).eq(small(b));
        match (&window.app_id, &self.app_id) {
            (Some(a), Some(b)) => 2 * u8::from(same(a, b)),
            (None, Some(b)) if window.known_as.as_ref().is_some_and(|a| same(a, b)) => 2,
            // Without an id on both sides only the program is left to go by.
            _ => u8::from(self.exe.as_ref().is_some_and(|exe| same(exe, &window.exe))),
        }
    }
}

/// Every icon, in the order they stand on the dock.
#[derive(Clone, Debug, Default)]
pub struct Apps {
    list: Vec<App>,
}

impl Apps {
    pub fn new(pins: Vec<Pin>) -> Self {
        let mut apps = Self::default();
        for app in pins.into_iter().map(|pin| App::new(pin, true)) {
            if apps.get(&app.key).is_none() {
                apps.list.push(app);
            }
        }
        apps
    }

    pub fn list(&self) -> &[App] {
        &self.list
    }

    pub fn get(&self, key: &AppKey) -> Option<&App> {
        self.list.iter().find(|app| app.key == *key)
    }

    fn place(&self, key: &AppKey) -> Option<usize> {
        self.list.iter().position(|app| app.key == *key)
    }

    /// Takes over the windows there are now, in any order. Returns whether the dock looks
    /// different.
    pub fn update(&mut self, windows: &[Window]) -> bool {
        let before = self.list.clone();
        let mut homes = Vec::with_capacity(windows.len());
        for window in windows {
            let fits = self.list.iter().enumerate().rev().map(|(i, app)| (app.fits(window), i));
            let home = match fits.max_by_key(|(sure, _)| *sure) {
                Some((1.., home)) => home,
                _ => {
                    self.list.push(App::of_window(window));
                    self.list.len() - 1
                }
            };
            homes.push((window.id, home));
        }
        for (i, app) in self.list.iter_mut().enumerate() {
            app.windows.retain(|id| homes.contains(&(*id, i)));
        }
        for (id, home) in homes {
            if !self.list[home].windows.contains(&id) {
                self.list[home].windows.push(id);
            }
        }
        self.drop_empty();
        self.list.iter_mut().for_each(|app| app.learn(windows));
        self.list != before
    }

    /// Puts an icon at `place`, counted without it.
    pub fn move_to(&mut self, key: &AppKey, place: usize) {
        if let Some(from) = self.place(key) {
            let app = self.list.remove(from);
            self.list.insert(place.min(self.list.len()), app);
        }
    }

    /// Keeps the icon of a running app, next to the others that stay.
    pub fn pin(&mut self, key: &AppKey) {
        if let Some(from) = self.place(key).filter(|i| !self.list[*i].pinned) {
            let app = self.list.remove(from);
            self.insert_pinned(app);
        }
    }

    /// Pins an app that may not be on the dock yet. Returns which one it is there.
    pub fn pin_new(&mut self, pin: Pin) -> AppKey {
        let app = App::new(pin, true);
        let known = self.list.iter().find(|known| known.key == app.key || app.exe.is_some() && known.exe == app.exe);
        match known.map(|known| known.key.clone()) {
            Some(known) => {
                self.pin(&known);
                known
            }
            None => {
                let key = app.key.clone();
                self.insert_pinned(app);
                key
            }
        }
    }

    fn insert_pinned(&mut self, app: App) {
        let place = self.list.iter().rposition(|app| app.pinned).map_or(0, |last| last + 1);
        self.list.insert(place, App { pinned: true, ..app });
    }

    pub fn unpin(&mut self, key: &AppKey) {
        if let Some(i) = self.place(key) {
            self.list[i].pinned = false;
            self.drop_empty();
        }
    }

    /// The icons that stay, for the settings.
    pub fn pins(&self) -> Vec<Pin> {
        let pinned = self.list.iter().filter(|app| app.pinned).cloned();
        let pin = |app: App| {
            let icon = app.icon.clone().filter(|_| !app.is_shortcut());
            Pin { name: app.name, app_id: app.app_id, exe: app.exe, open: app.open, icon }
        };
        pinned.map(pin).collect()
    }

    fn drop_empty(&mut self) {
        self.list.retain(|app| app.pinned || !app.windows.is_empty());
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Start the app, or one more of it.
    Open,
    Switch(WindowId),
    Minimize(WindowId),
    /// Bring the window that was used last.
    Latest,
    OpenAsAdmin,
}

/// What is asked for with the keys that are held during a click, as Windows has them.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Ask {
    #[default]
    Plain,
    /// Shift, or the middle button: one more window.
    New,
    /// Ctrl: its windows, one after the other.
    Next,
    /// Ctrl and shift.
    Admin,
    /// Alt, only with Windows and a digit.
    Menu,
}

impl Ask {
    pub fn held(shift: bool, ctrl: bool, alt: bool) -> Self {
        match (shift, ctrl, alt) {
            (.., true) => Self::Menu,
            (true, true, _) => Self::Admin,
            (true, ..) => Self::New,
            (_, true, _) => Self::Next,
            _ => Self::Plain,
        }
    }
}

/// What a click on the icon does. `front` is the window in use. Several windows come one after
/// the other, beginning with the last one that was used: to choose one there are the previews.
pub fn click(app: &App, front: Option<WindowId>, ask: Ask) -> Action {
    let at = app.windows.iter().position(|id| front == Some(*id));
    match (ask, &app.windows[..]) {
        (Ask::Admin, _) => Action::OpenAsAdmin,
        (Ask::New, _) | (_, []) => Action::Open,
        (Ask::Plain | Ask::Menu, [only]) if at.is_some() => Action::Minimize(*only),
        (_, [only]) => Action::Switch(*only),
        (_, all) => at.map_or(Action::Latest, |at| Action::Switch(all[(at + 1) % all.len()])),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pin(id: &str, exe: &str) -> Pin {
        let some = |s: &str| (!s.is_empty()).then(|| s.to_string());
        Pin { name: id.into(), app_id: some(id), exe: some(exe), open: format!("{id}.lnk"), icon: None }
    }

    fn window(id: WindowId, app_id: &str, exe: &str) -> Window {
        let app_id = (!app_id.is_empty()).then(|| app_id.to_string());
        Window { id, app_id, known_as: None, exe: exe.into(), name: exe.into(), ..Window::default() }
    }

    fn keys(apps: &Apps) -> Vec<&str> {
        apps.list().iter().map(|a| a.key.as_str()).collect()
    }

    #[test]
    fn an_app_pinned_from_start_takes_its_open_icon_over() {
        let mut apps = Apps::new(vec![pin("a", "")]);
        apps.update(&[window(1, "", "C:\\b.exe"), window(2, "c", "C:\\c.exe")]);
        apps.pin_new(pin("other-id", "C:\\b.exe"));
        apps.pin_new(pin("d", "C:\\d.exe"));
        let pinned: Vec<bool> = apps.list().iter().map(|app| app.pinned).collect();
        assert_eq!((keys(&apps), pinned), (vec!["a", "c:\\b.exe", "d", "c"], vec![true, true, true, false]));
    }

    #[test]
    fn each_profile_of_a_browser_has_its_own_picture_and_opens_itself() {
        let exe = r"c:\chrome.exe";
        let profile = |id, n: u8| Window {
            name: format!("P{n}"),
            again: Some(format!(r#""{exe}" --profile-directory="Profile {n}""#)),
            icon: Some(format!(r"c:\{n}\Google Profile.ico,0")),
            ..window(id, &format!("Chrome.Profile{n}"), exe)
        };
        let whole = Window { icon: Some(r"c:\0\Google Profile.ico,0".into()), ..window(9, "Chrome", exe) };
        let mut apps = Apps::new(vec![pin("Chrome", exe)]);
        apps.update(&[profile(1, 1), profile(2, 2), whole.clone()]);
        assert_eq!(
            apps.list().iter().map(|app| app.icon.clone()).collect::<Vec<_>>(),
            [whole.icon.clone(), profile(1, 1).icon, profile(2, 2).icon]
        );
        assert_eq!((&*apps.list()[1].open, &*apps.list()[1].name), (&*profile(1, 1).again.unwrap(), "P1"));
        // One that stays keeps all of that; the shortcut looks like itself once it is closed.
        let key = apps.list()[2].key.clone();
        apps.pin(&key);
        assert_eq!(apps.pins().iter().map(|pin| pin.icon.is_some()).collect::<Vec<_>>(), [false, true]);
        assert!(apps.update(&[]));
        assert_eq!((&apps.list()[0].icon, &apps.list()[1].icon), (&None, &profile(2, 2).icon));
        // An icon that was pinned before windows were asked about this learns it.
        let mut apps = Apps::new(vec![Pin { open: exe.into(), ..pin("Chrome.Profile1", exe) }]);
        apps.update(&[profile(1, 1)]);
        assert_eq!(apps.pins()[0].open, profile(1, 1).again.unwrap());
    }

    #[test]
    fn a_window_joins_its_pin_by_app_id() {
        let mut apps = Apps::new(vec![pin("Chrome", "")]);
        assert!(apps.update(&[window(1, "chrome", "c:\\chrome.exe")]));
        assert_eq!((apps.list().len(), &apps.list()[0].windows[..]), (1, &[1][..]));
    }

    #[test]
    fn a_window_without_an_id_joins_by_program() {
        let mut apps = Apps::new(vec![pin("com.vng.zalo", "c:\\x\\zalo.exe")]);
        apps.update(&[window(1, "", "C:\\X\\ZALO.exe")]);
        assert_eq!(keys(&apps), ["com.vng.zalo"]);
    }

    #[test]
    fn a_program_started_by_another_joins_the_pin_windows_knows_it_by() {
        let mut apps = Apps::new(vec![pin("com.vng.zalo", "c:\\zalo\\zalo.exe")]);
        let known_as = Some("com.vng.Zalo".to_string());
        apps.update(&[Window { known_as, ..window(1, "", "c:\\zalo\\zalo-26\\zalo.exe") }]);
        assert_eq!((keys(&apps), &apps.list()[0].windows[..]), (vec!["com.vng.zalo"], &[1][..]));
    }

    #[test]
    fn what_windows_works_out_never_parts_a_window_from_its_program() {
        let mut apps = Apps::new(vec![pin("tool", "c:\\tool.exe")]);
        apps.update(&[Window { known_as: Some("{7c5a}\\tool.exe".into()), ..window(1, "", "c:\\tool.exe") }]);
        assert_eq!(keys(&apps), ["tool"]);
    }

    #[test]
    fn a_web_app_is_not_its_browser() {
        let mut apps = Apps::new(vec![pin("Chrome", "c:\\chrome.exe")]);
        apps.update(&[window(1, "Chrome._crx_mail", "c:\\chrome.exe")]);
        assert_eq!(keys(&apps), ["chrome", "chrome._crx_mail"]);
    }

    #[test]
    fn other_apps_follow_in_the_order_they_opened() {
        let mut apps = Apps::new(vec![pin("a", "")]);
        apps.update(&[window(1, "c", "")]);
        apps.update(&[window(2, "b", ""), window(1, "c", "")]);
        assert_eq!(keys(&apps), ["a", "c", "b"]);
        apps.update(&[window(2, "b", "")]);
        apps.update(&[window(3, "c", ""), window(2, "b", "")]);
        assert_eq!(keys(&apps), ["a", "b", "c"]);
    }

    #[test]
    fn windows_keep_their_order_when_the_front_one_changes() {
        let mut apps = Apps::new(vec![]);
        apps.update(&[window(1, "a", ""), window(2, "a", ""), window(3, "b", "")]);
        assert!(!apps.update(&[window(3, "b", ""), window(2, "a", ""), window(1, "a", "")]));
        assert_eq!(apps.list()[0].windows, [1, 2]);
    }

    #[test]
    fn a_late_app_id_moves_the_window_without_a_second_icon() {
        let mut apps = Apps::new(vec![pin("notion.id", "c:\\notion.exe")]);
        apps.update(&[window(1, "", "c:\\helper.exe")]);
        assert_eq!(apps.list().len(), 2);
        assert!(apps.update(&[window(1, "notion.id", "c:\\helper.exe")]));
        assert_eq!((keys(&apps), &apps.list()[0].windows[..]), (vec!["notion.id"], &[1][..]));
    }

    #[test]
    fn unpinning_a_running_app_keeps_its_place() {
        let mut apps = Apps::new(vec![pin("a", ""), pin("b", "")]);
        apps.update(&[window(1, "a", "")]);
        let key = apps.list()[0].key.clone();
        apps.unpin(&key);
        assert_eq!((keys(&apps), apps.pins().len()), (vec!["a", "b"], 1));
        apps.update(&[]);
        assert_eq!(keys(&apps), ["b"]);
    }

    #[test]
    fn unpinning_a_closed_app_removes_it() {
        let mut apps = Apps::new(vec![pin("a", ""), pin("b", "")]);
        let key = apps.list()[0].key.clone();
        apps.unpin(&key);
        assert_eq!(keys(&apps), ["b"]);
    }

    #[test]
    fn pinning_puts_it_after_the_last_pin() {
        let mut apps = Apps::new(vec![pin("a", "")]);
        apps.update(&[window(1, "c", "c.exe"), window(2, "b", "b.exe")]);
        let key = apps.list()[2].key.clone();
        apps.pin(&key);
        assert_eq!(keys(&apps), ["a", "b", "c"]);
        assert_eq!(apps.pins()[1].open, "b.exe");
    }

    #[test]
    fn a_pin_made_here_opens_the_same_app() {
        let mut apps = Apps::new(vec![]);
        apps.update(&[window(1, "Pack_1!App", "c:\\host.exe"), window(2, "", "c:\\old.exe")]);
        for key in apps.list().iter().map(|a| a.key.clone()).collect::<Vec<_>>() {
            apps.pin(&key);
        }
        let pins = apps.pins();
        assert_eq!((&pins[0].open[..], &pins[1].open[..]), ("shell:AppsFolder\\Pack_1!App", "c:\\old.exe"));
        let mut again = Apps::new(pins);
        again.update(&[window(5, "", "c:\\old.exe"), window(6, "Pack_1!App", "c:\\host.exe")]);
        assert_eq!(keys(&again), ["pack_1!app", "c:\\old.exe"]);
    }

    #[test]
    fn moving_a_pin_changes_the_saved_order() {
        let mut apps = Apps::new(vec![pin("a", ""), pin("b", ""), pin("c", "")]);
        let key = apps.list()[2].key.clone();
        apps.move_to(&key, 0);
        assert_eq!(apps.pins().iter().map(|p| &p.name[..]).collect::<Vec<_>>(), ["c", "a", "b"]);
        apps.move_to(&key, 99);
        assert_eq!(keys(&apps), ["a", "b", "c"]);
    }

    #[test]
    fn two_pins_of_one_app_are_one_icon() {
        assert_eq!(Apps::new(vec![pin("a", ""), pin("A", "")]).list().len(), 1);
    }

    #[test]
    fn click_rules() {
        let mut apps = Apps::new(vec![pin("a", "")]);
        assert_eq!(click(&apps.list()[0], None, Ask::Plain), Action::Open);
        apps.update(&[window(1, "a", "")]);
        assert_eq!(click(&apps.list()[0], Some(1), Ask::Plain), Action::Minimize(1));
        assert_eq!(click(&apps.list()[0], Some(9), Ask::Plain), Action::Switch(1));
        assert_eq!(click(&apps.list()[0], Some(1), Ask::New), Action::Open);
        apps.update(&[window(1, "a", ""), window(2, "a", "")]);
        // They come one after the other, beginning with the last one that was used.
        for ask in [Ask::Plain, Ask::Next] {
            let next = |front| click(&apps.list()[0], front, ask);
            assert_eq!([next(Some(9)), next(Some(1))], [Action::Latest, Action::Switch(2)]);
            assert_eq!(next(Some(2)), Action::Switch(1));
        }
        assert_eq!(click(&apps.list()[0], Some(1), Ask::held(true, true, false)), Action::OpenAsAdmin);
    }
}
