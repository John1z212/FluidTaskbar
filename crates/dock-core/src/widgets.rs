//! The widgets, where each of them is, and what the user set about them.

use serde_json::{Value, json};

use crate::{
    file::{Object, Reader, own, words},
    find::plain,
    speech::told,
};

choices! {
    /// In the order they stand in at first, with what they are for.
    Widget: (&'static str, &'static str) {
        Music "music" "Nhạc đang phát" "Music" ("Bìa, tên bài và nút điều khiển", "Cover, song title and controls"),
        System "system" "Tình trạng máy" "System" ("CPU, RAM, GPU, app ngốn máy và thời gian dùng", "CPU, RAM, GPU, busy apps and screen time"),
        Weather "weather" "Thời tiết" "Weather" ("Nhiệt độ bây giờ và mấy ngày tới", "Temperature now and the next few days"),
        Quick "quick" "Cài đặt nhanh" "Quick settings" ("Mạng, loa, mic, pin, đèn đêm, chụp ảnh, lấy màu", "Network, sound, mic, battery, night light, screenshot, colors"),
        Net "net" "Tốc độ mạng" "Net speed" ("Đang tải xuống và tải lên bao nhiêu", "How fast you download and upload"),
        Disks "disks" "Ổ đĩa" "Drives" ("Mỗi ổ còn trống bao nhiêu", "Free space on each drive"),
        Language "language" "Ngôn ngữ gõ" "Keyboard language" ("Đang gõ bằng bàn phím nào, bấm để đổi", "The keyboard you are typing with. Click to switch"),
        Bin "bin" "Thùng rác" "Recycle Bin" ("Mở hoặc dọn thùng rác", "Open or empty the Recycle Bin"),
        Desktop "desktop" "Desktop" "Desktop" ("Ẩn hoặc hiện lại mọi cửa sổ", "Hide or show all windows"),
        Timer "timer" "Hẹn giờ" "Timer" ("Đếm ngược rồi báo", "Counts down, then tells you"),
        Pomodoro "pomodoro" "Pomodoro" "Pomodoro" ("25 phút tập trung, 5 phút nghỉ", "25 minutes of focus, 5 minutes of rest"),
        Tasks "tasks" "Việc cần làm" "To-do" ("Danh sách việc, xong thì gạch", "A list of tasks to check off"),
        Notes "notes" "Ghi chú" "Notes" ("Mẩu chữ ngắn, bấm để chép", "Short notes, click one to copy it"),
        Files "files" "File tạm" "File shelf" ("Kéo file vào để đó, kéo ra khi cần", "Drop files here, drag them out when you need them"),
        Power "power" "Nguồn" "Power" ("Khóa, ngủ, tắt máy ngay hoặc hẹn giờ", "Lock, sleep or shut down, now or later"),
        Title "title" "Tên cửa sổ" "Window title" ("Cửa sổ đang dùng, bấm để xem mọi cửa sổ", "The window in use. Click to see all windows"),
        Stopwatch "stopwatch" "Bấm giờ" "Stopwatch" ("Đếm lên, ghi từng vòng", "Counts up and keeps laps"),
        Calc "calc" "Máy tính" "Calculator" ("Gõ phép tính, có kết quả ngay", "Type a sum, see the answer at once"),
        Days "days" "Đếm ngày" "Countdown" ("Còn bao nhiêu ngày nữa tới một ngày", "How many days until a date"),
        Reminders "reminders" "Nhắc việc" "Reminders" ("Tới giờ thì kêu và hiện lên", "Rings and pops up when it is time"),
        Clips "clips" "Lịch sử chép" "Clipboard" ("Chữ vừa chép, bấm để chép lại", "Text you copied, click to copy it again"),
        Recent "recent" "File gần đây" "Recent files" ("File vừa mở, bấm để mở lại", "Files you opened lately, click to open again"),
        InUse "in_use" "Camera và mic" "Camera, mic" ("App nào đang dùng camera hay mic", "Which app is using the camera or mic"),
        Devices "devices" "Thiết bị USB" "USB devices" ("Báo khi cắm hay rút USB", "Tells you when a USB device is plugged in or removed"),
        Cities "cities" "Giờ các nơi" "World clock" ("Ở thành phố khác đang là mấy giờ", "What time it is in other cities"),
        Lyrics "lyrics" "Lời bài hát" "Lyrics" ("Câu đang hát của bài đang phát", "The line being sung right now"),
        Waves "waves" "Sóng nhạc" "Music waves" ("Các cột nhảy theo tiếng máy đang phát", "Bars that move with the sound"),
        Rates "rates" "Tỷ giá" "Exchange rates" ("Một đô la, euro, yên bằng bao nhiêu đồng", "What a dollar, euro or yen is worth in Vietnamese dong"),
        Coins "coins" "Tiền số" "Crypto" ("Giá Bitcoin, Ethereum và vài đồng khác", "Prices of Bitcoin, Ethereum and a few others"),
        Claude "claude" "Claude Code" "Claude Code" ("Hôm nay đã dùng bao nhiêu token", "How many tokens you used today"),
    }
}

