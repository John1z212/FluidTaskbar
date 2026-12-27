//! What stands on the first page of Start, and how the user arranges it.

use std::sync::Arc;

use serde_json::{Value, json};

use crate::{apps::AppKey, find::plain, speech::say};

/// Something in the list of apps of Windows.
#[derive(Clone, Debug, PartialEq)]
pub struct StartApp {
    pub key: AppKey,
    pub name: String,
    /// What starts it.
    pub open: String,
    /// The file behind it, if there is one.
    pub file: Option<String>,
    /// Not a manual, a web page or something that removes an app.
    pub is_app: bool,
    /// Where Windows keeps it, in the words of Windows. Finds its icon faster.
    pub place: Arc<[u8]>,
}

impl StartApp {
    /// `target` is the file behind it, if there is one.
    pub fn new(id: &str, name: &str, target: Option<&str>) -> Self {
        let end = |ends: &[&str], text: &str| ends.iter().any(|e| text.ends_with(e));
        let file = target.unwrap_or_default().to_lowercase();
        let (title, program) = (plain(name), file.rsplit('\\').next().unwrap_or_default());
        let paper = end(&[".pdf", ".txt", ".url", ".htm", ".html", ".chm", ".rtf", ".doc", ".docx", ".md"], &file);
        let web = file.starts_with("http:") || file.starts_with("https:");
        let removes = ["uninstall", "go cai dat"].iter().any(|t| title.starts_with(t)) || program.starts_with("unins");
        Self {
            key: AppKey::new(Some(id), ""),
            name: name.into(),
            open: format!("shell:AppsFolder\\{id}"),
            file: target.filter(|file| !file.is_empty()).map(Into::into),
            is_app: !(paper || web || removes),
            place: Arc::default(),
        }
    }

    /// A file that stands in Start like an app.
    pub fn of_file(path: &str) -> Self {
        let name = path.rsplit('\\').next().unwrap_or(path).into();
        let (open, file) = (path.into(), Some(path.into()));
        Self { key: AppKey::new(None, path), name, open, file, is_app: false, place: Arc::default() }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    pub name: String,
    pub apps: Vec<AppKey>,
}

/// Groups stand first, below them the apps that are in none. An app is in one place only.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StartLayout {
    pub groups: Vec<Group>,
    pub apps: Vec<AppKey>,
}

/// Where a dragged app is let go of.
#[derive(Clone, Debug, PartialEq)]
pub enum Spot {
    /// On another app, which makes a group of the two.
    Onto(AppKey),
    /// Among the apps in no group, counted without it.
    Place(usize),
    /// At a place in a group, counted without it. After the last if there is none such.
    Within(usize, usize),
}

impl StartLayout {
    /// The pins of the Start of Windows, as `Export-StartLayout` writes them.
    pub fn from_windows(json: &str, apps: &[StartApp]) -> Self {
        let read: Value = serde_json::from_str(json).unwrap_or_default();
        let list = read.get("pinnedList").and_then(Value::as_array).map_or(&[][..], |list| list);
        let mut layout = Self::default();
        for pin in list {
            let text = |key| pin.get(key).and_then(Value::as_str);
            let id = text("packagedAppId").or(text("desktopAppId")).map(|id| AppKey::new(Some(id), ""));
            // A shortcut is known by its file, which is named like the app.
            let link = text("desktopAppLink").and_then(|link| link.rsplit(['\\', '/']).next());
            let name = link.map(|file| file.to_lowercase().trim_end_matches(".lnk").to_string());
            let known = apps.iter().find(|app| Some(&app.key) == id.as_ref() || Some(app.name.to_lowercase()) == name);
            if let Some(app) = known {
                layout.pin(&app.key);
            }
        }
        layout
    }

    pub fn all(&self) -> impl Iterator<Item = &AppKey> {
        self.groups.iter().flat_map(|group| &group.apps).chain(&self.apps)
    }

    pub fn has(&self, app: &AppKey) -> bool {
        self.all().any(|known| known == app)
    }

    pub fn pin(&mut self, app: &AppKey) {
        if !self.has(app) {
            self.apps.push(app.clone());
        }
    }

    pub fn unpin(&mut self, app: &AppKey) {
        self.take(app);
        self.tidy();
    }

