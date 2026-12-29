//! What can be set about the look and the ways of the dock, how far, and how it is kept.

use std::{
    ops::{Index, IndexMut},
    sync::Arc,
};

use serde_json::{Value, json};

use crate::{
    file::{Object, Reader, own},
    geometry::MARGIN,
    mix::Colour,
};

choices! {
    /// The colour of the glass.
    Tint: [f32; 3] {
        Jade "jade" "Ngọc" "Jade" [0.03, 0.075, 0.075],
        Coal "coal" "Than" "Charcoal" [0.05, 0.05, 0.055],
        Night "night" "Đêm" "Night" [0.03, 0.05, 0.125],
        Plum "plum" "Mận" "Plum" [0.085, 0.04, 0.105],
        Wine "wine" "Rượu vang" "Wine" [0.12, 0.035, 0.05],
        Forest "forest" "Rừng" "Forest" [0.03, 0.09, 0.045],
    }
}

choices! {
    /// The colour of what is in use.
    Accent: [f32; 4] {
        Mint "mint" "Bạc hà" "Mint" [0.482, 0.890, 0.706, 1.0],
        Sky "sky" "Trời" "Sky" [0.455, 0.765, 1.0, 1.0],
        Violet "violet" "Tím" "Purple" [0.735, 0.630, 1.0, 1.0],
        Pink "pink" "Hồng" "Pink" [1.0, 0.570, 0.730, 1.0],
        Amber "amber" "Hổ phách" "Amber" [1.0, 0.775, 0.420, 1.0],
        White "white" "Trắng" "White" [0.957, 0.973, 0.969, 1.0],
    }
}

choices! {
    /// The fonts that are offered first, each with what Windows calls it. They come with Windows,
    /// have every letter of Vietnamese, and the places on the dock were made for them.
    Usual: &'static str {
        Variable "variable" "Segoe Variable" "Segoe Variable" "Segoe UI Variable Text",
        Segoe "segoe" "Segoe" "Segoe" "Segoe UI",
        Calibri "calibri" "Calibri" "Calibri" "Calibri",
        Sitka "sitka" "Sitka" "Sitka" "Sitka Text",
        Cascadia "cascadia" "Cascadia" "Cascadia" "Cascadia Code",
    }
}

/// No family of fonts has a longer name.
const LONGEST: usize = 128;

/// What the dock is written in: any family of fonts, by what Windows calls it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Font(Arc<str>);

impl Font {
    /// `None` if no family can be called so.
    pub fn new(family: &str) -> Option<Self> {
        let family = family.trim();
        let fine = !family.is_empty() && family.chars().count() <= LONGEST && !family.contains(char::is_control);
        fine.then(|| Self(family.into()))
    }

    pub fn family(&self) -> &str {
        &self.0
    }

    /// Whether it is this one: Windows does not tell large letters from small ones here.
    pub fn is(&self, other: &Self) -> bool {
        self.0.to_lowercase() == other.0.to_lowercase()
    }

    /// Which of the usual ones it is.
    pub fn usual(&self) -> Option<Usual> {
        Usual::ALL.iter().copied().find(|usual| self.is(&Self::from(*usual)))
    }

    /// The usual ones go by the short names they always had in the file.
    fn read(value: &Value) -> Option<Self> {
        Usual::read(value).map(Self::from).or_else(|| Self::new(value.as_str()?))
    }

    fn key(&self) -> &str {
        self.usual().map_or(&*self.0, |usual| usual.key())
    }
}

impl From<Usual> for Font {
    fn from(usual: Usual) -> Self {
        Self((*usual.data()).into())
    }
}

impl Default for Font {
    fn default() -> Self {
        Usual::default().into()
    }
}

choices! {
    /// What shows under the icon of an app that is open.
    Marks {
        Line "line" "Vạch" "Line",
        Dot "dot" "Chấm" "Dot",
        Off "off" "Không" "None",
    }
}

choices! {
    /// What is behind the glass.
    Behind {
        /// The screen as it is.
        Live "live" "Màn hình thật" "Real screen",
        /// The screen, but the wallpaper while the computer runs on its battery.
        Saving "saving" "Hình nền khi dùng pin" "Wallpaper on battery",
        Wallpaper "wallpaper" "Hình nền" "Wallpaper",
    }
}

