//! What the user chose.

use std::{collections::BTreeMap, io, path::Path};

use serde_json::{Value, json};

use crate::{
    apps::Pin,
    file::{self, Object, Reader},
    flight::Style,
    hidden::Hidden,
    options::Options,
    speech::Speech,
    start::StartLayout,
    widgets::{Detail, Place, Widget, Widgets},
    zones::{Block, Zones},
};

choices! {
    /// What the pointer does to the icons.
    Hover {
        /// The icon and its neighbours grow.
        Zoom "zoom" "Phóng to" "Grow",
        /// A drop of glass runs along under the pointer.
        Drop "drop" "Giọt kính" "Glass drop",
        /// The icon rises.
        Lift "lift" "Nhấc lên" "Lift up",
        Off "off" "Không" "None",
    }
}

choices! {
    /// What happens where a window meets the dock.
    Maximized {
        /// The dock hides while a window lies over its place, see `dodge`.
        Dodge "dodge" "Tự ẩn" "Hide by itself",
        /// Maximised windows end above it.
        Above "above" "Chừa chỗ cho dock" "Keep space for the dock",
        /// They go down to the edge, and it stands on them.
        Behind "behind" "Nằm dưới dock" "Go under the dock",
    }
}

choices! {
    /// Whose Start the Windows key opens.
    WinKeyFor {
        Dock "dock" "Start của dock" "The dock's Start",
        Windows "windows" "Start của Windows" "Windows Start",
    }
}

choices! {
    /// Who shows all windows at once when the Windows key and Tab are pressed, and how.
    WinTab {
        Roots "roots" "Mọc từ icon" "Out of the icons",
        Desk "desk" "Bàn nghiêng" "Desk",
        Theatre "theatre" "Sân khấu" "Theatre",
        Dome "dome" "Vòm" "Dome",
        Water "water" "Mặt nước" "Water",
        Tiles "tiles" "Gạch lật" "Tiles",
        Hall "hall" "Hành lang" "Hallway",
        Silk "silk" "Dải lụa" "Silk",
        Line "line" "Dây phơi" "Clothesline",
        Lamps "lamps" "Đèn trời" "Sky lanterns",
        Planets "planets" "Hành tinh" "Planets",
        Stars "stars" "Chòm sao" "Stars",
        Lens "lens" "Mắt cá" "Fisheye",
        Shelf "shelf" "Kệ kính" "Glass shelves",
        Comb "comb" "Tổ ong" "Honeycomb",
        Windows "windows" "Của Windows" "Windows' own",
    }
}

choices! {
    /// Who shows the windows when Alt and Tab are pressed, and how.
    AltTab {
        Tray "tray" "Dock mọc lên" "The dock grows",
        Fan "fan" "Xòe quạt" "Fan",
        Ring "ring" "Vòng xoay" "Carousel",
        Stack "stack" "Xấp nghiêng" "Stack",
        Cover "cover" "Lướt bìa" "Cover flow",
        Drops "drops" "Giọt lỏng" "Drops",
        Tunnel "tunnel" "Đường hầm" "Tunnel",
        Spiral "spiral" "Xoắn ốc" "Spiral",
        Wheel "wheel" "Đu quay" "Ferris wheel",
        Film "film" "Cuộn phim" "Film",
        Waves "waves" "Lướt sóng" "Waves",
        Clock "clock" "Mặt đồng hồ" "Clock",
        Flower "flower" "Hoa nở" "Flower",
        Hole "hole" "Lỗ đen" "Black hole",
        Wings "wings" "Đôi cánh" "Wings",
        Windows "windows" "Của Windows" "Windows' own",
    }
}

/// In the file once the ways of Alt+Tab and Win+Tab in it are those of the user.
const NEW_WAYS: &str = "new_ways";