    pub fn put(&mut self, app: &AppKey, spot: &Spot) {
        match spot {
            Spot::Onto(other) if other != app && self.apps.contains(other) => {
                self.take(app);
                self.take(other);
                self.groups
                    .push(Group {
                        name: say("Nhóm mới", "New group").into(), apps: vec![other.clone(), app.clone()]
                    });
            }
            Spot::Within(group, place) if *group < self.groups.len() => {
                self.take(app);
                let apps = &mut self.groups[*group].apps;
                apps.insert((*place).min(apps.len()), app.clone());
            }
            Spot::Place(place) => {
                self.take(app);
                self.apps.insert((*place).min(self.apps.len()), app.clone());
            }
            _ => return,
        }
        self.tidy();
    }

    pub fn rename(&mut self, group: usize, name: &str) {
        if let Some(group) = self.groups.get_mut(group).filter(|_| !name.trim().is_empty()) {
            group.name = name.trim().into();
        }
    }

    fn take(&mut self, app: &AppKey) {
        self.apps.retain(|known| known != app);
        self.groups.iter_mut().for_each(|group| group.apps.retain(|known| known != app));
    }

    /// A group of one is none.
    fn tidy(&mut self) {
        let alone = self.groups.iter().filter(|g| g.apps.len() == 1).flat_map(|g| g.apps.clone()).collect::<Vec<_>>();
        self.groups.retain(|group| group.apps.len() > 1);
        self.apps.splice(0..0, alone);
    }

    /// Its apps stand on their own again.
    pub fn ungroup(&mut self, group: usize) {
        if group < self.groups.len() {
            let apps = self.groups.remove(group).apps;
            self.apps.splice(0..0, apps);
        }
    }

    pub fn read(value: &Value) -> Option<Self> {
        let all = value.as_object()?;
        fn list(value: Option<&Value>) -> impl Iterator<Item = &Value> {
            value.and_then(Value::as_array).into_iter().flatten()
        }
        let apps = |value| list(value).filter_map(Value::as_str).map(|key| AppKey::new(None, key));
        let mut layout = Self::default();
        for group in list(all.get("groups")) {
            let Some(name) = group.get("name").and_then(Value::as_str) else { continue };
            let apps = apps(group.get("apps")).filter(|app| !layout.has(app)).collect();
            layout.groups.push(Group { name: name.into(), apps });
        }
        apps(all.get("apps")).for_each(|app| layout.pin(&app));
        layout.tidy();
        Some(layout)
    }