choices! {
    Place {
        Dock "dock" "Trên dock" "On the dock",
        /// Behind one button of the dock.
        Drawer "drawer" "Trong kho" "In Widgets",
        Off "off" "Tắt" "Off",
    }
}

choices! {
    /// Something about a widget or the clock that is on or off, and what is usual.
    Detail: bool {
        Processor "cpu" "CPU" "CPU" true,
        Memory "ram" "RAM" "RAM" true,
        Graphics "gpu" "GPU" "GPU" true,
        Fahrenheit "fahrenheit" "Độ F" "°F" false,
        TwelveHours "twelve_hours" "Đồng hồ 12 giờ" "12-hour clock" false,
        Seconds "seconds" "Hiện giây" "Show seconds" false,
        Lunar "lunar" "Hiện ngày âm lịch" "Show the lunar date" true,
    }
}

impl Widget {
    /// Where it is until the user says otherwise.
    fn usual(self) -> Place {
        match self {
            _ if self.is_extra() || self.only_calls() => Place::Off,
            // It shows itself only to those who have more than one keyboard.
            Self::Language => Place::Dock,
            _ if self.is_small() => Place::Drawer,
            _ => Place::Dock,
        }
    }

    /// Whether it is there only for those who ask for it.
    pub fn is_extra(self) -> bool {
        self as usize > Self::Files as usize
    }

    /// Whether it is nowhere to be chosen, and comes to the bar by itself when its time is up: the
    /// calendar keeps the reminders, and the power button of Start has the timer.
    pub fn only_calls(self) -> bool {
        matches!(self, Self::Power | Self::Reminders)
    }

    /// Whether its name or what it is for has all the words that were typed.
    pub fn fits(self, typed: &str) -> bool {
        let all = plain(&format!("{} {}", self.name(), told(*self.data())));
        let has = |word: &str| all.match_indices(word).any(|(at, _)| at == 0 || all[..at].ends_with([' ', ',', '.']));
        plain(typed).split_whitespace().all(has)
    }

    /// Whether a sign and a few letters are all there is to show.
    pub fn is_small(self) -> bool {
        !matches!(self, Self::Music | Self::System | Self::Weather | Self::Quick | Self::Waves)
    }
}

/// A place on earth whose weather is shown.
#[derive(Clone, Debug, PartialEq)]
pub struct City {
    pub name: String,
    pub latitude: f64,
    pub longitude: f64,
}

