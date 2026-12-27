//! What the widgets open that watch the computer, go with the music or ask the net. Lengths are
//! in units of 1/96 inch.

use dock_core::{
    calc::number_text,
    cities::{ahead_text, called, find},
    claude::{Ledger, Used, WEEK, WINDOW, model_name, tokens_text, week_at},
    clips::beginning,
    clock::{day_at, hour_text, weekday_short},
    colour::{hex_text, is_light, rgb_text},
    desk::size_text,
    rates::{Price, change_text, worth_text},
    row::ItemKey,
    says,
    speech::{say, told},
    tray::Click,
    usage::span_text,
};
use dock_render::Align;
use dock_system::{busy::Load, in_use::InUse, meters::Heat, pick::pick};

use super::{
    HOT, Prices, Small, TOO_WARM, columns, cover_key, device_name,
    sheet::{L, R, Sheet},
};
use crate::{
    board::broken,
    content::Content,
    menus::open_file,
    page::{DEEP, FILL, Face, GROOVE, Grip, INK, SOFT, Then, block, symbol, text},
    panels::Panel,
    sources::OWN,
    sources::later,
};

/// The coldest and the warmest a column of the graph can say.
const SCALE: (f32, f32) = (30.0, 100.0);
/// So many cities are offered while one types, and so many apps are told by their use.
const OFFERS: usize = 5;
const APPS: usize = 12;
/// So many lines are seen before the one that is sung, and in all: the panel stays as tall to
/// the end of the song.
const LINES: (usize, usize) = (2, 7);
/// A price that rises.
const RISES: [f32; 4] = [0.45, 0.88, 0.60, 1.0];