choices! {
    /// Everything that is a number: least, most, the step between, and what is usual.
    Slider: [f32; 4] {
        /// How frosted the glass is.
        Frost "frost" "Độ mờ" "Blur" [0.0, 1.0, 0.01, 0.22],
        /// How much of its own colour covers what is behind.
        Depth "depth" "Độ đậm" "Darkness" [0.2, 0.9, 0.01, 0.5],
        /// How far the edge bends what is behind.
        Bend "bend" "Độ bẻ cong" "Bending" [0.0, 2.0, 0.05, 1.0],
        /// How bright the rim is.
        Rim "rim" "Viền sáng" "Bright edge" [0.0, 2.0, 0.05, 1.0],
        Shadow "shadow" "Bóng đổ" "Shadow" [0.0, 2.0, 0.05, 1.0],
        /// How much the colour of the glass covers all of it.
        Stain "stain" "Phủ màu cả dock" "Color the whole dock" [0.0, 1.0, 0.05, 0.0],
        /// Of the corners, at 96 dpi like all that are lengths.
        Radius "radius" "Bo góc" "Rounded corners" [4.0, 30.0, 1.0, 18.0],
        /// 1 is the size Windows is set to.
        Size "size" "Cỡ dock" "Dock size" [0.8, 1.4, 0.05, 1.0],
        /// Between the dock and the edge of the screen.
        Edge "edge" "Cách mép dưới" "Gap at the bottom" [0.0, 32.0, 1.0, MARGIN],
        /// The side of an icon, and how much room it has.
        Icon "icon" "Cỡ icon" "Icon size" [22.0, 36.0, 1.0, 30.0],
        Room "room" "Khoảng cách" "Spacing" [40.0, 64.0, 1.0, 48.0],
        /// How fast everything moves.
        Speed "speed" "Tốc độ" "Speed" [0.5, 2.0, 0.05, 1.0],
        /// How fast the panels open and change, besides that.
        Panels "panels" "Tốc độ mở bảng" "Panel speed" [0.5, 3.0, 0.05, 1.0],
        /// How fast Alt+Tab and Win+Tab are, besides that.
        Switch "switch" "Tốc độ chuyển" "Switching speed" [0.5, 3.0, 0.05, 1.0],
        Bounce "bounce" "Độ nảy" "Bounce" [0.0, 2.0, 0.05, 1.0],
    }
}

/// The first of the sliders are about the look of the glass.
const LOOKS: usize = 7;

choices! {
    /// Everything that is on or off, and what is usual.
    Toggle: bool {
        /// Whether the dock is as wide as the screen.
        Wide "wide" "Dài hết màn hình" "Full width" false,
        /// Whether there is no glass between the zones of a wide one.
        Split "split" "Ba khối" "Three parts" false,
        HideFull "hide_full" "Ẩn khi có app toàn màn hình" "Hide when an app is full screen" true,
        Names "names" "Hiện tên app khi rê chuột" "Show app names on hover" true,
        Badges "badges" "Hiện số thông báo trên icon" "Show notification counts on icons" true,
        /// Whether the mark of an app that wants to be looked at has a colour of its own.
        Calls "calls" "Báo khi app cần chú ý" "Alert me when an app needs attention" true,
        Previews "previews" "Rê chuột vào app thì hiện các cửa sổ" "Show an app's windows on hover" true,
        /// Whether a window shows on the screen while the pointer rests on its picture.
        Peek "peek" "Rê vào ảnh nhỏ thì nhìn thử cửa sổ" "Preview a window when I point at its thumbnail" true,
        /// Whether every window has a place of its own, with its title.
        Titles "titles" "Tên cửa sổ cạnh icon, không gộp" "Window titles next to icons, not grouped" false,
        /// Whether windows on the other virtual desktops are there, too.
        Desktops "desktops" "Hiện app của mọi màn hình ảo" "Show apps from all virtual desktops" false,
        /// Whether the dock shows the notifications in place of Windows.
        Banners "banners" "Thông báo mới hiện trên dock" "Show new notifications on the dock" true,
        /// Whether the dock asks once a day whether there is a newer version, and tells of it.
        Updates "updates" "Báo khi có bản mới" "Tell me about new versions" true,
        /// Whether Everything looks only where the user keeps their own files.
        Home "home" "Chỉ tìm trong thư mục của tôi" "Search only in my folders" false,
        /// Whether files are looked for with Everything, if it runs.
        Everything "everything" "Tìm file bằng Everything" "Find files with Everything" true,
        /// Whether the glass has the colour of the cover of what plays.
        Cover "cover" "Tô màu kính theo ảnh bìa đang phát" "Color the glass from the playing cover" false,
        /// Whether nothing moves, even if Windows allows it.
        Calm "calm" "Giảm chuyển động" "Less motion" false,
    }
}