    pub fn write(&self) -> Value {
        let list = |apps: &[AppKey]| -> Value { apps.iter().map(AppKey::as_str).collect() };
        let groups: Vec<Value> = self.groups.iter().map(|g| json!({"name": g.name, "apps": list(&g.apps)})).collect();
        json!({"groups": groups, "apps": list(&self.apps)})
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(name: &str) -> AppKey {
        AppKey::new(None, name)
    }

    fn layout(apps: &[&str]) -> StartLayout {
        StartLayout { groups: Vec::new(), apps: apps.iter().map(|a| key(a)).collect() }
    }

    fn names(apps: &[AppKey]) -> Vec<&str> {
        apps.iter().map(AppKey::as_str).collect()
    }

    #[test]
    fn pins_come_over_in_order() {
        let apps = [
            StartApp::new("Chrome", "Google Chrome", Some("C:\\chrome.exe")),
            StartApp::new("Maker.Mail_x!App", "Thư", None),
            StartApp::new("Word.15", "Word", Some("C:\\word.exe")),
        ];
        let json = r#"{"pinnedList":[{"packagedAppId":"maker.mail_X!App"},{"desktopAppLink":"%ALLUSERSPROFILE%\\Start Menu\\Word.lnk"},
            {"packagedAppId":"Gone_y!App"},{"desktopAppLink":"%APPDATA%\\google chrome.lnk"},{"desktopAppId":"Word.15"},{"secondaryTile":{}}]}"#;
        let layout = StartLayout::from_windows(json, &apps);
        assert_eq!(names(&layout.apps), ["maker.mail_x!app", "word.15", "chrome"]);
        assert_eq!(StartLayout::from_windows("nonsense", &apps), StartLayout::default());
    }

    #[test]
    fn an_app_dropped_on_an_app_makes_a_group() {
        let mut l = layout(&["a", "b", "c"]);
        l.put(&key("c"), &Spot::Onto(key("a")));
        assert_eq!((names(&l.groups[0].apps), names(&l.apps)), (vec!["a", "c"], vec!["b"]));
        assert!(!l.groups[0].name.is_empty());
        l.put(&key("b"), &Spot::Within(0, usize::MAX));
        assert_eq!((names(&l.groups[0].apps), l.apps.len()), (vec!["a", "c", "b"], 0));
        // On itself, or on one that is in a group already.
        let mut l = layout(&["a", "b"]);
        l.put(&key("a"), &Spot::Onto(key("a")));
        assert_eq!(l, layout(&["a", "b"]));
    }

    #[test]
    fn a_group_with_one_app_left_dissolves() {
        let mut l = layout(&["a", "b", "c"]);
        l.put(&key("b"), &Spot::Onto(key("a")));
        l.put(&key("a"), &Spot::Place(1));
        assert_eq!((l.groups.len(), names(&l.apps)), (0, vec!["b", "c", "a"]));
        l.put(&key("b"), &Spot::Onto(key("a")));
        l.unpin(&key("a"));
        assert_eq!((l.groups.len(), names(&l.apps)), (0, vec!["b", "c"]));
    }

    #[test]
    fn an_app_moves_between_groups_even_when_one_dissolves() {
        let mut l = layout(&["a", "b", "c", "d"]);
        l.put(&key("b"), &Spot::Onto(key("a")));
        l.put(&key("d"), &Spot::Onto(key("c")));
        // The first group goes, so the second one is the first now.
        l.put(&key("a"), &Spot::Within(1, usize::MAX));
        assert_eq!((l.groups.len(), names(&l.groups[0].apps), names(&l.apps)), (1, vec!["c", "d", "a"], vec!["b"]));
        l.put(&key("a"), &Spot::Within(7, usize::MAX));
        assert!(l.has(&key("a")));
    }

    #[test]
    fn apps_change_places_within_a_group_of_two() {
        let mut l = layout(&["a", "b"]);
        l.put(&key("b"), &Spot::Onto(key("a")));
        l.put(&key("b"), &Spot::Within(0, 0));
        assert_eq!((l.groups.len(), names(&l.groups[0].apps)), (1, vec!["b", "a"]));
    }

    #[test]
    fn an_app_is_pinned_once() {
        let mut l = layout(&["a", "b"]);
        l.pin(&key("c"));
        l.pin(&key("a"));
        assert_eq!(names(&l.apps), ["a", "b", "c"]);
        l.put(&key("a"), &Spot::Place(9));
        assert_eq!(names(&l.apps), ["b", "c", "a"]);
        l.put(&key("a"), &Spot::Onto(key("b")));
        l.rename(0, "  Học  ");
        l.rename(0, "   ");
        assert_eq!(l.groups[0].name, "Học");
        l.ungroup(0);
        assert_eq!((l.groups.len(), l.apps.len()), (0, 3));
    }

    #[test]
    fn documents_stay_out_of_all_apps() {
        let is_app = |name: &str, target: &str| StartApp::new("x", name, Some(target)).is_app;
        assert!(is_app("Word", "C:\\word.exe") && is_app("Máy ảnh", "") && is_app("Console", "C:\\a.msc"));
        for (name, target) in [
            ("Manual", "C:\\a.PDF"),
            ("Read me", "C:\\readme.txt"),
            ("Home page", "https://a.example/"),
            ("Web", "C:\\site.url"),
            ("Uninstall Git", "C:\\unins000.exe"),
            ("Gỡ cài đặt UniKey", "C:\\u.exe"),
        ] {
            assert!(!is_app(name, target), "{name}");
        }
    }

    #[test]
    fn the_layout_is_the_same_after_a_restart() {
        let mut l = layout(&["a", "b", "c"]);
        l.put(&key("b"), &Spot::Onto(key("a")));
        l.rename(0, "Học \"tập\"");
        assert_eq!(StartLayout::read(&l.write()), Some(l));
        assert_eq!(StartLayout::read(&Value::Null), None);
        // What cannot be read is left out, the rest stays.
        let some = serde_json::json!({"groups": [3, {"name": "N", "apps": ["a", "b", 5]}], "apps": ["c", "a", null]});
        let l = StartLayout::read(&some).unwrap();
        assert_eq!((names(&l.groups[0].apps), names(&l.apps)), (vec!["a", "b"], vec!["c"]));
    }
}
