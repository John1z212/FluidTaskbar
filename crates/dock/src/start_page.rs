//! How the pages of Start look. Lengths are in units of 1/96 inch.

use dock_core::{
    apps::AppKey,
    clock::hour_text,
    desk::size_text,
    find::{Found, find, settings},
    options::Toggle,
    row::ItemKey,
    says,
    speech::{say, told},
    start::StartApp,
};
use dock_render::Align;
use dock_system::{
    actions::{open, open_as_admin, show_in_folder},
    everything::{Alone, Hit},
    files::{choose_program, show_menu, show_properties, take_files},
    power::Power,
};

use crate::{
    content::Content,
    page::{
        BRASS, DARK, DEEP, FILL, Face, Grip, INK, LINE, Page, Part, PartId, SOFT, Then, Width, block, id, symbol, text,
    },
    start::{Over, View, is_program, key_of, name_of, turn_off},
};

const SIZE: (f32, f32) = (664.0, 520.0);
pub const L: f32 = 20.0;
const R: f32 = SIZE.0 - 20.0;
/// The part that scrolls.
pub const TOP: f32 = 116.0;
pub const BOTTOM: f32 = 444.0;
/// Groups stand in columns of this width, `STEP` apart from row to row.
pub const GROUP: f32 = (R - L + 12.0) / 4.0;
pub const STEP: f32 = 170.0;
const BOX: f32 = 118.0;
pub const COLUMNS: usize = 6;
pub const TILE: (f32, f32) = ((R - L) / COLUMNS as f32, 98.0);
/// An app's icon on its tile.
pub const ICON: f32 = 40.0;
const ROW: f32 = 42.0;
/// The power button.
const POWER: [f32; 4] = [R - 32.0, 469.0, R, 500.0];
/// Where Everything is to be had.
const PAGE: &str = "https://www.voidtools.com/downloads/";
/// The widest text of the field, and of the title.
const TYPED: f32 = 560.0;
const TITLE: f32 = 340.0;

/// The same on every page, so that an icon flies from one to the next.
fn icon_id(app: &AppKey) -> PartId {
    id(("start icon", app))
}

fn around(x: f32, y: f32, side: f32) -> [f32; 4] {
    [x - side / 2.0, y - side / 2.0, x + side / 2.0, y + side / 2.0]
}

fn rows_of(count: usize, columns: usize) -> f32 {
    count.div_ceil(columns) as f32
}

/// Any text as a part of a web address.
fn in_address(text: &str) -> String {
    let plain = |b: u8| b.is_ascii_alphanumeric() || b"-._~".contains(&b);
    text.bytes().map(|b| if plain(b) { char::from(b).to_string() } else { format!("%{b:02X}") }).collect()
}

fn act(sign: char) -> Face {
    symbol(sign, 15.0, INK)
}

/// Opens something of Windows.
fn opens(what: impl Into<String>) -> impl Fn(&mut Content) -> Then {
    let what = what.into();
    move |_| {
        open(&what, |_| {});
        Then::Leave
    }
}

fn goes(view: View) -> impl Fn(&mut Content) -> Then {
    move |content| content.go(view.clone())
}

struct Sheet<'a> {
    content: &'a Content,
    page: Page,
    /// Where the next row goes, from the top of the part that scrolls.
    y: f32,
}

impl Content {
    pub fn start_page(&self, width: Width) -> Page {
        let start = &self.start;
        let page = Page { size: SIZE, ..Page::default() };
        let mut sheet = Sheet { content: self, page, y: 0.0 };
        let page = &mut sheet.page;
        page.put("field", [L, L, R, L + ROW], block(12.0, [1.0, 1.0, 1.0, 0.09]));
        page.put("glass", [L + 14.0, L, L + 34.0, L + ROW], symbol('\u{E721}', 14.0, SOFT));
        let typed = start.field.text();
        let (words, colour) = if typed.is_empty() {
            (say("Tìm app, file, cài đặt", "Search apps, files and settings"), SOFT)
        } else {
            (typed, INK)
        };
        let words = text(words, 14.0, 400, colour, TYPED, Align::Left);
        page.put("typed", [L + 45.0, L, R - 14.0, L + ROW], words);
        if !start.is_renaming() {
            let at = (L + 45.0, L + ROW / 2.0);
            let (colour, on) = self.caret();
            let caret = (colour, on && start.over != Over::Powers);
            start.field.put_caret(page, caret, at, TYPED, (14.0, 400), width);
        }
        sheet.invite(width);
        // What tells of Everything stands in the place of the apps.
        if start.over != Over::Everything {
            sheet.head(width);
            let fixed = sheet.page.parts.len();
            sheet.rows();
            sheet.page.scroll(0, fixed, [L, TOP, R, BOTTOM], sheet.y);
        }
        sheet.foot();
        sheet.page.first.take_if(|_| !start.is_finding());
        match start.over {
            Over::Nothing => {}
            Over::Powers => sheet.powers(width),
            Over::Everything => sheet.about_everything(width),
        }
        sheet.page
    }
}