choices! {
    /// A look that comes with the dock.
    Preset: Skin {
        Liquid "liquid" "Kính lỏng" "Liquid glass" Skin::of([0.22, 0.5, 1.0, 1.0, 1.0, 0.0, 18.0], Tint::Jade, Accent::Mint),
        Clear "clear" "Trong vắt" "Crystal clear" Skin::of([0.03, 0.32, 1.4, 1.35, 0.8, 0.0, 18.0], Tint::Jade, Accent::Mint),
        Frosted "frosted" "Sương mờ" "Frosted" Skin::of([0.85, 0.52, 0.8, 0.7, 1.0, 0.0, 22.0], Tint::Jade, Accent::Mint),
        Deep "deep" "Đêm sâu" "Deep night" Skin::of([0.4, 0.82, 1.0, 0.6, 1.3, 0.0, 18.0], Tint::Coal, Accent::White),
        Aurora "aurora" "Cực quang" "Aurora" Skin::of([0.5, 0.46, 1.0, 1.25, 1.0, 0.0, 18.0], Tint::Plum, Accent::Violet),
    }
}

/// A colour that comes with the dock, or one the user has mixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Paint<T> {
    Known(T),
    Own(Colour),
}

/// The strength of a colour that was chosen while the glass had none.
const CHOSEN: f32 = 0.6;
/// The brightest glass there can be. The letters on it are white.
const BRIGHTEST: f32 = 0.6;
/// The darkest letters there can be, or nobody could read the settings to change them back.
const DARKEST: f32 = 0.45;

impl Paint<Tint> {
    /// What colours the glass. Most of what can be mixed is dark: there the eye tells the most
    /// colours apart, and letters can be read.
    pub fn glass(self) -> [f32; 3] {
        match self {
            Self::Known(tint) => *tint.data(),
            Self::Own(colour) => {
                let parts = colour.parts();
                let bright = parts.into_iter().fold(0.0, f32::max);
                parts.map(|part| part * bright * BRIGHTEST)
            }
        }
    }

    /// What colours all of the glass, once it is to be seen as a colour and not as dark glass.
    pub fn dye(self) -> [f32; 3] {
        match self {
            Self::Known(tint) => {
                let bright = tint.data().iter().copied().fold(1e-3, f32::max);
                tint.data().map(|part| part / bright * 0.8)
            }
            Self::Own(colour) => colour.parts(),
        }
    }

    /// The colour as it is mixed, which is brighter than the glass gets.
    pub fn mixed(self) -> [f32; 3] {
        match self {
            Self::Known(tint) => {
                let bright = tint.data().iter().copied().fold(1e-3, f32::max);
                tint.data().map(|part| part / (bright * BRIGHTEST).sqrt())
            }
            Self::Own(colour) => colour.parts(),
        }
    }
}

impl Paint<Accent> {
    pub fn mixed(self) -> [f32; 3] {
        match self {
            Self::Known(accent) => {
                let [r, g, b, _] = *accent.data();
                [r, g, b]
            }
            Self::Own(colour) => colour.parts(),
        }
    }

    pub fn rgba(self) -> [f32; 4] {
        let [r, g, b] = self.mixed();
        [r, g, b, 1.0]
    }

    /// As the colour of letters: what is too dark for them is mixed with white.
    pub fn ink(self) -> [f32; 3] {
        let [r, g, b] = self.mixed();
        let bright = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        let white = ((DARKEST - bright) / (1.0 - bright)).max(0.0);
        if white == 0.0 { [r, g, b] } else { [r, g, b].map(|part| part + (1.0 - part) * white) }
    }
}

impl Default for Paint<Accent> {
    fn default() -> Self {
        Self::Known(Accent::default())
    }
}