#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    /// `None` until the pins of the Windows taskbar were taken over.
    pub pins: Option<Vec<Pin>>,
    pub hover: Hover,
    pub maximized: Maximized,
    /// How windows go into the dock and come back.
    pub minimised: Style,
    pub win_key: WinKeyFor,
    pub alt_tab: AltTab,
    pub win_tab: WinTab,
    /// `None` until the pins of the Start of Windows were taken over.
    pub start: Option<StartLayout>,
    /// The programs that draw notifications in windows of their own, by the names of their
    /// files, and whether the dock shows those in its own way.
    pub frames: BTreeMap<String, bool>,
    /// Whether Start may offer to get Everything.
    pub offers: bool,
    /// The version of the dock the user does not want to hear of.
    pub skipped: Option<String>,
    /// Nothing in these folders is found.
    pub hidden: Hidden,
    pub options: Options,
    pub widgets: Widgets,
    pub zones: Zones,
    /// What the dock speaks.
    pub speech: Speech,
}

impl Default for Config {
    fn default() -> Self {
        Self::read("{}").0
    }
}

impl Config {
    /// Every value that cannot be read is the usual one. Also returns whether there was such
    /// a value.
    pub fn read(text: &str) -> (Self, bool) {
        let from = Reader::default();
        let all = from.all(text);
        let mut config = Self {
            pins: from.list(&all, "pins", read_pin),
            hover: from.get(&all, "hover", Hover::read).unwrap_or_default(),
            maximized: from.get(&all, "maximized", Maximized::read).unwrap_or_default(),
            minimised: from.get(&all, "minimised", Style::read).unwrap_or_default(),
            win_key: from.get(&all, "win_key", WinKeyFor::read).unwrap_or_default(),
            alt_tab: from.get(&all, "alt_tab", AltTab::read).unwrap_or(AltTab::Waves),
            win_tab: from.get(&all, "win_tab", WinTab::read).unwrap_or(WinTab::Desk),
            start: from.get(&all, "start", StartLayout::read),
            frames: read_frames(from.get(&all, "banner_apps", Value::as_object)),
            offers: from.get(&all, "offer_everything", Value::as_bool).unwrap_or(true),
            skipped: from.get(&all, "skip_version", |version| version.as_str().map(String::from)),
            hidden: Hidden::read(
                from.list(&all, "hidden_folders", |folder| folder.as_str().map(String::from)).unwrap_or_default(),
            ),
            options: Options::read(&from, &all),
            widgets: Widgets::read(&from, &all),
            zones: Zones::read(&from, &all),
            // The dock spoke only this one when there was no such key.
            speech: from.get(&all, "language", Speech::read).unwrap_or(Speech::Vietnamese),
        };
        // The versions up to 1.0.2 wrote their usual ways down as if they had been chosen.
        if !all.contains_key(NEW_WAYS) && (config.alt_tab, config.win_tab) == (AltTab::Tray, WinTab::Roots) {
            (config.alt_tab, config.win_tab) = (AltTab::Waves, WinTab::Desk);
        }
        (config, from.broken.get())
    }

    /// The new text of the file. What this version does not know is taken over from the text
    /// it had `before`.
    pub fn write(&self, before: &str) -> String {
        let mut all = Reader::default().all(before);
        // The last one is of a version in which others did not always see the dock.
        let maybe = ["banner_apps", "share", "offer_everything", "skip_version", "hidden_folders"];
        maybe.iter().for_each(|key| drop(all.remove(*key)));
        let mut put = |key: &str, value: Option<Value>| value.map(|value| all.insert(key.into(), value));
        put("pins", self.pins.as_ref().map(|pins| pins.iter().map(write_pin).collect()));
        put("hover", Some(self.hover.key().into()));
        put("maximized", Some(self.maximized.key().into()));
        put("minimised", Some(self.minimised.key().into()));
        put("win_key", Some(self.win_key.key().into()));
        put("alt_tab", Some(self.alt_tab.key().into()));
        put("win_tab", Some(self.win_tab.key().into()));
        put(NEW_WAYS, Some(true.into()));
        put("language", Some(self.speech.key().into()));
        put("start", self.start.as_ref().map(StartLayout::write));
        let frames = (self.frames != read_frames(None)).then(|| json!(self.frames));
        put("banner_apps", frames);
        put("offer_everything", (!self.offers).then(|| false.into()));
        put("skip_version", self.skipped.clone().map(Value::from));
        put("hidden_folders", self.hidden.write());
        self.options.write(&mut all);
        self.widgets.write(&mut all);
        self.zones.write(&mut all);
        format!("{:#}\n", Value::Object(all))
    }