impl<'a> Sheet<'a> {
    fn known(&self, keys: &[AppKey]) -> Vec<&'a StartApp> {
        keys.iter().filter_map(|key| self.content.start.app(key)).collect()
    }

    fn head(&mut self, width: Width) {
        let (start, page, (t, b)) = (&self.content.start, &mut self.page, (76.0, 108.0));
        let group = |n: usize| self.content.config.start.as_ref()?.groups.get(n);
        let title = match &start.view {
            _ if start.is_finding() => say("Kết quả", "Results"),
            View::Pinned => say("Đã ghim", "Pinned"),
            View::Group(n) => group(*n).map_or("", |group| &group.name),
            View::Rename(_) => start.name.text(),
            View::All => say("Tất cả app", "All apps"),
            View::Recent => say("Gần đây", "Recent"),
            View::Account => &start.user,
            View::App(key) => start.app(key).map_or("", |app| &app.name),
            View::File(file) => &name_of(&file.path),
            View::NameFile(_) => start.name.text(),
        };
        let back = start.is_finding() || start.view != View::Pinned;
        let l = if back { L + 40.0 } else { L };
        if back {
            page.put("back", [L, t + 1.0, L + 30.0, b - 1.0], Face::Area).does(Content::go_back);
            page.put("back sign", [L, t, L + 30.0, b], symbol('\u{E72B}', 13.0, INK));
        }
        page.put(("head", title), [l, t, l + TITLE, b], text(title, 14.0, 600, INK, TITLE, Align::Left));
        if start.is_renaming() {
            start.name.put_caret(page, self.content.caret(), (l, 92.0), TITLE, (14.0, 600), width);
        }
        let mut r = R;
        let mut button = |name: &str, does: fn(&mut Content) -> Then| {
            let l = r - width(name, 13.0, 400).ceil() - 18.0;
            page.put(("button", name), [l, t + 2.0, r, b - 2.0], Face::Area).does(does);
            page.put(("button name", name), [l, t, r, b], text(name, 13.0, 400, SOFT, 200.0, Align::Middle));
            r = l - 4.0;
        };
        match start.view {
            _ if start.is_finding() => {}
            View::Pinned => {
                button(say("Tất cả app", "All apps"), |content| content.go(View::All));
                button(say("Gần đây", "Recent"), |content| content.go(View::Recent));
            }
            View::Group(_) => {
                button(say("Đổi tên", "Rename"), |content| match content.start.view {
                    View::Group(n) => content.go(View::Rename(n)),
                    _ => Then::Stay,
                });
                button(say("Tách nhóm", "Ungroup"), |content| match content.start.view {
                    View::Group(n) => content.ungroup(n),
                    _ => Then::Stay,
                });
            }
            View::Rename(_) | View::NameFile(_) => button(say("Xong", "Done"), Content::finish_name),
            _ => {}
        }
    }

    fn foot(&mut self) {
        let (user, page, (line, t, b)) = (&self.content.start.user, &mut self.page, (456.0, 469.0, 500.0));
        let face = around(L + 16.0, (t + b) / 2.0, 28.0);
        page.put("foot line", [L, line, R, line + 1.0], block(0.0, LINE));
        page.put("user", [L, t - 1.0, L + 250.0, b + 1.0], Face::Area).does(goes(View::Account));
        page.put("face", face, block(14.0, BRASS));
        let letter: String = user.chars().next().unwrap_or(' ').to_uppercase().collect();
        page.put("letter", face, text(letter, 13.0, 600, DARK, 28.0, Align::Middle));
        page.put("who", [L + 40.0, t, L + 244.0, b], text(user, 13.0, 400, INK, 200.0, Align::Left));
        let places = [('\u{E7E8}', ""), ('\u{E713}', "ms-settings:"), ('\u{E896}', "shell:Downloads")];
        for (n, (sign, what)) in places.into_iter().chain([('\u{E8B7}', "shell:UsersFilesFolder")]).enumerate() {
            let r = R - n as f32 * 36.0;
            let button = page.put(("foot", sign), [r - 32.0, t, r, b], Face::Area);
            if n == 0 {
                debug_assert_eq!(button.rect, POWER);
                button.does(|content| content.lay_over(Over::Powers))
            } else {
                button.does(opens(what))
            };
            page.put(("foot sign", sign), [r - 32.0, t, r, b], act(sign));
        }
    }

    /// Under what lies over the page: nothing else acts, and a click beside it only closes it.
    fn beside(&mut self) -> &mut Page {
        self.page.parts.iter_mut().for_each(Part::numb);
        let beside = self.page.put("beside", [0.0, 0.0, SIZE.0, SIZE.1], Face::Area);
        beside.does(|content| content.lay_over(Over::Nothing)).quiet = true;
        &mut self.page
    }

    /// The bed of something that lies over the page and grows out of `from`. It hides what is below
    /// it from the start, which would show through a bed that fades in.
    fn cover(&mut self, name: &str, [l, t, r, b]: [f32; 4], from: [f32; 4]) {
        // As dark as the glass is without light, in its colour.
        let [red, green, blue, a] = self.content.dye.now();
        let bed = |own: f32, dye: f32| own + (dye * 0.42 - own) * a;
        let bed = [bed(0.075, red), bed(0.095, green), bed(0.10, blue), 1.0];
        let page = self.beside();
        page.put((name, "bed"), [l, t, r, b], block(15.0, bed)).grows_from = Some(from);
        page.put((name, "glass"), [l, t, r, b], Face::Drop { radius: 15.0, colour: [1.0, 1.0, 1.0, 0.02] })
            .grows_from = Some(from);
        page.lid = Some(id((name, "glass")));
    }

    /// A button like a drop of glass in the accent that ends at `r`. Returns where it begins.
    fn pill(&mut self, name: &str, words: &str, r: f32, y: f32, width: Width) -> (f32, &mut Part) {
        let l = r - width(words, 13.0, 600).ceil() - 28.0;
        let at = self.page.parts.len();
        let [red, green, blue, _] = self.content.config.options.skin.accent.rgba();
        let drop = Face::Drop { radius: 14.0, colour: [red, green, blue, 0.42] };
        self.page.put(name, [l, y - 14.0, r, y + 14.0], drop);
        self.page.put((name, "words"), [l, y - 14.0, r, y + 14.0], text(words, 13.0, 600, INK, r - l, Align::Middle));
        (l, &mut self.page.parts[at])
    }

    /// What gets Everything, or what is left if that failed.
    fn getter(&mut self, r: f32, y: f32, width: Width) -> f32 {
        let (words, does): (_, fn(&mut Content) -> Then) = if self.content.start.failed {
            (say("Mở trang tải", "Download page"), |_| {
                open(PAGE, |_| {});
                Then::Leave
            })
        } else {
            (say("Cài Everything", "Get Everything"), |content| {
                content.start.over = Over::Nothing;
                content.get_everything()
            })
        };
        let (l, part) = self.pill("get everything", words, r, y, width);
        part.does(does);
        l
    }

    /// In the field, as long as nothing is typed: how files are found faster.
    fn invite(&mut self, width: Width) {
        let start = &self.content.start;
        let config = &self.content.config;
        if !start.lacks || !config.offers || !config.options[Toggle::Everything] {
            return;
        }
        // Its button flies down to the page that tells of it.
        if start.is_finding() || start.view != View::Pinned || start.over == Over::Everything {
            return;
        }
        let (r, y) = (R - 7.0, L + ROW / 2.0);
        if start.getting {
            let words = text(say("Đang cài Everything…", "Getting Everything…"), 13.0, 400, SOFT, 240.0, Align::Right);
            self.page.put("getting everything", [r - 250.0, L, r - 10.0, L + ROW], words);
            return;
        }
        let r = self.getter(r, y, width) - 4.0;
        let words = say("Xem chi tiết", "See details");
        let l = r - width(words, 13.0, 400).ceil() - 20.0;
        let link = self.page.put("about everything", [l, y - 14.0, r, y + 14.0], Face::Area);
        link.does(|content| content.lay_over(Over::Everything));
        self.page.put("about words", [l, y - 14.0, r, y + 14.0], text(words, 13.0, 400, INK, r - l, Align::Middle));
    }

    /// All that Everything is good for, and what it asks for.
    fn about_everything(&mut self, width: Width) {
        let all = [
            (
                '\u{E945}',
                say("Ra ngay khi gõ", "As fast as you type"),
                say("Gõ tới đâu ra tới đó,", "Results come with every letter,"),
                say("kể cả khi máy có cả triệu file.", "even among a million files."),
            ),
            (
                '\u{EDA2}',
                say("Thấy file trong cả máy", "Sees the whole PC"),
                say("Mọi ổ đĩa trong máy, kể cả", "All drives inside your PC, even"),
                say("những nơi Windows không tìm tới.", "where Windows does not search."),
            ),
            (
                '\u{E8B7}',
                say("Biết ngay thư mục nào nặng", "Shows what takes up space"),
                say("Dung lượng thư mục hiện sẵn", "The size of a folder stands"),
                say("cạnh kết quả, khỏi ngồi chờ đếm.", "beside it, with no counting."),
            ),
            (
                '\u{E9D9}',
                say("Nhẹ máy", "Light on your PC"),
                say("Chỉ nhớ tên và cỡ file,", "It only remembers names and sizes"),
                say("không đọc nội dung bên trong.", "and never reads what is inside."),
            ),
            (
                '\u{E72E}',
                say("Riêng tư", "Private"),
                say("Tìm ngay trên máy của bạn,", "It searches on your own PC."),
                say("tên file không gửi đi đâu cả.", "File names are sent nowhere."),
            ),
            (
                '\u{E735}',
                say("Miễn phí", "Free"),
                say("Không quảng cáo, không bản", "No ads and nothing to pay for."),
                say("trả tiền. Gỡ lúc nào cũng được.", "Remove it whenever you like."),
            ),
        ];
        let [r, g, b, _] = self.content.config.options.skin.accent.rgba();
        let (l, t, wide) = (L + 24.0, 72.0, (R - L - 40.0) / 2.0);
        let page = self.beside();
        // Nothing lies below it, so it can be as clear as glass is.
        let glass = Face::Drop { radius: 18.0, colour: [r, g, b, 0.07] };
        page.put("everything glass", [L, t, R, 452.0], glass);
        let title = say("Tìm file tức thì với Everything", "Find files instantly with Everything");
        page.put(
            "everything title",
            [l, t + 16.0, R - 50.0, t + 42.0],
            text(title, 17.0, 600, INK, 540.0, Align::Left),
        );
        let who = say(
            "App nhỏ của voidtools. Có nó, ô tìm kiếm này tìm file nhanh hơn hẳn.",
            "A small app by voidtools. It makes this search box find files much faster.",
        );
        page.put("everything who", [l, t + 42.0, R - 24.0, t + 62.0], text(who, 12.0, 400, SOFT, 560.0, Align::Left));
        for (n, (sign, name, first, second)) in all.into_iter().enumerate() {
            let (l, t) = (l + (n % 2) as f32 * wide, t + 80.0 + (n / 2) as f32 * 72.0);
            let spot = [l, t + 2.0, l + 34.0, t + 36.0];
            page.put(("good", sign), spot, Face::Drop { radius: 17.0, colour: [r, g, b, 0.22] });
            page.put(("good sign", sign), spot, symbol(sign, 15.0, [r, g, b, 1.0]));
            for (line, (words, weight, colour)) in
                [(name, 600, INK), (first, 400, SOFT), (second, 400, SOFT)].into_iter().enumerate()
            {
                let size = if line == 0 { 13.0 } else { 12.0 };
                let t = t + [0.0, 19.0, 35.0][line];
                let words = text(words, size, weight, colour, wide - 56.0, Align::Left);
                page.put(("good words", sign, line), [l + 46.0, t, l + wide - 10.0, t + 18.0], words);
            }
        }
        let how = say(
            "Dock tải bản chính thức bằng winget của Windows rồi cài giúp bạn. Windows sẽ hỏi quyền một lần.",
            "The dock gets the official version through winget and installs it. Windows asks permission once.",
        );
        page.put("everything how", [l, 372.0, R - 24.0, 392.0], text(how, 12.0, 400, SOFT, 580.0, Align::Left));
        let y = 422.0;
        let mut left = R - 20.0;
        if self.content.start.getting {
            let words = text(say("Đang cài Everything…", "Getting Everything…"), 13.0, 400, SOFT, 200.0, Align::Right);
            self.page.put("getting it", [left - 210.0, y - 14.0, left, y + 14.0], words);
            left -= 200.0;
        } else {
            left = self.getter(left, y, width);
        }
        let mut link = |name: &str, words: &str, l: Option<f32>, does: fn(&mut Content) -> Then| {
            let wide = width(words, 13.0, 400).ceil() + 24.0;
            let l = l.unwrap_or(left - 8.0 - wide);
            let at = [l, y - 14.0, l + wide, y + 14.0];
            self.page.put(name, at, Face::Area).does(does);
            self.page.put((name, "words"), at, text(words, 13.0, 400, INK, wide, Align::Middle));
        };
        link("everything later", say("Để sau", "Not now"), None, |content| content.lay_over(Over::Nothing));
        link("everything never", say("Đừng nhắc nữa", "Do not ask again"), Some(l - 12.0), |content| {
            (content.config.offers, content.wants.save) = (false, true);
            content.lay_over(Over::Nothing)
        });
        // Return by mistake must install nothing.
        self.page.first = Some(id("everything later"));
    }

    /// The menu that comes out of the power button. What is used most is nearest to it.
    fn powers(&mut self, width: Width) {
        const WIDE: f32 = 236.0;
        /// What stands above the rows: when the computer is to be turned off.
        const LATER: f32 = 130.0;
        const TALL: f32 = 38.0;
        const AROUND: f32 = 6.0;
        let (sleep, hibernate) = self.content.start.can_rest;
        let all = [
            (say("Đăng xuất", "Sign out"), '\u{F3B1}', Power::SignOut, true, Some('i')),
            (say("Khóa máy", "Lock"), '\u{E72E}', Power::Lock, true, None),
            (say("Ngủ đông", "Hibernate"), '\u{E823}', Power::Hibernate, hibernate, Some('h')),
            (say("Ngủ", "Sleep"), '\u{E708}', Power::Sleep, sleep, Some('s')),
            (say("Khởi động lại", "Restart"), '\u{E777}', Power::Restart, true, Some('r')),
            (say("Tắt máy", "Shut down"), '\u{E7E8}', Power::ShutDown, true, Some('u')),
        ];
        let all: Vec<_> = all.into_iter().filter(|(.., can, _)| *can).collect();
        let (l, b) = (R - WIDE, 462.0);
        let t = b - 2.0 * AROUND - all.len() as f32 * TALL - LATER;
        self.cover("powers", [l, t, R, b], POWER);
        self.later([l + AROUND, t + AROUND, R - AROUND], width);
        let t = t + LATER;
        let (letters, page) = (self.content.start.letters, &mut self.page);
        for (n, (name, sign, what, _, letter)) in all.into_iter().enumerate() {
            let t = t + AROUND + n as f32 * TALL;
            let (b, l) = (t + TALL, l + AROUND);
            page.put(("power", sign), [l, t, R - AROUND, b], Face::Area)
                .does(move |_| turn_off(what))
                .letter(letter.filter(|_| letters));
            page.put(("power sign", sign), [l + 8.0, t, l + 28.0, b], act(sign));
            page.put(("power name", sign), [l + 40.0, t, R - 12.0, b], text(name, 13.0, 400, INK, 176.0, Align::Left));
        }
        // Enter by mistake must do no harm.
        let typed = !self.content.start.minutes.text().is_empty();
        page.first = (!typed).then(|| id(("power", '\u{E72E}')));
    }

    /// In how long the computer is turned off by itself, or when it will be.
    fn later(&mut self, [l, t, r]: [f32; 3], width: Width) {
        const GAP: f32 = 6.0;
        let known = &self.content.shelf.known;
        let [red, green, blue, _] = self.content.config.options.skin.accent.rgba();
        let (words, weight, ink) = match known.off {
            Some((at, _)) => {
                let at = hour_text(at, known.east);
                (says!("Tắt máy lúc {at}", "Shuts down at {at}"), 600, [red, green, blue, 1.0])
            }
            None => (say("Hẹn giờ tắt máy", "Shut down later").into(), 400, INK),
        };
        let all: &[(&str, Option<u32>)] = if known.off.is_some() {
            &[(say("Lùi 30 phút", "30 min later"), Some(30)), (say("Bỏ hẹn", "Cancel"), None)]
        } else {
            &[
                (say("30p", "30 min"), Some(30)),
                (say("1 giờ", "1 h"), Some(60)),
                (say("2 giờ", "2 h"), Some(120)),
                (say("4 giờ", "4 h"), Some(240)),
            ]
        };
        let page = &mut self.page;
        page.put("later sign", [l + 8.0, t, l + 28.0, t + 38.0], symbol('\u{E916}', 15.0, ink));
        page.put("later", [l + 40.0, t, r - 6.0, t + 38.0], text(words, 13.0, weight, INK, 176.0, Align::Left));
        let (l, r, t) = (l + 6.0, r - 6.0, t + 39.0);
        let wide = (r - l + GAP) / all.len() as f32 - GAP;
        for (n, &(name, minutes)) in all.iter().enumerate() {
            let l = l + n as f32 * (wide + GAP);
            let rect = [l, t, l + wide, t + 34.0];
            page.put(("later in", name), rect, block(10.0, FILL)).does(move |content| {
                content.touch().put_off(minutes);
                Then::Stay
            });
            page.put(("later in name", name), rect, text(name, 12.5, 600, INK, wide - 4.0, Align::Middle));
        }
        let (typed, t, b) = (&self.content.start.minutes, t + 40.0, t + 74.0);
        page.put("minutes bed", [l, t, r, b], block(10.0, [0.0, 0.0, 0.0, 0.20]));
        page.put("minutes sign", [l + 8.0, t, l + 26.0, b], symbol('\u{E70F}', 12.0, SOFT));
        let (from, any) = (l + 34.0, !typed.text().is_empty());
        let (words, colour) =
            if any { (typed.text(), INK) } else { (say("Hoặc gõ số phút", "Or type the minutes"), SOFT) };
        page.put(("minutes", any), [from, t, r - 8.0, b], text(words, 13.0, 400, colour, r - from - 8.0, Align::Left));
        typed.put_caret(page, self.content.caret(), (from, (t + b) / 2.0), 60.0, (13.0, 400), width);
        page.put("later line", [l + 2.0, b + 8.0, r - 2.0, b + 9.0], block(0.0, LINE));
        let Some(minutes) = self.content.start.minutes() else {
            if any {
                let words = text(say("1 tới 1440", "1 to 1440"), 12.0, 400, SOFT, 90.0, Align::Right);
                page.put("minutes most", [r - 102.0, t, r - 12.0, b], words);
            }
            return;
        };
        let from = from + width(typed.text(), 13.0, 400) + 6.0;
        page.put(
            "minutes unit",
            [from, t, from + 32.0, b],
            text(say("phút", "min"), 13.0, 400, SOFT, 32.0, Align::Left),
        );
        let at = hour_text(known.now + f64::from(minutes) * 60.0, known.east);
        let words = says!("Tắt {at}", "Off {at}");
        let l = r - width(&words, 12.5, 600).ceil() - 26.0;
        let rect = [l, t + 5.0, r - 5.0, b - 5.0];
        page.put("minutes set", rect, block(8.0, [red, green, blue, 0.92])).does(Content::set_minutes);
        page.put("minutes set name", rect, text(words, 12.5, 600, DEEP, rect[2] - rect[0] - 4.0, Align::Middle));
    }

    fn title(&mut self, name: &str) {
        let y = TOP + self.y;
        let words = text(name, 12.0, 400, SOFT, 400.0, Align::Left);
        self.page.put(("title", name), [L + 10.0, y + 4.0, R, y + 26.0], words);
        self.y += 28.0;
    }

    /// Like `row`, with room for the size at its end.
    fn found_row(&mut self, name: &str, folder: &str, sign: Face) -> &mut Part {
        let at = self.page.parts.len();
        self.row(name, folder, sign, |_| Then::Stay);
        // The name and the folder come last.
        let (name_part, folder_part) = (self.page.parts.len() - 2, self.page.parts.len() - 1);
        self.page.parts[name_part].face = text(name, 13.0, 400, INK, 330.0, Align::Left);
        let rect = &mut self.page.parts[folder_part].rect;
        (rect[0], rect[2]) = (rect[0] - 82.0, rect[2] - 82.0);
        &mut self.page.parts[at]
    }

    fn row(&mut self, name: &str, about: &str, sign: Face, does: impl Fn(&mut Content) -> Then + 'static) -> &mut Part {
        let (y, key, page) = (TOP + self.y, ("row", name, about), &mut self.page);
        let b = y + ROW;
        let (sign_id, side) = match &sign {
            Face::Icon(app) => (icon_id(app), 24.0),
            _ => (id(("sign", key)), 20.0),
        };
        let at = page.parts.len();
        page.first.get_or_insert(id(key));
        page.put(key, [L, y, R, b], Face::Area).does(does);
        page.parts.push(Part::new(sign_id, around(L + 22.0, y + ROW / 2.0, side), sign));
        let wide = if about.is_empty() { R - L - 60.0 } else { 400.0 };
        page.put(("name", key), [L + 46.0, y, R - 12.0, b], text(name, 13.0, 400, INK, wide, Align::Left));
        if !about.is_empty() {
            let about = text(about, 12.0, 400, SOFT, 150.0, Align::Right);
            page.put(("about", key), [R - 170.0, y, R - 12.0, b], about);
        }
        self.y += ROW;
        &mut self.page.parts[at]
    }

    fn app_row(&mut self, app: &StartApp) {
        let (key, more) = (app.key.clone(), View::App(app.key.clone()));
        self.row(&app.name, "", Face::Icon(app.key.clone()), move |content| content.open_from_start(&key))
            .more(goes(more));
    }

    /// Six in a row, below what is there. `drags`: they can be put into another order.
    fn tiles(&mut self, apps: &[&StartApp], drags: bool) {
        for (n, app) in apps.iter().enumerate() {
            let key = &app.key;
            let (l, t) = (L + (n % COLUMNS) as f32 * TILE.0, TOP + self.y + (n / COLUMNS) as f32 * TILE.1);
            let middle = l + TILE.0 / 2.0;
            let whole = [middle - 48.0, t, middle + 48.0, t + TILE.1 - 6.0];
            let tile = self.page.put(("tile", key), whole, Face::Area);
            let opened = key.clone();
            tile.does(move |content| content.open_from_start(&opened)).more(goes(View::App(key.clone())));
            tile.drag = drags.then(|| Grip::Item(ItemKey::App(key.clone())));
            let icon = around(middle, t + 9.0 + ICON / 2.0, ICON);
            self.page.parts.push(Part::new(icon_id(key), icon, Face::Icon(key.clone())));
            let name = text(&app.name, 12.0, 400, INK, 88.0, Align::Middle);
            self.page.put(("name", key), [middle - 46.0, t + 58.0, middle + 46.0, t + 78.0], name);
        }
        self.y += rows_of(apps.len(), COLUMNS) * TILE.1;
    }

    fn rows(&mut self) {
        let start = &self.content.start;
        if start.is_finding() {
            return self.found();
        }
        match &start.view {
            View::Pinned => self.pinned(),
            View::Group(n) | View::Rename(n) => {
                let group = self.content.config.start.as_ref().and_then(|layout| layout.groups.get(*n));
                self.tiles(&self.known(group.map_or(&[], |group| &group.apps)), true);
            }
            // They cannot be put anywhere from here.
            View::All => self.tiles(&start.apps.iter().filter(|app| app.is_app).collect::<Vec<_>>(), false),
            View::Recent => {
                let fresh = self.known(&start.fresh);
                if !fresh.is_empty() {
                    self.title(say("Mới cài", "New"));
                }
                fresh.into_iter().for_each(|app| self.app_row(app));
                let none = start.recent.is_empty();
                self.title(if none {
                    say("Chưa có file nào mở gần đây", "No files opened recently")
                } else {
                    say("File mở gần đây", "Recently opened files")
                });
                for (name, link) in &start.recent {
                    let link = link.clone();
                    self.row(name, "", act('\u{E8A5}'), move |content| content.open_found(&link));
                }
            }
            View::Account => {
                self.row(
                    say("Cài đặt tài khoản", "Account settings"),
                    "",
                    act('\u{E77B}'),
                    opens("ms-settings:yourinfo"),
                );
                self.row(say("Khóa máy", "Lock"), "", act('\u{E72E}'), |_| turn_off(Power::Lock));
                self.row(say("Đăng xuất", "Sign out"), "", act('\u{F3B1}'), |_| turn_off(Power::SignOut));
            }
            View::App(key) => {
                if let Some(app) = start.app(key) {
                    self.about(app);
                }
            }
            View::File(file) | View::NameFile(file) => self.about_file(file),
        }
    }

    /// What can be done with an app.
    fn about(&mut self, app: &StartApp) {
        let key = || app.key.clone();
        let opened = key();
        self.row(say("Mở", "Open"), "", act('\u{E8A7}'), move |content| content.open_from_start(&opened));
        if let Some(file) = app.file.clone().filter(|file| is_program(file)) {
            let opened = key();
            let admin = move |content: &mut Content| content.open_as_admin_from_start(&opened);
            self.row(say("Chạy với quyền quản trị", "Run as administrator"), "", act('\u{E7EF}'), admin);
            self.row(say("Mở vị trí file", "Open file location"), "", act('\u{E838}'), move |_| {
                show_in_folder(&file);
                Then::Leave
            });
        }
        let (pin, unpin) = (act('\u{E718}'), act('\u{E77A}'));
        let (pinned, here) = (self.content.config.start.as_ref().is_some_and(|layout| layout.has(&app.key)), key());
        let (name, sign) = if pinned {
            (say("Bỏ ghim khỏi Start", "Unpin from Start"), unpin.clone())
        } else {
            (say("Ghim vào Start", "Pin to Start"), pin.clone())
        };
        self.row(name, "", sign, move |content| content.pin_in_start(&here, !pinned));
        let on_dock = self.content.on_dock(app).filter(|on| on.pinned).map(|on| on.key.clone());
        let (name, sign, here) = if on_dock.is_some() {
            (say("Bỏ ghim khỏi dock", "Unpin from dock"), unpin, key())
        } else {
            (say("Ghim vào dock", "Pin to dock"), pin, key())
        };
        self.row(name, "", sign, move |content| match &on_dock {
            Some(on) => {
                content.pin(on, false);
                Then::Stay
            }
            None => content.pin_from_start(&here),
        });
        self.row(say("Gỡ cài đặt", "Uninstall"), "", act('\u{E74D}'), opens("ms-settings:appsfeatures"));
    }

    /// What can be done with a file that was found.
    fn about_file(&mut self, file: &Hit) {
        let folder = file.path.parent().unwrap_or(&file.path).display().to_string();
        let size = file.size.map(|size| format!("{}   ", size_text(size as f64))).unwrap_or_default();
        self.title(self.content.start.said.unwrap_or(&format!("{size}{folder}")));
        type Way = (&'static str, char, fn(&mut Content, &Hit) -> Then);
        let all: [Way; 13] = [
            (say("Mở", "Open"), '\u{E8A7}', |content, file| content.open_found(&file.path)),
            (say("Mở bằng app khác", "Open with another app"), '\u{E7AC}', |_, file| {
                choose_program(&file.path);
                Then::Leave
            }),
            (say("Mở vị trí file", "Open file location"), '\u{E838}', |_, file| {
                show_in_folder(&file.path.to_string_lossy());
                Then::Leave
            }),
            (say("Chạy với quyền quản trị", "Run as administrator"), '\u{E7EF}', |_, file| {
                open_as_admin(&file.path.to_string_lossy());
                Then::Leave
            }),
            (say("Ghim vào dock", "Pin to dock"), '\u{E718}', |content, file| {
                content.pin_files(vec![file.path.clone()], usize::MAX);
                content.says(say("Đã ghim vào dock.", "Pinned to the dock."))
            }),
            (say("Ghim vào Start", "Pin to Start"), '\u{E718}', |content, file| content.pin_file(&file.path)),
            (say("Chép", "Copy"), '\u{E8C8}', |content, file| {
                take_files(vec![file.path.clone()], false);
                content.says(say("Đã chép file. Dán ở thư mục bạn muốn.", "File copied. Paste it in any folder."))
            }),
            (say("Cắt", "Cut"), '\u{E8C6}', |content, file| {
                take_files(vec![file.path.clone()], true);
                content.says(say("Đã cắt file. Dán ở thư mục bạn muốn.", "File cut. Paste it in any folder."))
            }),
            (say("Chép đường dẫn", "Copy path"), '\u{E71B}', |content, file| {
                content.copy("path", &file.path.to_string_lossy());
                content.says(say("Đã chép đường dẫn.", "Path copied."))
            }),
            (say("Đổi tên", "Rename"), '\u{E8AC}', |content, file| content.go(View::NameFile(file.clone()))),
            (say("Xóa vào thùng rác", "Move to Recycle Bin"), '\u{E74D}', |content, file| {
                content.recycle_file(file)
            }),
            (say("Thuộc tính", "Properties"), '\u{E946}', |_, file| {
                show_properties(&file.path);
                Then::Leave
            }),
            (say("Thêm tùy chọn", "More options"), '\u{E712}', |_, file| {
                show_menu(&file.path);
                Then::Leave
            }),
        ];
        let kind = file.path.extension().unwrap_or_default().to_string_lossy().to_lowercase();
        let runs = matches!(&*kind, "exe" | "bat" | "cmd" | "msc" | "lnk");
        for (name, sign, does) in all {
            let unfit = name.starts_with(say("Chạy", "Run")) && !runs
                || name.starts_with(say("Mở bằng", "Open with")) && file.is_folder;
            if !unfit {
                let file = file.clone();
                self.row(name, "", act(sign), move |content| does(content, &file));
            }
        }
    }

    fn pinned(&mut self) {
        let Some(layout) = &self.content.config.start else { return };
        for (n, group) in layout.groups.iter().enumerate() {
            let (l, t) = (L + (n % 4) as f32 * GROUP, TOP + (n / 4) as f32 * STEP);
            let (middle, name) = (l + (GROUP - 12.0) / 2.0, ("group", &group.name, n));
            let (from, to) = (middle - BOX / 2.0, middle + BOX / 2.0);
            self.page.put(name, [from, t, to, t + BOX], block(18.0, [1.0, 1.0, 1.0, 0.075]));
            let whole = self.page.put(("group area", name), [from, t, to, t + BOX + 30.0], Face::Area);
            whole.does(goes(View::Group(n))).more(goes(View::Rename(n)));
            let apps = self.known(&group.apps);
            let few = apps.len() <= 4;
            for (i, app) in apps.into_iter().enumerate().take(if few { 4 } else { 7 }) {
                let cell = |i: usize| ((i % 2) as f32 * 2.0 - 1.0, (i / 2) as f32 * 2.0 - 1.0);
                let rect = if few || i < 3 {
                    let (x, y) = cell(i);
                    around(middle + x * 23.5, t + BOX / 2.0 + y * 23.5, 36.0)
                } else {
                    // The rest share the last quarter.
                    let (x, y) = cell(i - 3);
                    around(middle + 23.5 + x * 11.0, t + BOX / 2.0 + 23.5 + y * 11.0, 18.0)
                };
                self.page.parts.push(Part::new(icon_id(&app.key), rect, Face::Icon(app.key.clone())));
            }
            let words = text(&group.name, 13.0, 400, INK, GROUP - 16.0, Align::Middle);
            let below = [middle - 68.0, t + BOX + 6.0, middle + 68.0, t + BOX + 28.0];
            self.page.put(("group name", name), below, words);
        }
        self.y = rows_of(layout.groups.len(), 4) * STEP;
        self.tiles(&self.known(&layout.apps), true);
        if self.y == 0.0 {
            self.title(say(
                "Chưa ghim app nào. Mở Tất cả app rồi chuột phải vào app muốn ghim.",
                "Nothing pinned yet. Open All apps, then right-click an app to pin it.",
            ));
        }
    }

    /// Below what only Windows found: how to find more. While Everything starts there is nothing
    /// to do, and its files come by themselves.
    fn offer(&mut self, alone: Alone) {
        let start = &self.content.start;
        let (name, does): (_, fn(&mut Content) -> Then) = match alone {
            Alone::Loading => return,
            _ if start.getting => {
                let words = "Getting Everything ready. The search then runs again";
                (say("Đang chuẩn bị Everything, xong sẽ tự tìm lại", words), |_| Then::Stay)
            }
            _ if start.failed => {
                let words = "That did not work. Open the Everything download page";
                (say("Chưa cài được. Mở trang tải của Everything", words), |_| {
                    open(PAGE, |_| {});
                    Then::Leave
                })
            }
            Alone::Stopped => (
                say("Tìm nhanh hơn, cả máy: mở Everything", "Search the whole PC faster: open Everything"),
                |content| content.get_everything(),
            ),
            Alone::Missing => (
                say("Tìm nhanh hơn, cả máy: cài Everything", "Search the whole PC faster: get Everything"),
                |content| content.get_everything(),
            ),
        };
        self.title(if start.files.is_empty() {
            say("Tìm kiếm của Windows không thấy file nào.", "Windows search found no files.")
        } else {
            say("Đây là kết quả từ tìm kiếm của Windows.", "These results come from Windows search.")
        });
        // Return opens the first one, and is never to install anything.
        let (first, y) = (self.page.first, TOP + self.y);
        let free = alone == Alone::Missing && !start.getting && !start.failed;
        let about = if free { say("Miễn phí, sẽ hỏi quyền", "Free, asks permission") } else { "" };
        self.row(name, about, act(if alone == Alone::Missing { '\u{E896}' } else { '\u{E8A7}' }), does);
        if free && let Some(about) = self.page.parts.last_mut() {
            (about.rect[0], about.rect[2]) = (about.rect[0] - 32.0, about.rect[2] - 32.0);
        }
        self.page.first = first;
        let cross = [R - 38.0, y + 6.0, R - 8.0, y + ROW - 6.0];
        self.page.put("no everything", cross, Face::Area).does(|content| {
            (content.config.offers, content.wants.save) = (false, true);
            Then::Stay
        });
        self.page.put("no everything sign", cross, symbol('\u{E711}', 10.0, SOFT));
    }

    fn found(&mut self) {
        let start = &self.content.start;
        let found = find(start.field.text(), &start.apps, settings());
        let mut last = "";
        for one in found {
            let title = if matches!(one, Found::App(_)) { say("App", "Apps") } else { say("Cài đặt", "Settings") };
            if std::mem::replace(&mut last, title) != title {
                self.title(title);
            }
            match one {
                Found::App(key) => {
                    if let Some(app) = start.app(&key) {
                        self.app_row(app);
                    }
                }
                Found::Setting(n) => {
                    let page = &settings()[n];
                    self.row(told(page.names), "", act('\u{E713}'), opens(page.open));
                }
            }
        }
        let typed = start.field.text().trim();
        if start.run {
            self.title(say("Chạy", "Run"));
            self.row(typed, "", act('\u{E756}'), |content| content.run_typed());
        }
        if !start.files.is_empty() {
            self.title(say("File", "Files"));
        }
        for file in &start.files {
            let folder = file.path.parent().map(name_of).unwrap_or_default();
            let size = file.size.map(|size| size_text(size as f64)).unwrap_or_default();
            let (opened, y) = (file.path.clone(), TOP + self.y);
            let row = self.found_row(&name_of(&file.path), &folder, Face::Icon(key_of(file)));
            row.does(move |content| content.open_found(&opened)).more(goes(View::File(file.clone())));
            let size = text(size, 12.0, 400, SOFT, 72.0, Align::Right);
            self.page.put(("size", &file.path), [R - 84.0, y, R - 12.0, y + ROW], size);
        }
        if let Some(alone) = start.alone.filter(|_| self.content.config.offers) {
            self.offer(alone);
        }
        if self.y == 0.0 {
            self.title(say("Không tìm thấy gì. Thử gõ ít chữ hơn.", "Nothing found. Try fewer letters."));
        }
        self.title("Web");
        let web = format!("https://www.google.com/search?q={}", in_address(typed));
        self.row(&says!("Tìm “{typed}” trên web", "Search the web for “{typed}”"), "", act('\u{E774}'), opens(web));
    }
}