/// The look of the glass. Its numbers go by their slider.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Skin {
    numbers: [f32; LOOKS],
    pub tint: Paint<Tint>,
    pub accent: Paint<Accent>,
    /// The colour of letters and signs.
    pub ink: Paint<Accent>,
}

/// `options[Slider::Size]` and `options[Toggle::Wide]` are what is set.
#[derive(Clone, Debug, PartialEq)]
pub struct Options {
    pub skin: Skin,
    /// The look the user has kept.
    pub mine: Option<Skin>,
    numbers: [f32; Slider::ALL.len() - LOOKS],
    toggles: [bool; Toggle::ALL.len()],
    pub font: Font,
    pub marks: Marks,
    pub behind: Behind,
}

impl Slider {
    fn fitted(self, value: f32) -> f32 {
        let [least, most, step, _] = *self.data();
        let steps = ((value.clamp(least, most) - least) / step).round();
        // Through hundredths, so that the same step is always the same number.
        ((least + steps * step) * 100.0).round() / 100.0
    }

    /// The value so far along its way, from 0 to 1.
    pub fn at(self, along: f32) -> f32 {
        let [least, most, ..] = *self.data();
        self.fitted(least + (most - least) * along)
    }

    fn read_from(self, from: &Reader, own: &Object) -> f32 {
        let [least, most, _, usual] = *self.data();
        let within = |v: &f32| (least - 1e-4..=most + 1e-4).contains(v);
        let read = |value: &Value| value.as_f64().map(|v| v as f32).filter(within).map(|v| self.fitted(v));
        from.get(own, self.key(), read).unwrap_or(usual)
    }

    /// Without the noise of a short number made long.
    fn write_to(self, own: &mut Object, value: f32) {
        own.insert(self.key().into(), json!((f64::from(value) * 100.0).round() / 100.0));
    }
}

impl Skin {
    /// Chooses the colour of the glass. Whoever does that wants to see it on the whole dock.
    pub fn paint(&mut self, tint: Paint<Tint>) {
        let place = &mut self.numbers[Slider::Stain as usize];
        if tint != self.tint && *place == 0.0 {
            *place = CHOSEN;
        }
        self.tint = tint;
    }

    const fn of(numbers: [f32; LOOKS], tint: Tint, accent: Accent) -> Self {
        Self { numbers, tint: Paint::Known(tint), accent: Paint::Known(accent), ink: Paint::Known(Accent::White) }
    }

    fn read(from: &Reader, own: &Object) -> Self {
        Self {
            numbers: std::array::from_fn(|n| Slider::ALL[n].read_from(from, own)),
            tint: paint(from, own, "tint", Tint::read, Tint::default()),
            accent: paint(from, own, "accent", Accent::read, Accent::default()),
            ink: paint(from, own, "ink", Accent::read, Accent::White),
        }
    }

    fn write(&self, own: &mut Object) {
        Slider::ALL.iter().zip(self.numbers).for_each(|(slider, value)| slider.write_to(own, value));
        own.insert("tint".into(), write_paint(self.tint, Tint::key));
        own.insert("accent".into(), write_paint(self.accent, Accent::key));
        own.insert("ink".into(), write_paint(self.ink, Accent::key));
    }
}

fn paint<T>(from: &Reader, own: &Object, key: &str, known: fn(&Value) -> Option<T>, usual: T) -> Paint<T> {
    let read = |value: &Value| known(value).map(Paint::Known).or_else(|| Colour::read(value).map(Paint::Own));
    from.get(own, key, read).unwrap_or(Paint::Known(usual))
}

fn write_paint<T>(paint: Paint<T>, key: fn(T) -> &'static str) -> Value {
    match paint {
        Paint::Known(known) => json!(key(known)),
        Paint::Own(colour) => colour.write(),
    }
}

impl Default for Skin {
    fn default() -> Self {
        *Preset::Liquid.data()
    }
}

impl Index<Slider> for Skin {
    type Output = f32;

    fn index(&self, slider: Slider) -> &f32 {
        &self.numbers[slider as usize]
    }
}

impl Index<Slider> for Options {
    type Output = f32;