impl City {
    pub fn read(value: &Value) -> Option<Self> {
        let within = |key: &str, most: f64| value.get(key)?.as_f64().filter(|v| v.abs() <= most);
        let name = words(value.get("name")?)?;
        Some(Self { name, latitude: within("latitude", 90.0)?, longitude: within("longitude", 180.0)? })
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Widgets {
    /// Every widget once, in the order they stand in.
    list: Vec<(Widget, Place)>,
    details: [bool; Detail::ALL.len()],
    /// `None` until the user chose one: then nothing is asked for on the net.
    pub city: Option<City>,
    /// The programs whose small icons always stand on the bar.
    pub tray: Vec<String>,
    /// Those whose small icons the user does not want to see in the tray.
    pub hidden: Vec<String>,
    /// When the tokens of Claude for a week once came back, in seconds since 1970, as the user
    /// said.
    pub week: Option<i64>,
}

impl Default for Widgets {
    fn default() -> Self {
        Self::read(&Reader::default(), &Object::new())
    }
}

impl Widgets {
    pub fn list(&self) -> &[(Widget, Place)] {
        &self.list
    }

    pub fn at(&self, place: Place) -> impl Iterator<Item = Widget> + '_ {
        self.list.iter().filter(move |(_, at)| *at == place).map(|(widget, _)| *widget)
    }

    /// Every widget is in the list once, always.
    fn index(&self, widget: Widget) -> usize {
        self.list.iter().position(|(known, _)| *known == widget).unwrap_or(0)
    }

    pub fn place(&self, widget: Widget) -> Place {
        self.list[self.index(widget)].1
    }

    pub fn put(&mut self, widget: Widget, place: Place) {
        let at = self.index(widget);
        self.list[at].1 = place;
    }

    pub fn shows(&self, detail: Detail) -> bool {
        self.details[detail as usize]
    }

    pub fn flip(&mut self, detail: Detail) {
        self.details[detail as usize] ^= true;
    }

    pub fn read(from: &Reader, all: &Object) -> Self {
        let mut list: Vec<(Widget, Place)> = Vec::new();
        for entry in from.get(all, "widgets", Value::as_array).into_iter().flatten() {
            // One of a newer version may be missing here.
            let Some(widget) = entry.get("name").and_then(Widget::read) else { continue };
            let place = entry.get("place").and_then(Place::read);
            from.broken.set(from.broken.get() || place.is_none());
            if list.iter().all(|(known, _)| *known != widget) {
                let place = place.filter(|_| !widget.only_calls());
                list.push((widget, place.unwrap_or(widget.usual())));
            }
        }
        // And this file may be from before there was one.
        for (at, widget) in Widget::ALL.iter().enumerate() {
            if list.iter().all(|(known, _)| known != widget) {
                list.insert(at.min(list.len()), (*widget, widget.usual()));
            }
        }
        let none = Object::new();
        let own = from.get(all, "details", Value::as_object).unwrap_or(&none);
        let details = std::array::from_fn(|n| {
            let detail = Detail::ALL[n];
            from.get(own, detail.key(), Value::as_bool).unwrap_or(*detail.data())
        });
        let programs = |key| from.get(all, key, Value::as_array).into_iter().flatten().filter_map(words).collect();
        let (tray, hidden) = (programs("tray"), programs("tray_hidden"));
        Self {
            list,
            details,
            city: from.get(all, "city", City::read),
            tray,
            hidden,
            week: from.get(all, "claude_week", Value::as_i64),
        }
    }

    pub fn write(&self, all: &mut Object) {
        let entry = |(widget, place): &(Widget, Place)| json!({ "name": widget.key(), "place": place.key() });
        all.insert("widgets".into(), self.list.iter().map(entry).collect());
        *own(all, "details") = Detail::ALL.iter().map(|d| (d.key().into(), json!(self.shows(*d)))).collect();
        all.insert("tray".into(), json!(self.tray));
        all.insert("tray_hidden".into(), json!(self.hidden));
        ["city", "claude_week"].iter().for_each(|key| drop(all.remove(*key)));
        self.week.iter().for_each(|week| drop(all.insert("claude_week".into(), json!(week))));
        if let Some(City { name, latitude, longitude }) = &self.city {
            all.insert("city".into(), json!({ "name": name, "latitude": latitude, "longitude": longitude }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Widgets, bool) {
        let from = Reader::default();
        let read = Widgets::read(&from, &from.all(text));
        (read, from.broken.get())
    }

    #[test]
    fn everything_comes_back_as_saved() {
        let mut widgets = Widgets::default();
        widgets.put(Widget::System, Place::Drawer);
        widgets.put(Widget::Weather, Place::Off);
        (widgets.tray, widgets.week) = (vec!["zalo.exe".into()], Some(1_798_545_600));
        widgets.hidden = vec!["steam.exe".into()];
        widgets.flip(Detail::Graphics);
        widgets.flip(Detail::Seconds);
        widgets.city = Some(City { name: "Đà Nẵng".into(), latitude: 16.07, longitude: 108.22 });
        let mut all = Object::new();
        widgets.write(&mut all);
        assert_eq!(read(&Value::Object(all).to_string()), (widgets.clone(), false));
        assert_eq!(widgets.at(Place::Dock).collect::<Vec<_>>(), [Widget::Music, Widget::Quick, Widget::Language]);
    }

    #[test]
    fn a_city_that_was_taken_back_is_gone_from_the_file() {
        let mut all = Object::new();
        all.insert("city".into(), json!({ "name": "Paris", "latitude": 48.9, "longitude": 2.3 }));
        Widgets::default().write(&mut all);
        assert!(!all.contains_key("city"));
    }

    #[test]
    fn what_is_damaged_is_the_usual_and_the_rest_stays() {
        assert_eq!(read(r#"{"widgets":7,"details":[],"city":"Huế"}"#), (Widgets::default(), true));
        let (widgets, broken) = read(
            r#"{"widgets":[{"name":"weather","place":"off"},{"name":"music","place":"moon"},{"name":"weather","place":"dock"}],
                "details":{"seconds":true,"cpu":3},"city":{"name":"X","latitude":200,"longitude":0}}"#,
        );
        assert!(broken && widgets.city.is_none());
        assert_eq!((widgets.place(Widget::Weather), widgets.place(Widget::Music)), (Place::Off, Place::Dock));
        assert!(widgets.shows(Detail::Seconds) && widgets.shows(Detail::Processor));
    }

    #[test]
    fn what_is_new_waits_in_the_drawer() {
        let (widgets, broken) = read(
            r#"{"widgets":[{"name":"quick","place":"dock"},{"name":"music","place":"off"},{"name":"system","place":"dock"},{"name":"weather","place":"dock"}]}"#,
        );
        assert!(!broken);
        assert_eq!(widgets.at(Place::Drawer).count(), 9);
        // But for the many that not everybody needs.
        assert_eq!(widgets.at(Place::Off).filter(|widget| widget.is_extra()).count(), Widget::ALL.len() - 14);
        assert!(Widgets::default().at(Place::Off).all(Widget::is_extra));
        assert!(widgets.at(Place::Drawer).all(Widget::is_small));
        // The order the user made stays.
        assert_eq!(
            widgets.at(Place::Dock).collect::<Vec<_>>(),
            [Widget::Quick, Widget::System, Widget::Weather, Widget::Language]
        );
    }

    #[test]
    fn what_became_part_of_another_one_is_left_out_of_an_older_file() {
        let old = "sound mic theme awake power shot reminders busy heat usage colour";
        let entries = old.split(' ').map(|name| format!(r#"{{"name":"{name}","place":"dock"}},"#));
        let (widgets, broken) =
            read(&format!(r#"{{"widgets":[{}{{"name":"net","place":"dock"}}]}}"#, entries.collect::<String>()));
        assert!(!broken);
        assert_eq!(
            widgets.at(Place::Dock).collect::<Vec<_>>(),
            [Widget::Music, Widget::System, Widget::Weather, Widget::Quick, Widget::Language, Widget::Net]
        );
        assert!(Widget::ALL.iter().filter(|w| w.only_calls()).all(|w| widgets.place(*w) == Place::Off));
    }

    #[test]
    fn widgets_are_found_with_or_without_accents() {
        let found = |typed: &str| {
            let all = Widget::ALL.iter().copied();
            all.filter(|widget| widget.fits(typed)).collect::<Vec<_>>()
        };
        assert!(found("may").contains(&Widget::Calc) && found("máy").contains(&Widget::System));
        assert_eq!(found("dem ngay"), [Widget::Days]);
        assert_eq!(found("pin"), [Widget::Quick]);
        assert!(found("xyz").is_empty());
    }

    #[test]
    fn a_file_of_another_version_works() {
        // One this version does not know, and all but one missing.
        let (widgets, broken) =
            read(r#"{"widgets":[{"name":"teapot","place":"dock"},{"name":"quick","place":"drawer"}]}"#);
        assert!(!broken);
        let mut known: Vec<_> = widgets.list().iter().map(|(widget, _)| widget.name()).collect();
        assert_eq!((known.len(), widgets.place(Widget::Quick)), (Widget::ALL.len(), Place::Drawer));
        known.sort();
        known.dedup();
        assert_eq!(known.len(), Widget::ALL.len());
    }
}