impl Sheet<'_> {
    pub fn busy(&mut self) {
        let (busy, accent) = (&self.known.busy, self.accent(1.0));
        self.title("CPU", "");
        if busy.cpu.is_empty() {
            self.nothing(&[say("Đang đo, chờ hai giây.", "Measuring, please wait two seconds.")]);
        }
        for Load { name, cpu, .. } in &busy.cpu {
            let says = format!("{}%", number_text((f64::from(*cpu) * 1000.0).round() / 10.0));
            self.gauge(("cpu", name), name, says, *cpu, if *cpu > 0.5 { HOT } else { accent });
        }
        self.line("ram");
        self.title("RAM", "");
        let most = busy.ram.first().map_or(1, |load| load.ram).max(1) as f32;
        for Load { name, ram, .. } in &busy.ram {
            self.gauge(("ram", name), name, size_text(*ram as f64), *ram as f32 / most, accent);
        }
        self.line("end");
        self.link('\u{E9D9}', say("Mở Task Manager", "Open Task Manager"), "taskmgr.exe");
    }

    pub fn heat(&mut self) {
        let known = self.known;
        match known.heat {
            Heat::Celsius(celsius) => {
                let warmth = match celsius {
                    ..60.0 => say("Mát", "Cool"),
                    ..78.0 => say("Ấm", "Warm"),
                    ..TOO_WARM => say("Nóng", "Hot"),
                    _ => say("Quá nóng", "Too hot"),
                };
                self.big(self.degrees(celsius), 44.0, if celsius >= TOO_WARM { HOT } else { INK });
                self.middle(("warmth", warmth), [L, self.y - 1.0, R, self.y + 17.0], warmth, (13.0, 400, SOFT));
                self.y += 24.0;
            }
            Heat::Rests => {
                self.big(say("Đang nghỉ", "Asleep"), 32.0, INK);
                self.nothing(&[
                    say("Card đồ họa rời không có việc.", "The graphics card has nothing to do."),
                    say("Dock không gọi nó dậy chỉ để đo.", "The dock does not wake it up just to measure."),
                ]);
            }
            Heat::Unknown => {
                self.title(say("Nhiệt độ GPU", "GPU temp"), "");
                self.nothing(&[say(
                    "Card đồ họa của máy không cho biết nhiệt độ.",
                    "No temperature from this graphics card.",
                )]);
            }
        }
        if !known.heats.list.is_empty() {
            let part = |celsius: &f32| (celsius - SCALE.0) / (SCALE.1 - SCALE.0);
            self.graph("heat", known.heats.list.iter().map(part), known.heats.count, 1.0);
            self.small_print(say("Một phút vừa qua", "The last minute"), SOFT);
        }
    }

    /// The small icons that do not stand on the bar, five in a row.
    pub fn tray(&mut self) {
        let (sorts, hidden) = (self.content.shelf.sorts, &self.content.config.widgets.hidden);
        let is_hidden = |small: &Small| hidden.contains(&small.program);
        let there = || self.known.tray.iter().filter(|small| !small.kept);
        let away = there().filter(|small| is_hidden(small)).count();
        let tray: Vec<&Small> = there().filter(|small| sorts || !is_hidden(small)).collect();
        if tray.is_empty() && away == 0 {
            let all = if self.known.tray.is_empty() {
                say("Không có chương trình nào chạy ngầm.", "No apps are running in the background.")
            } else {
                say("Mọi icon đang ở trên dock.", "All icons are on the dock.")
            };
            return self.nothing(&[all]);
        }
        self.list(|sheet| sheet.icons(&tray, sorts));
        let words = if sorts {
            say("Bấm một icon để ẩn hoặc hiện lại.", "Click an icon to hide or show it.")
        } else {
            say("Kéo một icon xuống dock để nó luôn hiện.", "Drag an icon onto the dock to always show it.")
        };
        self.small_print(words, SOFT);
        let (sign, words) = match away {
            _ if sorts => ('\u{E73E}', say("Xong", "Done").to_owned()),
            0 => ('\u{ED1A}', say("Ẩn bớt icon", "Hide icons").into()),
            _ => ('\u{ED1A}', says!("Ẩn bớt icon ({away} đang ẩn)", "Hide icons ({away} hidden)")),
        };
        self.button(sign, &words, |content| {
            content.shelf.sorts ^= true;
            Then::Stay
        });
    }

    /// Five in a row.
    fn icons(&mut self, tray: &[&Small], sorts: bool) {
        const ROW: usize = 5;
        const TALL: f32 = 48.0;
        let (top, wide) = (self.y, (R - L + 16.0) / ROW as f32);
        for (n, small) in tray.iter().enumerate() {
            let (key, l, t) = (small.entry.key, L - 8.0 + (n % ROW) as f32 * wide, top + (n / ROW) as f32 * TALL);
            let cell = [l, t, l + wide, t + TALL];
            let hidden = sorts && self.content.config.widgets.hidden.contains(&small.program);
            let row = self.put((key, "row"), cell, Face::Area);
            // It goes a moment later: a second click makes a double one.
            row.does(move |content| {
                if sorts {
                    content.hide_small(key, !hidden);
                    return Then::Stay;
                }
                if key == OWN {
                    return content.open_settings();
                }
                content.shelf.click_tray(key, Click::Left);
                content.panels.leave_after_click();
                Then::Stay
            });
            row.more(move |content| {
                if key == OWN {
                    content.panels.open = Some(Panel::Own);
                    return Then::Stay;
                }
                if content.shelf.known.is_deaf(key) {
                    content.panels.open = Some(Panel::Small(key));
                    return Then::Stay;
                }
                content.panels.invite();
                content.shelf.click_tray(key, Click::Right);
                Then::Stay
            });
            row.drag = Some(Grip::Item(ItemKey::Tray(key)));
            if let Some(picture) = &small.picture {
                let half = small.wide / if hidden { 3.0 } else { 2.0 };
                let (x, y) = (l + wide / 2.0, t + TALL / 2.0);
                let icon = self.put(
                    (key, "icon"),
                    [x - half, y - half, x + half, y + half],
                    Face::Picture(cover_key(picture)),
                );
                icon.drag = Some(Grip::Item(ItemKey::Tray(key)));
            } else {
                let letter = small.says().0.chars().next().unwrap_or('?').to_uppercase().to_string();
                self.middle((key, "letter"), cell, letter, (17.0, 600, if hidden { SOFT } else { INK }));
            }
            if hidden {
                let (x, y) = (l + wide / 2.0 + 12.0, t + TALL / 2.0 + 10.0);
                let badge = [x - 8.0, y - 8.0, x + 8.0, y + 8.0];
                let colour = self.accent(0.42);
                self.put((key, "badge"), badge, Face::Drop { radius: 8.0, colour });
                self.put((key, "eye"), badge, symbol('\u{ED1A}', 9.0, INK));
            }
        }
        self.y = top + tray.len().div_ceil(ROW) as f32 * TALL + 4.0;
    }

    pub fn clips(&mut self) {
        let clips = self.known.clips.list();
        self.title(
            say("Lịch sử chép", "Clipboard"),
            if clips.is_empty() { "" } else { say("Bấm để chép lại", "Click to copy again") },
        );
        if clips.is_empty() {
            self.nothing(&[
                say("Chữ bạn chép từ bây giờ sẽ hiện ở đây.", "Text you copy from now on will appear here."),
                say("Mật khẩu từ app giữ mật khẩu thì không.", "Passwords from password managers will not."),
            ]);
            return;
        }
        self.list(|sheet| {
            for clip in clips {
                let (which, t) = (clip.id, sheet.y);
                let key = ("clip", which);
                let foot = sheet.lines(key, &beginning(&clip.text), 2, move |content| {
                    let text = content.shelf.known.clips.get(which).map(String::from);
                    text.iter().for_each(|text| content.copy(key, text));
                });
                let mut b = foot + 8.0;
                if clip.cut {
                    b = foot + 24.0;
                    // The bed is the first that was put, before the lines on it.
                    let bed = sheet.page.parts.iter_mut().rfind(|part| part.click.is_some());
                    bed.into_iter().for_each(|bed| bed.rect[3] = b);
                    let says = say("Quá dài, chỉ giữ phần đầu", "Too long, only the first part is kept");
                    sheet.left((key, "cut"), [L + 8.0, foot, R - 46.0, foot + 17.0], says, (12.0, 400, SOFT));
                }
                sheet.copied(key, (t, b));
                sheet.cross(key, (t, b), move |content| content.touch().clips.drop(which));
                sheet.y = b + 6.0;
            }
        });
        self.line("end");
        self.button('\u{E74D}', say("Xóa hết", "Clear all"), |content| {
            content.touch().clips.clear();
            Then::Stay
        });
        self.small_print(
            say("Chỉ nằm trong bộ nhớ, tắt dock là mất.", "Kept in memory only. Closing the dock clears it."),
            SOFT,
        );
    }

    pub fn recent(&mut self) {
        let recent = &self.known.recent;
        self.title(say("File gần đây", "Recent files"), "");
        if recent.is_empty() {
            self.nothing(&[say("Chưa có file nào mở gần đây.", "No files opened recently.")]);
        }
        self.list(|sheet| {
            for (name, link) in recent {
                let (t, b, key, link) = (sheet.y, sheet.y + 34.0, ("recent", link), link.clone());
                sheet.area(key, 34.0, move |_| {
                    open_file(&link);
                    Then::Close
                });
                sheet.put((key, "sign"), [L, t, L + 20.0, b], symbol('\u{E8A5}', 15.0, SOFT));
                sheet.left((key, "name"), [L + 30.0, t, R, b], &**name, (13.0, 400, INK));
                sheet.y = b;
            }
        });
    }

    pub fn usage(&mut self) {
        let (usage, today, accent) = (&self.known.usage, self.known.today(), self.accent(1.0));
        self.title(say("Hôm nay", "Today"), &span_text(usage.total(today)));
        let most = (today - 6..=today).map(|day| usage.total(day)).fold(3600.0, f64::max);
        self.week("day", |day| (usage.total(day) / most) as f32);
        let apps = usage.of(today);
        if apps.is_empty() {
            self.nothing(&[say("Dock bắt đầu ghi từ bây giờ.", "The dock starts counting now.")]);
        }
        let most = apps.first().map_or(1.0, |(_, time)| *time).max(1.0);
        self.list_within(250.0, |sheet| {
            for (app, time) in apps.iter().take(APPS) {
                sheet.gauge(("app", app), app, span_text(*time), (time / most) as f32, accent);
            }
        });
        self.small_print(say("Chỉ lưu trên máy này, giữ 14 ngày.", "Stored only on this PC, for 14 days."), SOFT);
    }

    pub fn in_use(&mut self) {
        let InUse { camera, mic } = &self.known.in_use;
        for (name, sign, apps) in [("Camera", '\u{E722}', camera), ("Mic", '\u{E720}', mic)] {
            if name == "Mic" {
                self.line("mic");
            }
            self.title(
                name,
                if apps.is_empty() { say("Không dùng", "Not in use") } else { say("Đang dùng", "In use") },
            );
            for app in apps {
                let (t, b, accent) = (self.y, self.y + 30.0, self.accent(1.0));
                self.put((name, app, "sign"), [L, t, L + 20.0, b], symbol(sign, 15.0, accent));
                self.left((name, app), [L + 30.0, t, R, b], &**app, (13.0, 600, INK));
                self.y = b;
            }
        }
        self.line("end");
        self.link('\u{E713}', say("Quyền dùng camera", "Camera permissions"), "ms-settings:privacy-webcam");
        self.link('\u{E713}', say("Quyền dùng mic", "Mic permissions"), "ms-settings:privacy-microphone");
    }

    pub fn devices(&mut self) {
        let known = self.known;
        self.title(say("Thiết bị USB", "USB devices"), "");
        if known.plugged.is_empty() {
            self.nothing(&[say("Chưa cắm hay rút gì từ lúc mở dock.", "Nothing plugged in or removed yet.")]);
        }
        self.list(|sheet| {
            for (n, (device, at)) in known.plugged.iter().enumerate() {
                let (t, key) = (sheet.y, ("device", known.plugged.len() - n));
                let (ink, what) = if device.came {
                    (INK, say("Cắm vào", "Plugged in"))
                } else {
                    (SOFT, say("Rút ra", "Removed"))
                };
                sheet.put((key, "sign"), [L, t, L + 22.0, t + 44.0], symbol('\u{E88E}', 17.0, ink));
                sheet.left((key, "name"), [L + 32.0, t + 4.0, R, t + 23.0], device_name(device), (13.0, 600, ink));
                let says = says!("{what} lúc {}", "{what} at {}", hour_text(*at, known.east));
                sheet.left((key, "when"), [L + 32.0, t + 22.0, R, t + 39.0], says, (12.0, 400, SOFT));
                sheet.y = t + 44.0;
            }
        });
        self.line("end");
        self.link('\u{E713}', say("Cài đặt thiết bị", "Device settings"), "ms-settings:connecteddevices");
    }

    pub fn cities(&mut self) {
        let (known, typed) = (self.known, self.content.shelf.field.text());
        self.title(say("Giờ các nơi", "World clock"), "");
        self.entry('\u{E710}', say("Thêm thành phố", "Add a city"));
        if !typed.trim().is_empty() {
            let new = |name: &&str| known.things.cities.iter().all(|city| city.it != **name);
            for name in find(typed).filter(new).take(OFFERS) {
                let (t, b) = (self.y, self.y + 32.0);
                let row = self.put(("offer", name), [L - 6.0, t, R + 6.0, b], Face::Area).does(move |content| {
                    content.add_city(name);
                    Then::Stay
                });
                let row = row.id;
                self.page.first.get_or_insert(row);
                self.left(("offer name", name), [L + 6.0, t, R - 6.0, b], called(name), (13.0, 600, INK));
                self.y = b;
            }
            if self.page.first.is_none() {
                self.nothing(&[say("Không có thành phố nào tên như vậy.", "No city with that name.")]);
            }
            return;
        }
        if known.things.cities.is_empty() {
            self.nothing(&[say("Gõ tên, ví dụ Tokyo hay London.", "Type a name, such as Tokyo or London.")]);
        }
        self.list(|sheet| {
            for city in &known.things.cities {
                let (t, b, which, there) = (sheet.y, sheet.y + 48.0, city.id, known.zone(city));
                let key = ("city", which);
                sheet.left((key, "name"), [L, t + 5.0, L + 136.0, t + 25.0], called(&city.it), (13.0, 600, INK));
                // Whose clock that is, against this one.
                let ahead = ahead_text(there - known.east);
                let ahead = match day_at(known.now, there) - known.today() {
                    0 => ahead,
                    1 => says!("{ahead}, ngày mai", "{ahead}, tomorrow"),
                    _ => says!("{ahead}, hôm qua", "{ahead}, yesterday"),
                };
                sheet.left((key, "ahead"), [L, t + 24.0, L + 136.0, t + 41.0], ahead, (12.0, 400, SOFT));
                let time = hour_text(known.now, there);
                sheet.right((key, "time"), [R - 110.0, t, R - 30.0, b], time, (22.0, 300, INK));
                sheet.cross(key, (t, b), move |content| {
                    content.change(|desk| desk.cities.retain(|city| city.id != which));
                });
                sheet.y = b;
            }
        });
    }

    pub fn lyrics(&mut self) {
        let known = self.known;
        let Some(track) = &known.track else {
            self.title(say("Lời bài hát", "Lyrics"), "");
            self.nothing(&[say(
                "Mở một bài nhạc, lời sẽ chạy theo ở đây.",
                "Play a song and its lyrics will follow along here.",
            )]);
            return;
        };
        self.title(&track.title, "");
        match known.sung() {
            Some((_, lyrics)) => {
                let now = lyrics.line_at(track.now());
                let last = lyrics.lines.len().saturating_sub(LINES.1);
                let from = now.map_or(0, |now| now.saturating_sub(LINES.0)).min(last);
                for (n, (at, words)) in lyrics.lines.iter().enumerate().skip(from).take(LINES.1) {
                    let sung = Some(n) == now;
                    let (size, weight) = if sung { (17.0, 600) } else { (14.0, 400) };
                    let words = if words.is_empty() { "♪" } else { words };
                    let rows = broken(words, R - L, 2, |text| (self.width)(text, size, weight));
                    let (t, tall) = (self.y, size * 1.4);
                    let b = t + 10.0 + rows.len() as f32 * tall;
                    let pale = if Some(n) < now { 0.38 } else { 0.62 };
                    let ink = if sung { INK } else { [INK[0], INK[1], INK[2], pale] };
                    let row = self.put(("sung", n), [L - 8.0, t, R + 8.0, b], Face::Area);
                    if track.seeks {
                        let along = at / track.length;
                        row.does(move |content| {
                            content.shelf.go(along);
                            Then::Stay
                        });
                    }
                    for (at, line) in rows.into_iter().enumerate() {
                        let t = t + 5.0 + at as f32 * tall;
                        self.left(("line of the song", n, at), [L, t, R, t + tall], line, (size, weight, ink));
                    }
                    self.y = b;
                }
            }
            None if known.lyrics.as_ref().is_some_and(|(song, _)| song.title == track.title) => {
                self.nothing(&[say("Chưa ai đăng lời của bài này.", "Nobody has posted lyrics for this song.")]);
            }
            None => self.nothing(&[say("Đang tìm lời.", "Looking for lyrics.")]),
        }
        self.y += 6.0;
        self.small_print(
            say(
                "Từ lrclib.net, music.163.com. Chỉ gửi tên bài, ca sĩ.",
                "lrclib.net, music.163.com. Only the song is sent.",
            ),
            SOFT,
        );
    }

    pub fn waves(&mut self) {
        const TALL: f32 = 84.0;
        let (known, accent) = (self.known, self.accent(1.0));
        let step = (R - L + 14.0) / known.waves.len() as f32;
        let all = columns(&known.waves, L, self.y + TALL / 2.0, TALL, (step - 14.0, step));
        for (n, rect) in all.into_iter().enumerate() {
            self.put(("wave", n), rect, block((step - 14.0) / 2.0, accent));
        }
        self.y += TALL + 10.0;
        let words = known
            .track
            .as_ref()
            .map_or(say("Không có bài nào đang phát", "No song is playing"), |track| &track.title);
        self.middle(("wave song", words), [L, self.y, R, self.y + 22.0], words, (13.0, 600, INK));
        self.y += 28.0;
    }

    pub fn rates(&mut self) {
        self.title(say("Tỷ giá", "Exchange rates"), say("Một đơn vị ra đồng", "One unit in dong"));
        self.prices(&self.known.rates, " ₫", "open.er-api.com");
    }

    pub fn coins(&mut self) {
        self.title(say("Tiền số", "Crypto"), say("So với hôm qua", "Since yesterday"));
        self.prices(&self.known.coins, " $", "coingecko.com");
    }

    fn prices(&mut self, prices: &Prices, unit: &str, from: &str) {
        if prices.list.is_empty() {
            let lost =
                say("Không kết nối được, dock sẽ tự thử lại.", "Could not connect. The dock will try again by itself.");
            self.nothing(&[if prices.lost { lost } else { say("Đang hỏi giá.", "Loading prices.") }]);
            return;
        }
        let list = |sheet: &mut Self, prices: &[Price]| {
            for price in prices {
                let (t, b, key) = (sheet.y, sheet.y + 40.0, ("price", &price.sign));
                sheet.left((key, "sign"), [L, t + 2.0, L + 120.0, t + 21.0], &*price.sign, (13.0, 600, INK));
                sheet.left((key, "name"), [L, t + 19.0, L + 130.0, t + 36.0], told(price.name), (12.0, 400, SOFT));
                let (above, below) = if price.change.is_some() { (t + 1.0, t + 21.0) } else { (t, b - 2.0) };
                let worth = format!("{}{unit}", worth_text(price.worth));
                sheet.right((key, "worth"), [R - 150.0, above, R, below], worth, (15.0, 600, INK));
                if let Some(change) = price.change {
                    let pen = (12.0, 600, if change < 0.0 { HOT } else { RISES });
                    sheet.right((key, "change"), [R - 90.0, t + 19.0, R, t + 36.0], change_text(change), pen);
                }
                sheet.y = b;
            }
        };
        // A long list stands in two halves.
        let (top, half) = (self.y, prices.list.len().div_ceil(if prices.list.len() > 5 { 2 } else { 1 }));
        list(self, &prices.list[..half]);
        if half < prices.list.len() {
            self.beside(top, |sheet| list(sheet, &prices.list[half..]));
        }
        self.y += 4.0;
        let at = hour_text(prices.at, self.known.east);
        let words = if prices.lost {
            says!("Mất mạng, giá lúc {at}", "Offline, prices from {at}")
        } else {
            says!("Lúc {at}, từ {from}", "At {at}, from {from}")
        };
        self.small_print(&words, SOFT);
    }

    /// How much of a stretch of time has passed.
    fn window(&mut self, key: &str, name: String, says: String, passed: f32) {
        let (t, accent) = (self.y, self.accent(1.0));
        self.left((key, "window"), [L, t, L + 160.0, t + 20.0], name, (13.0, 600, INK));
        self.right((key, "window left"), [L + 160.0, t, R, t + 20.0], says, (12.5, 400, SOFT));
        self.put((key, "window groove"), [L, t + 24.0, R, t + 28.0], block(2.0, GROOVE));
        let to = L + ((R - L) * passed.clamp(0.0, 1.0)).max(4.0);
        self.put((key, "window full"), [L, t + 24.0, to, t + 28.0], block(2.0, accent));
        self.y = t + 40.0;
    }

    /// When the tokens of a week come back. Claude Code only writes that down once they were used
    /// up, so until then the user says it once.
    fn week_of_claude(&mut self, used: &Ledger) {
        let (now, east, told) = (self.known.now, self.known.east, self.content.config.widgets.week);
        let at = used.week_resets(told, now as i64);
        if let Some(at) = at {
            let left = at as f64 - now + 59.0;
            let says = match (left / 86_400.0) as u32 {
                0 => says!("còn {}", "{} left", span_text(left)),
                days => says!("còn {days} ngày {} giờ", "{days} d {} h left", (left / 3600.0) as u32 % 24),
            };
            let name = says!("Tuần: hồi {}", "Week: resets {}", super::week_hour(at, east));
            self.window("week", name, says, 1.0 - left as f32 / WEEK as f32);
        }
        if used.knows_week() {
            return;
        }
        if at.is_some() && !self.content.shelf.sets_week {
            self.button('\u{E70F}', say("Sửa giờ hồi của tuần", "Change the weekly reset time"), |content| {
                content.shelf.sets_week = true;
                Then::Stay
            });
            return;
        }
        let (day, hour) = at.map_or((None, 12), |at| {
            let local = at + east;
            (Some((local.div_euclid(86_400) + 3).rem_euclid(7)), local.rem_euclid(86_400) / 3600)
        });
        self.small_print(
            say("Chọn ngày và giờ hồi của tuần, xem trong Claude.", "Pick when your week resets. Claude shows it."),
            SOFT,
        );
        let set = move |day: i64, hour: i64| {
            move |content: &mut Content| {
                content.config.widgets.week = Some(week_at(day, hour.rem_euclid(24), now as i64, east));
                (content.wants.save, content.shelf.sets_week) = (true, true);
                Then::Stay
            }
        };
        let (t, wide) = (self.y, (R - L + 4.0) / 7.0);
        for (n, name) in (1..8).map(weekday_short).enumerate() {
            let (l, on) = (L + n as f32 * wide, day == Some(n as i64));
            let rect = [l, t, l + wide - 4.0, t + 32.0];
            let face = if on { block(9.0, self.accent(0.30)) } else { block(9.0, FILL) };
            self.put(("week day", n), rect, face).does(set(n as i64, hour));
            self.middle(("week day name", n), rect, name, (12.5, if on { 600 } else { 400 }, INK));
        }
        self.y = t + 42.0;
        if let Some(day) = day {
            let (t, b) = (t + 40.0, t + 72.0);
            for (sign, l, by) in [('\u{E738}', R - 118.0, -1), ('\u{E710}', R - 32.0, 1)] {
                let rect = [l, t, l + 32.0, b];
                self.put(("hour", by), rect, block(9.0, FILL)).does(set(day, hour + by));
                self.put(("hour sign", by), rect, symbol(sign, 11.0, INK));
            }
            self.left("hour name", [L, t, R - 124.0, b], say("Lúc", "At"), (13.0, 400, INK));
            self.middle("hour", [R - 86.0, t, R - 32.0, b], format!("{hour}:00"), (13.0, 600, INK));
            self.y = b + 10.0;
        }
    }

    pub fn claude(&mut self) {
        let Some(used) = &self.known.claude else {
            self.title("Claude Code", "");
            self.nothing(&[say("Đang đọc, lần đầu mất vài giây.", "Reading. The first time takes a few seconds.")]);
            return;
        };
        let today = self.known.today();
        let answers = used.day(today).answers;
        let replies = if answers == 1 { "reply" } else { "replies" };
        self.title(say("Claude Code hôm nay", "Claude Code today"), &says!("{answers} lượt", "{answers} {replies}"));
        let left = used.resets(self.known.now as i64).map(|reset| (reset, reset.at as f64 - self.known.now));
        if let Some((reset, left)) = left {
            let hour = hour_text(reset.at as f64, self.known.east);
            let name = says!(
                "5 giờ: hồi lúc {}{hour}",
                "5 hours: resets at {}{hour}",
                if reset.sure { "" } else { say("khoảng ", "about ") }
            );
            // It counts whole minutes, and never says none.
            self.window(
                "5h",
                name,
                says!("còn {}", "{} left", span_text(left + 59.0)),
                1.0 - left as f32 / WINDOW as f32,
            );
        } else {
            self.window("5h", say("5 giờ: còn đủ", "5 hours: full").into(), String::new(), 0.0);
        }
        self.week_of_claude(used);
        self.small_print(
            say("Đếm token từ file trên máy này, không gửi đi.", "Counted from files on this PC. Nothing is sent."),
            SOFT,
        );
        self.beside(14.0, |sheet| sheet.tokens(used, today));
    }

    /// The tokens of the last seven days, and what those of today were for.
    fn tokens(&mut self, used: &Ledger, today: i64) {
        let Used { read, again, wrote, .. } = used.day(today);
        // What was written matters most, and is lost beside what was read again.
        let most = (today - 6..=today).map(|day| used.day(day).wrote).max().unwrap_or(0).max(1) as f32;
        self.week("claude day", |day| used.day(day).wrote as f32 / most);
        for (name, count) in [
            (say("Viết ra", "Written"), wrote),
            (say("Đọc mới", "Read (new)"), read),
            (say("Đọc lại từ bộ nhớ đệm", "Read (from cache)"), again),
        ] {
            self.pair(name, &tokens_text(count));
        }
        let models = used.models(today);
        if !models.is_empty() {
            self.line("models");
        }
        for (model, used) in models.into_iter().take(4) {
            self.pair(&model_name(model), &tokens_text(used.all()));
        }
    }

    pub fn colours(&mut self) {
        let colours = &self.known.things.colours;
        self.title(
            say("Lấy mã màu", "Color picker"),
            if colours.is_empty() { "" } else { say("Bấm để chép", "Click to copy") },
        );
        self.button('\u{EF3C}', say("Chọn một điểm trên màn hình", "Pick a point on the screen"), |_| {
            pick(|colour| {
                later(move |content| colour.into_iter().for_each(|colour| content.keep_colour(colour)));
            });
            Then::Close
        });
        self.y += 6.0;
        if colours.is_empty() {
            self.nothing(&[say("Màu đã lấy sẽ nằm lại ở đây.", "Colors you pick will stay here.")]);
        }
        self.list(|sheet| {
            for kept in colours {
                let (t, b, which, colour) = (sheet.y, sheet.y + 40.0, kept.id, kept.it);
                let key = ("colour", which);
                sheet.put((key, "row"), [L - 4.0, t, R + 4.0, b], block(11.0, FILL)).does(move |content| {
                    content.copy(key, &hex_text(colour));
                    Then::Stay
                });
                let [red, green, blue] = colour.map(|part| f32::from(part) / 255.0);
                let bed = [L + 4.0, t + 7.0, L + 48.0, b - 7.0];
                sheet.put((key, "bed"), bed, block(8.0, [red, green, blue, 1.0]));
                if sheet.known.copied == Some(crate::page::id(key)) {
                    let ink = if is_light(colour) { DEEP } else { INK };
                    sheet.put((key, "copied"), bed, symbol('\u{E73E}', 13.0, ink));
                }
                sheet.left((key, "hex"), [L + 60.0, t, L + 130.0, b], hex_text(colour), (13.0, 600, INK));
                let rgb = text(rgb_text(colour), 12.0, 400, SOFT, 96.0, Align::Left);
                sheet.put((key, "rgb"), [L + 136.0, t, R - 46.0, b], rgb);
                sheet.cross(key, (t, b), move |content| {
                    content.change(|desk| desk.colours.retain(|colour| colour.id != which));
                });
                sheet.y = b + 6.0;
            }
        });
    }
}