    fn index(&self, slider: Slider) -> &f32 {
        let n = slider as usize;
        if n < LOOKS { &self.skin.numbers[n] } else { &self.numbers[n - LOOKS] }
    }
}

impl Index<Toggle> for Options {
    type Output = bool;

    fn index(&self, toggle: Toggle) -> &bool {
        &self.toggles[toggle as usize]
    }
}

impl IndexMut<Toggle> for Options {
    fn index_mut(&mut self, toggle: Toggle) -> &mut bool {
        &mut self.toggles[toggle as usize]
    }
}

impl Default for Options {
    fn default() -> Self {
        Self::read(&Reader::default(), &Object::new())
    }
}

impl Options {
    /// Sets it to the step nearest to `value`. Returns whether that changed it.
    pub fn set(&mut self, slider: Slider, value: f32) -> bool {
        let (n, new) = (slider as usize, slider.fitted(value));
        let place = if n < LOOKS { &mut self.skin.numbers[n] } else { &mut self.numbers[n - LOOKS] };
        std::mem::replace(place, new) != new
    }

    /// How far along its way it is, from 0 to 1.
    pub fn along(&self, slider: Slider) -> f32 {
        let [least, most, ..] = *slider.data();
        (self[slider] - least) / (most - least)
    }

    /// The value as the user reads it: lengths as they are, all others in percent.
    pub fn says(&self, slider: Slider) -> String {
        let (value, step) = (self[slider], slider.data()[2]);
        if step == 1.0 { format!("{value:.0}") } else { format!("{:.0}%", value * 100.0) }
    }

    /// How far the bar stands above the edge of the screen, and how far it at least keeps
    /// from its sides, at 96 dpi.
    pub fn stand(&self) -> (f32, f32) {
        (self[Slider::Edge], if self[Toggle::Wide] { self[Slider::Edge] } else { MARGIN })
    }

    /// The look in use, if it is one that comes with the dock.
    pub fn preset(&self) -> Option<Preset> {
        Preset::ALL.iter().copied().find(|preset| *preset.data() == self.skin)
    }

    /// How much the springs are held back, as a share of the usual.
    pub fn damping(&self) -> f32 {
        let bounce = self[Slider::Bounce];
        if bounce < 1.0 { 1.8f32.powf(1.0 - bounce) } else { 0.5f32.powf(bounce - 1.0) }
    }

    /// Every value that is damaged is the usual one.
    pub fn read(from: &Reader, all: &Object) -> Self {
        let none = Object::new();
        let part = |key| from.get(all, key, Value::as_object);
        let own = part("options").unwrap_or(&none);
        Self {
            skin: Skin::read(from, part("look").unwrap_or(&none)),
            mine: part("my_look").map(|own| Skin::read(from, own)),
            numbers: std::array::from_fn(|n| Slider::ALL[LOOKS + n].read_from(from, own)),
            toggles: std::array::from_fn(|n| {
                let toggle = Toggle::ALL[n];
                from.get(own, toggle.key(), Value::as_bool).unwrap_or(*toggle.data())
            }),
            font: from.get(own, "font", Font::read).unwrap_or_default(),
            marks: from.get(own, "marks", Marks::read).unwrap_or_default(),
            behind: from.get(own, "behind", Behind::read).unwrap_or_default(),
        }
    }