    /// The settings one by one, for the log. Only what is chosen from a list: no apps, places or names.
    pub fn plain(&self) -> BTreeMap<String, String> {
        const PLAIN: [&str; 14] = [
            "hover",
            "maximized",
            "minimised",
            "win_key",
            "alt_tab",
            "win_tab",
            "language",
            "offer_everything",
            "skip_version",
            "options",
            "look",
            "details",
            "zones",
            "widgets",
        ];
        let mut out = BTreeMap::new();
        for (key, value) in Reader::default().all(&self.write("{}")) {
            match value {
                _ if !PLAIN.contains(&&*key) => {}
                Value::Object(all) => {
                    out.extend(all.iter().map(|(name, one)| (format!("{key}.{name}"), one.to_string())))
                }
                other => _ = out.insert(key, other.to_string()),
            }
        }
        out.insert("pinned".into(), self.pins.as_ref().map_or(0, Vec::len).to_string());
        out
    }

    /// How everything is at first for those who read this language.
    pub fn fresh(speech: Speech) -> Self {
        let mut config = Self { speech, ..Self::default() };
        if speech == Speech::English {
            config.widgets.flip(Detail::Lunar);
        }
        // Files that are dragged onto the dock have a place to see at once.
        config.widgets.put(Widget::Files, Place::Dock);
        config.zones.put(&config.widgets, Block::Widget(Widget::Files), 0, 0);
        config
    }

    /// Whoever has no such file yet has just got the dock.
    pub fn load(file: &Path) -> Self {
        if file.try_exists().is_ok_and(|there| !there) {
            return Self::fresh(Speech::default());
        }
        file::load(file, Self::read)
    }

    /// Adds to the file of an older version what is new in this one, with its usual value. All
    /// else stays as it is. One that is damaged is left alone until something is changed. Returns
    /// whether anything was added.
    pub fn complete(file: &Path) -> io::Result<bool> {
        if !file.try_exists()? {
            return Ok(false);
        }
        let before = file::read(file)?;
        let (config, broken) = Self::read(&before);
        let after = config.write(&before);
        let all = |text: &str| serde_json::from_str::<Value>(text).ok();
        if broken || all(&before) == all(&after) {
            return Ok(false);
        }
        file::replace(file, &after).map(|()| true)
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        file::replace(file, &self.write(&file::read(file).unwrap_or_default()))
    }
}

/// The apps the dock knows to draw their own, whatever an older file says nothing about.
fn read_frames(all: Option<&Object>) -> BTreeMap<String, bool> {
    let mut apps = BTreeMap::from([("avpui.exe".into(), true), ("zalo.exe".into(), true)]);
    if let Some(all) = all {
        apps.extend(all.iter().map(|(app, on)| (app.clone(), on.as_bool().unwrap_or(false))));
    }
    apps
}

fn read_pin(value: &Value) -> Option<Pin> {
    let text = |key: &str| value.get(key).and_then(Value::as_str).filter(|s| !s.is_empty()).map(String::from);
    let open = text("open")?;
    let name = text("name").unwrap_or_else(|| open.clone());
    Some(Pin { name, app_id: text("app_id"), exe: text("exe"), open, icon: text("icon") })
}