    /// Puts everything into the file's own object. What is not known there stays.
    pub fn write(&self, all: &mut Object) {
        let file = own(all, "options");
        Slider::ALL[LOOKS..].iter().for_each(|slider| slider.write_to(file, self[*slider]));
        for toggle in Toggle::ALL {
            file.insert(toggle.key().into(), json!(self[*toggle]));
        }
        let names = [("font", self.font.key()), ("marks", self.marks.key()), ("behind", self.behind.key())];
        names.iter().for_each(|(key, name)| drop(file.insert((*key).into(), json!(name))));
        self.skin.write(own(all, "look"));
        if let Some(mine) = &self.mine {
            mine.write(own(all, "my_look"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> (Options, bool) {
        let from = Reader::default();
        let read = Options::read(&from, &from.all(text));
        (read, from.broken.get())
    }

    fn written(options: &Options, before: &str) -> String {
        let Ok(Value::Object(mut all)) = serde_json::from_str(before) else { panic!("{before}") };
        options.write(&mut all);
        Value::Object(all).to_string()
    }

    #[test]
    fn a_file_without_them_is_the_dock_as_it_was() {
        assert_eq!(read(r#"{"hover":"drop"}"#), (Options::default(), false));
        assert_eq!(Options::default().preset(), Some(Preset::Liquid));
        assert_eq!(Options::default().damping(), 1.0);
    }

    #[test]
    fn a_colour_that_is_chosen_goes_onto_the_whole_dock_and_none_comes_by_itself() {
        let mut skin = Skin::default();
        assert_eq!((skin[Slider::Stain], Options::default()[Toggle::Cover]), (0.0, false));
        assert!(Preset::ALL.iter().all(|preset| preset.data()[Slider::Stain] == 0.0));
        // The one it has already changes nothing.
        skin.paint(Paint::Known(Tint::Jade));
        assert_eq!(skin, Skin::default());
        skin.paint(Paint::Known(Tint::Plum));
        assert_eq!(skin[Slider::Stain], CHOSEN);
        // How strong it is stays as the user has set it.
        let mut options = Options { skin, ..Options::default() };
        options.set(Slider::Stain, 0.2);
        options.skin.paint(Paint::Own(Colour::near([1.0, 0.0, 0.0])));
        assert_eq!((options[Slider::Stain], options.skin.tint.dye()), (0.2, [1.0, 0.0, 0.0]));
    }

    #[test]
    fn everything_comes_back_as_it_was_set() {
        let mut options = Options { mine: Some(*Preset::Aurora.data()), ..Options::default() };
        for (i, slider) in Slider::ALL.iter().copied().enumerate() {
            assert!(options.set(slider, slider.at(0.1 + 0.06 * i as f32)), "{slider:?}");
        }
        Toggle::ALL.iter().copied().for_each(|toggle| options[toggle] ^= true);
        (options.font, options.marks, options.behind) = (Usual::Cascadia.into(), Marks::Dot, Behind::Saving);
        (options.skin.tint, options.skin.accent) = (Paint::Known(Tint::Wine), Paint::Own(Colour([1, 700, 1023])));
        options.skin.ink = Paint::Own(Colour([1023, 512, 3]));
        assert_eq!(read(&written(&options, "{}")), (options, false));
    }

    #[test]
    fn any_font_is_kept_by_its_name_and_the_usual_ones_by_their_short_ones() {
        let kept = |text: &str| read(&format!(r#"{{"options":{{"font":{text},"size":1.2}}}}"#));
        let family = |text: &str| kept(text).0.font.family().to_string();
        assert_eq!((family("\"sitka\""), family("\" Comic Sans MS \"")), ("Sitka Text".into(), "Comic Sans MS".into()));
        for (family, key) in
            [("Comic Sans MS", "Comic Sans MS"), ("segoe ui", "segoe"), ("ＭＳ ゴシック", "ＭＳ ゴシック")]
        {
            let options = Options { font: Font::new(family).unwrap(), ..Options::default() };
            let text = written(&options, "{}");
            assert_eq!(serde_json::from_str::<Value>(&text).unwrap()["options"]["font"], json!(key));
            assert!(read(&text).0.font.is(&options.font));
        }
        // What cannot be a name takes only itself down.
        let long = format!("\"{}\"", "x".repeat(LONGEST + 1));
        for bad in ["\"\"", "\"  \"", "\"a\\nb\"", "7", "null", "[\"Arial\"]", &long] {
            let (options, broken) = kept(bad);
            assert_eq!((options.font, options.skin == Skin::default(), broken), (Font::default(), true, true), "{bad}");
        }
    }

    #[test]
    fn a_bad_value_takes_only_itself_down() {
        for bad in ["-3", "99", "\"x\"", "null", "[1]", "1e400"] {
            let text =
                format!(r#"{{"options":{{"size":{bad},"edge":20,"wide":7}},"look":{{"frost":{bad},"rim":0.5}}}}"#);
            if serde_json::from_str::<Value>(&text).is_err() {
                continue;
            }
            let (options, broken) = read(&text);
            assert!(broken, "{bad}");
            assert_eq!(
                (options[Slider::Size], options[Slider::Edge], options[Toggle::Wide]),
                (1.0, 20.0, false),
                "{bad}"
            );
            assert_eq!((options.skin[Slider::Frost], options.skin[Slider::Rim]), (0.22, 0.5), "{bad}");
        }
        assert_eq!(read(r#"{"options":5,"look":[],"my_look":"x"}"#), (Options::default(), true));
    }

    #[test]
    fn letters_are_white_until_someone_wants_another_colour_and_never_too_dark() {
        // As written by a version that knew nothing of it.
        let (old, broken) = read(r#"{"look":{"accent":"pink"},"my_look":{"accent":"sky"}}"#);
        let white = Paint::Known(Accent::White);
        assert_eq!((old.skin.ink, old.mine.unwrap().ink, broken), (white, white, false));
        assert!(Accent::ALL.iter().all(|known| Paint::Known(*known).ink() == Paint::Known(*known).mixed()));
        for dark in [[0; 3], [0, 0, 1023], [300, 0, 0]] {
            let [r, g, b] = Paint::<Accent>::Own(Colour(dark)).ink();
            assert!((0.2126 * r + 0.7152 * g + 0.0722 * b - DARKEST).abs() < 1e-3, "{dark:?}");
        }
        let [r, _, b] = Paint::<Accent>::Own(Colour([0, 0, 1023])).ink();
        assert!(b == 1.0 && r < 0.6, "it is still blue");
    }

    #[test]
    fn what_a_later_version_wrote_stays() {
        let text = written(&Options::default(), r#"{"options":{"later":1,"size":1.2},"look":{"glow":2}}"#);
        let all: Value = serde_json::from_str(&text).unwrap();
        assert_eq!((&all["options"]["later"], &all["look"]["glow"]), (&json!(1), &json!(2)));
        assert_eq!(all["options"]["size"], json!(1.0));
        assert_eq!(all["look"]["frost"], json!(0.22));
    }

    #[test]
    fn every_look_can_be_told_from_the_others() {
        for preset in Preset::ALL.iter().copied() {
            let mut options = Options { skin: *preset.data(), ..Options::default() };
            assert_eq!(options.preset(), Some(preset));
            // It also comes back from the file as itself.
            assert_eq!(read(&written(&options, "{}")).0.preset(), Some(preset));
            options.set(Slider::Rim, 0.05);
            assert_eq!(options.preset(), None);
        }
    }

    #[test]
    fn a_slider_goes_in_steps_and_stays_on_its_way() {
        let mut options = Options::default();
        assert!(options.set(Slider::Size, 1.13));
        assert_eq!((options[Slider::Size], options.says(Slider::Size).as_str()), (1.15, "115%"));
        assert!(!options.set(Slider::Size, 1.16));
        assert_eq!((Slider::Edge.at(-3.0), Slider::Edge.at(5.0), Slider::Edge.at(0.5)), (0.0, 32.0, 16.0));
        assert_eq!(options.says(Slider::Icon), "30");
        for slider in Slider::ALL.iter().copied() {
            let [least, most, ..] = *slider.data();
            assert_eq!((slider.at(0.0), slider.at(1.0)), (least, most), "{slider:?}");
            assert!((slider.at(options.along(slider)) - options[slider]).abs() < 1e-4, "{slider:?}");
        }
    }

    #[test]
    fn a_mixed_colour_begins_where_the_known_one_is() {
        for tint in Tint::ALL {
            let known = Paint::Known(*tint);
            let own = Paint::<Tint>::Own(Colour::near(known.mixed()));
            let apart = known.glass().into_iter().zip(own.glass()).map(|(a, b)| (a - b).abs());
            assert!(apart.fold(0.0, f32::max) < 0.5 / 255.0, "{tint:?}");
        }
        // However bright it is mixed, white letters stay readable.
        assert_eq!(Paint::<Tint>::Own(Colour([1023; 3])).glass(), [BRIGHTEST; 3]);
        assert!(read(r#"{"look":{"tint":[1,2]}}"#).1);
    }

    #[test]
    fn more_bounce_holds_back_less() {
        let with = |bounce| {
            let mut options = Options::default();
            options.set(Slider::Bounce, bounce);
            options.damping()
        };
        assert!(with(0.0) > with(0.5) && with(0.5) > 1.0 && with(1.5) < 1.0 && with(2.0) >= 0.5);
    }
}