fn write_pin(pin: &Pin) -> Value {
    json!({ "name": pin.name, "app_id": pin.app_id, "exe": pin.exe, "open": pin.open, "icon": pin.icon })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("dock-config-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn one_bad_value_leaves_the_others() {
        let (config, broken) = Config::read(r#"{"hover":"xyz","maximized":"behind"}"#);
        assert_eq!((config.hover, config.maximized, broken), (Hover::Zoom, Maximized::Behind, true));
        assert_eq!(Config::default().maximized, Maximized::Dodge);
    }

    #[test]
    fn the_log_gets_the_settings_and_nothing_of_the_user() {
        let text = r#"{"hover":"none","pins":[{"name":"Secret","open":"C:\\Secret.lnk"}],"tray":["Secret"],"tray_hidden":["Secret"],
            "banner_apps":{"secret.exe":true},"city":{"name":"Secret","latitude":1.0,"longitude":2.0},
            "hidden_folders":["D:\\Secret"],"some_new_key":"Secret","start":{"pins":[{"app":"secret"}]}}"#;
        let plain = Config::read(text).0.plain();
        assert_eq!((&*plain["pinned"], plain["alt_tab"].is_empty()), ("1", false));
        assert!(plain.keys().any(|key| key.starts_with("options.")) && plain.contains_key("zones"));
        assert!(!format!("{plain:?}").to_lowercase().contains("secret"), "{plain:?}");
    }

    #[test]
    fn start_and_the_windows_key_are_remembered() {
        let mut config = Config {
            win_key: WinKeyFor::Windows,
            alt_tab: AltTab::Windows,
            win_tab: WinTab::Lens,
            start: Some(StartLayout::default()),
            ..Config::default()
        };
        config.frames.insert("a.exe".into(), false);
        config.start.as_mut().unwrap().pin(&crate::apps::AppKey::new(Some("a"), ""));
        assert_eq!(Config::read(&config.write("")), (config, false));
        let (damaged, broken) = Config::read(r#"{"start":7,"win_key":"dock"}"#);
        assert_eq!((damaged, broken), (Config::default(), true));
    }

    #[test]
    fn an_app_that_is_known_only_now_joins_those_of_an_older_file() {
        let frames = |text: &str| Config::read(text).0.frames;
        let old = frames(r#"{"banner_apps":{"a.exe":false,"zalo.exe":true}}"#);
        assert_eq!((old["a.exe"], old["zalo.exe"], old["avpui.exe"]), (false, true, true));
        assert!(!frames(r#"{"banner_apps":{"avpui.exe":false}}"#)["avpui.exe"], "as the user wants it");
    }

    #[test]
    fn an_offer_that_was_turned_down_stays_away() {
        assert!(Config::default().offers);
        let config = Config { offers: false, ..Config::default() };
        assert_eq!(Config::read(&config.write("")), (config, false));
    }

    #[test]
    fn hidden_folders_are_kept_and_a_wrong_one_is_skipped_alone() {
        let config = Config::read(r#"{"hidden_folders": ["D:\\Phim\\", 7, "x"], "later": 1}"#).0;
        assert_eq!(config.hidden.list(), [r"D:\Phim"]);
        let text = config.write("{}");
        assert_eq!(Config::read(&text).0.hidden, config.hidden);
        // None is left: the key goes, too.
        assert!(!Config::default().write(&text).contains("hidden_folders"));
    }

    #[test]
    fn a_bad_pin_is_skipped_alone() {
        let (config, broken) = Config::read(r#"{"pins":[{"name":"A"},{"name":"B","open":"b.lnk","app_id":"b"},7]}"#);
        let pins = config.pins.unwrap();
        assert_eq!((pins.len(), &pins[0].open[..], broken), (1, "b.lnk", true));
    }

    #[test]
    fn an_unreadable_file_is_kept_as_a_copy() {
        let dir = folder("broken");
        let file = dir.join("config.json");
        std::fs::write(&file, "{ oops").unwrap();
        assert_eq!(Config::load(&file), Config::default());
        assert_eq!(std::fs::read_to_string(dir.join("config.broken.json")).unwrap(), "{ oops");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn unknown_keys_survive_saving() {
        let dir = folder("unknown");
        let file = dir.join("config.json");
        std::fs::write(&file, r#"{"later":[1,2],"hover":"lift"}"#).unwrap();
        let mut config = Config::load(&file);
        config.hover = Hover::Zoom;
        config.save(&file).unwrap();
        let text = std::fs::read_to_string(&file).unwrap();
        assert!(text.contains("later") && text.contains("zoom"));
        assert_eq!(Config::load(&file).hover, Hover::Zoom);
        assert!(!dir.join("config.broken.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_missing_file_means_first_run() {
        assert_eq!(Config::load(std::path::Path::new("Z:\\no\\config.json")), Config::fresh(Speech::English));
        assert_eq!(Config::fresh(Speech::English).pins, None);
    }

    #[test]
    fn only_who_is_new_finds_the_file_shelf_at_the_left() {
        let files = Block::Widget(Widget::Files);
        for speech in [Speech::English, Speech::Vietnamese] {
            let new = Config::fresh(speech);
            assert_eq!(new.zones.find(&new.widgets, files), Some((0, 0)));
            // It stays there once it is saved.
            let (saved, broken) = Config::read(&new.write(""));
            assert!(!broken && saved == new);
        }
        // Those who had the dock before keep what they have, also in a file that does not say.
        for old in ["{}", r#"{"widgets":[{"name":"files","place":"drawer"}]}"#] {
            let old = Config::read(old).0;
            assert_eq!((old.widgets.place(Widget::Files), old.zones), (Place::Drawer, Zones::default()));
        }
    }

    #[test]
    fn a_file_of_an_older_version_gets_what_is_new_and_keeps_the_rest() {
        let dir = folder("older");
        let file = dir.join("config.json");
        let read = || serde_json::from_str::<Value>(&std::fs::read_to_string(&file).unwrap()).unwrap();
        assert!(!Config::complete(&file).unwrap() && !file.exists(), "who is new has none yet");
        std::fs::write(&file, r#"{"hover":"lift","options":{"speed":1.25,"later":1},"pins":[]}"#).unwrap();
        let old = Config::load(&file);
        assert!(Config::complete(&file).unwrap());
        assert_eq!(Config::load(&file), old);
        let all = read();
        assert_eq!((&all["hover"], &all["options"]["speed"]), (&json!("lift"), &json!(1.25)));
        assert_eq!((&all["options"]["switch"], &all["options"]["later"]), (&json!(1.0), &json!(1)));
        assert_eq!((&all["alt_tab"], &all["win_tab"]), (&json!("waves"), &json!("desk")));
        assert!(!Config::complete(&file).unwrap(), "once is enough");
        // What cannot be read is not written over.
        for bad in ["{ oops", r#"{"hover":7}"#] {
            std::fs::write(&file, bad).unwrap();
            assert!(!Config::complete(&file).unwrap());
            assert_eq!(std::fs::read_to_string(&file).unwrap(), bad);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn everybody_has_the_waves_and_the_desk_until_they_choose() {
        let ways = |config: Config| (config.alt_tab.key(), config.win_tab.key());
        let read = |text: &str| ways(Config::read(text).0);
        assert_eq!(ways(Config::fresh(Speech::default())), ("waves", "desk"));
        assert_eq!(read(r#"{"hover":"lift"}"#), ("waves", "desk"));
        // As the versions before wrote it, whether it was chosen or not.
        assert_eq!(read(r#"{"alt_tab":"tray","win_tab":"roots"}"#), ("waves", "desk"));
        // Whoever chose one of the two keeps both.
        assert_eq!(read(r#"{"alt_tab":"fan","win_tab":"roots"}"#), ("fan", "roots"));
        assert_eq!(read(r#"{"alt_tab":"windows","win_tab":"windows"}"#), ("windows", "windows"));
        // Once the user goes back to the old ways, they stay.
        let mut config = Config::read(r#"{"alt_tab":"tray","win_tab":"roots"}"#).0;
        (config.alt_tab, config.win_tab) = (AltTab::Tray, WinTab::Roots);
        assert_eq!(read(&config.write("{}")), ("tray", "roots"));
    }

    #[test]
    fn icons_grow_for_who_is_new_and_the_others_keep_what_they_had() {
        assert_eq!(Config::fresh(Speech::default()).hover, Hover::Zoom);
        // Every version wrote it, whether it was chosen or not.
        assert_eq!(Config::read(r#"{"hover":"drop"}"#).0.hover, Hover::Drop);
    }

    #[test]
    fn an_empty_pin_list_stays_empty() {
        let config = Config { pins: Some(vec![]), ..Default::default() };
        assert_eq!(Config::read(&config.write("")), (config, false));
    }

    #[test]
    fn everything_comes_back_as_saved() {
        let pin = Pin {
            name: "Zalo".into(),
            app_id: None,
            exe: Some("z.exe".into()),
            open: "z.lnk".into(),
            icon: Some("z.ico,0".into()),
        };
        let config =
            Config { pins: Some(vec![pin]), hover: Hover::Off, maximized: Maximized::Behind, ..Config::default() };
        assert_eq!(Config::read(&config.write("not json")), (config, false));
    }
}
