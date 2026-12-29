//! What the clocks, the lists and the switches among the widgets open. Lengths are in units of
//! 1/96 inch.

use dock_core::{
    calc::{Slip, calc, number_text},
    clock::{Countdown, ROUNDS, clock_text, day_text, exact_text, hour_text, passed_text, when_text},
    dates::date_of,
    desk::size_text,
    says,
    speech::{say, told},
    typing::settings,
    widgets::Widget,
};
use dock_render::Align;
use dock_system::{
    actions::{open, show_in_folder},
    files::take_files,
    power::Power,
    stock::Disk,
};

use super::{
    HOT, days_text, is_almost_full,
    large::NOTCH,
    sheet::{Knob, L, R, ROW, Sheet, WIDE},
    speed, volume_signs,
};
use crate::{
    board::broken,
    content::Content,
    menus::open_file,
    page::{FILL, Face, GROOVE, INK, SOFT, Then, block, id, symbol, text},
};

/// Below this many bytes a second nothing stands tall.
const LITTLE: f64 = 100.0 * 1024.0;
/// The user can be reminded again this much later.
const AGAIN: f64 = 600.0;
/// The keys of the calculator.
const KEYS: [&str; 5] = ["C()÷", "789×", "456−", "123+", "%0,="];
/// The one before the parts of a whole, which is a point in English.
const COMMA: char = ',';

/// Why a sum has no result. Nothing while it is only not finished.
fn slip_text(slip: Slip) -> &'static str {
    match slip {
        Slip::Open => "",
        Slip::Unknown => say("Chưa hiểu phép tính này", "This sum is not complete or not understood"),
        Slip::Endless => say("Không tính được", "This cannot be calculated"),
    }
}

impl Sheet<'_> {
    pub fn net(&mut self) {
        let flow = &self.known.flow;
        type Of = fn(&(f64, f64)) -> f64;
        let all: [(&str, &str, Of); 2] =
            [("down", say("Tải xuống", "Download"), |both| both.0), ("up", say("Tải lên", "Upload"), |both| both.1)];
        for (key, name, of) in all {
            let (t, b) = (self.y, self.y + 22.0);
            self.left((key, "name"), [L, t, L + 120.0, b], name, (13.0, 600, INK));
            let now = flow.list.back().map_or(0.0, of);
            self.right((key, "now"), [R - 120.0, t, R, b], speed(now), (13.0, 600, INK));
            self.y = b + 6.0;
            let most = flow.list.iter().map(of).fold(LITTLE, f64::max);
            self.graph(key, flow.list.iter().map(|both| (of(both) / most) as f32), flow.count, 1.0);
        }
        self.y -= 4.0;
        self.line("end");
        self.link('\u{E713}', say("Cài đặt mạng", "Network settings"), "ms-settings:network");
    }

    pub fn disks(&mut self) {
        self.title(say("Ổ đĩa", "Drives"), "");
        let disks = &self.known.disks;
        self.list(|sheet| {
            for disk @ Disk { letter, name, free, all } in disks {
                let (t, key, letter) = (sheet.y, *letter, *letter);
                sheet.area(key, 46.0, move |_| {
                    open(&format!("{letter}:\\"), |_| {});
                    Then::Close
                });
                let name = if name.is_empty() { says!("Ổ {key}", "Drive {key}") } else { format!("{name} ({key}:)") };
                sheet.left((key, "name"), [L, t + 6.0, L + 140.0, t + 26.0], name, (13.0, 600, INK));
                let says = says!("Trống {} / {}", "{} free of {}", size_text(*free as f64), size_text(*all as f64));
                sheet.right((key, "free"), [L + 140.0, t + 6.0, R, t + 26.0], says, (12.0, 400, SOFT));
                let full = 1.0 - *free as f32 / (*all).max(1) as f32;
                sheet.put((key, "groove"), [L, t + 31.0, R, t + 36.0], block(2.5, GROOVE));
                let colour = if is_almost_full(disk) { HOT } else { sheet.accent(1.0) };
                let to = L + ((R - L) * full).max(5.0);
                sheet.put((key, "full"), [L, t + 31.0, to, t + 36.0], block(2.5, colour));
                sheet.y = t + 46.0;
            }
        });
        self.line("end");
        self.link('\u{EDA2}', say("Dọn dẹp ổ đĩa", "Clean up drives"), "ms-settings:storagesense");
    }

    pub fn sound(&mut self) {
        let mix = &self.known.mix;
        if let Some((at, muted)) = self.known.volume {
            let (t, sets) = (self.y, |content: &mut Content, along, _: bool| content.shelf.set_volume(along));
            self.put("mute", [L - 6.0, t, L + 26.0, t + 36.0], Face::Area).does(move |content| {
                content.shelf.mute(!muted);
                Then::Stay
            });
            let sign = volume_signs(Some((at, muted))).0;
            self.level(Knob { key: id("master"), at, step: NOTCH, sets }, sign, if muted { 0.0 } else { at });
            self.y += 6.0;
        }
        self.title(say("Phát ra", "Play through"), "");
        for output in &mix.outputs {
            let chosen = output.id.clone();
            self.choice(("output", &output.id), &output.name, output.on, move |content| {
                content.shelf.choose_output(&chosen);
                Then::Stay
            });
        }
        if mix.outputs.is_empty() {
            self.nothing(&[say("Không có loa hay tai nghe nào.", "No speakers or headphones found.")]);
        }
        self.line("inputs");
        self.title(say("Thu vào", "Record with"), "");
        if let Some(muted) = mix.mic {
            let (t, at) = (self.y, mix.mic_level);
            let sets = |content: &mut Content, along, _: bool| content.shelf.set_mic(along);
            self.put("mute mic", [L - 6.0, t, L + 26.0, t + 36.0], Face::Area).does(move |content| {
                content.shelf.mute_mic(!muted);
                Then::Stay
            });
            let sign = if muted { '\u{EC54}' } else { '\u{E720}' };
            self.level(Knob { key: id("mic"), at, step: NOTCH, sets }, sign, if muted { 0.0 } else { at });
        }
        for input in &mix.inputs {
            let chosen = input.id.clone();
            self.choice(("input", &input.id), &input.name, input.on, move |content| {
                content.shelf.choose_input(&chosen);
                Then::Stay
            });
        }
        if mix.inputs.is_empty() {
            self.nothing(&[say("Không có micro nào.", "No microphone found.")]);
        }
        self.line("voices");
        if mix.voices.is_empty() {
            self.nothing(&[say("Không có app nào đang phát tiếng.", "No app is playing sound.")]);
        }
        self.list(|sheet| {
            for voice in &mix.voices {
                let (t, key, muted, at) = (sheet.y, id(("voice", &voice.exe)), voice.muted, voice.volume);
                let (exe, same) = (voice.exe.clone(), voice.exe.clone());
                sheet.left((key, "name"), [L + 40.0, t + 2.0, R - 50.0, t + 20.0], &*voice.name, (12.0, 400, SOFT));
                let mute = [L - 6.0, t + 16.0, L + 26.0, t + 48.0];
                sheet.put((key, "mute"), mute, Face::Area).does(move |content| {
                    content.shelf.mute_voice(&exe, !muted);
                    Then::Stay
                });
                sheet.y = t + 14.0;
                let sets = move |content: &mut Content, along, _| content.shelf.set_voice(&same, along);
                let sign = volume_signs(Some((at, muted))).0;
                sheet.level(Knob { key, at, step: NOTCH, sets }, sign, if muted { 0.0 } else { at });
                sheet.y = t + 50.0;
            }
        });
        self.line("end");
        self.link('\u{E713}', say("Cài đặt âm thanh", "Sound settings"), "ms-settings:sound");
    }

    pub fn languages(&mut self) {
        const TALL: f32 = 44.0;
        self.title(say("Ngôn ngữ gõ", "Keyboard language"), say("Win + phím cách", "Win + Space"));
        let now = self.known.language();
        if let Some((method, typing)) = self.known.method() {
            let is = method.mode(typing);
            for mode in method.modes {
                let t = self.y;
                self.choice(("mode", mode.sign), told(mode.name), is == Some(mode), move |content| {
                    content.write(method.turned_to(mode, typing));
                    Then::Close
                });
                self.right(("mode sign", mode.sign), [R - 60.0, t, R, self.y], mode.sign, (15.0, 600, INK));
            }
            for switch in method.switches {
                self.choice(("switch", switch.name), told(switch.name), switch.is_on(typing), move |content| {
                    content.write(switch.flipped(typing));
                    Then::Stay
                });
            }
            self.line("languages");
        }
        for (n, one) in self.known.languages.iter().enumerate() {
            let (t, on, chosen) = (self.y, now == Some(one), one.clone());
            self.area(("language", n), TALL, move |content| content.speak(&chosen));
            if on {
                let accent = self.accent(1.0);
                self.put(("language on", n), [L, t, L + 20.0, t + TALL], symbol('\u{E73E}', 13.0, accent));
            }
            let weight = if on { 600 } else { 400 };
            self.left(("language name", n), [L + 32.0, t + 4.0, R - 52.0, t + 23.0], &*one.name, (13.0, weight, INK));
            self.left(("language keys", n), [L + 32.0, t + 22.0, R - 52.0, t + 40.0], &*one.keys, (12.0, 400, SOFT));
            self.right(("language short", n), [R - 52.0, t, R, t + TALL], &*one.short, (13.0, 600, INK));
            self.y = t + TALL;
        }
        self.line("end");
        let layout = self.known.tongue.map_or(0, |tongue| tongue.layout);
        if self.known.method().is_some() && settings(layout) != settings(0) {
            self.link('\u{E765}', say("Cài đặt bộ gõ này", "Settings of this keyboard"), settings(layout));
        }
        self.link('\u{E713}', say("Thêm hoặc bớt bàn phím", "Add or remove keyboards"), settings(0));
    }

    pub fn bin(&mut self) {
        let thrown = self.known.thrown;
        let weight = self.known.weight.filter(|_| thrown > 0).map(|bytes| size_text(bytes as f64));
        let items = if thrown == 1 { "item" } else { "items" };
        self.title(say("Thùng rác", "Recycle Bin"), weight.as_deref().unwrap_or_default());
        self.nothing(&[&if thrown == 0 {
            say("Không có gì trong này.", "Nothing in here.").into()
        } else {
            says!("{thrown} mục", "{thrown} {items}")
        }]);
        self.y -= 4.0;
        self.link('\u{E8DA}', say("Mở thùng rác", "Open Recycle Bin"), "shell:RecycleBinFolder");
        if thrown > 0 {
            self.button('\u{E74D}', say("Dọn sạch thùng rác", "Empty the Recycle Bin"), |content| {
                content.shelf.empty_bin();
                Then::Leave
            });
        }
    }

    pub fn timer(&mut self) {
        let (clock, now) = (self.known.timer, self.known.now);
        let Some(time) = clock.left(now) else {
            const GAP: f32 = 8.0;
            self.title(say("Hẹn giờ", "Timer"), say("phút", "minutes"));
            let wide = (R - L - 2.0 * GAP) / 3.0;
            for (n, minutes) in [1u32, 3, 5, 10, 15, 20, 30, 45, 60].into_iter().enumerate() {
                let (l, t) = (L + (n % 3) as f32 * (wide + GAP), self.y + (n / 3) as f32 * (46.0 + GAP));
                let rect = [l, t, l + wide, t + 46.0];
                self.put(("time", minutes), rect, block(12.0, FILL)).does(move |content| {
                    content.count_down(f64::from(minutes) * 60.0);
                    Then::Stay
                });
                self.middle(("time name", minutes), rect, minutes.to_string(), (17.0, 600, INK));
            }
            self.y += 3.0 * (46.0 + GAP);
            return;
        };
        let over = clock.is_over(now);
        let (words, size, ink) =
            if over { (say("Hết giờ", "Time's up").into(), 36.0, HOT) } else { (clock_text(time), 44.0, INK) };
        self.big(words, size, ink);
        let (middle, accent) = (self.y + 6.0, self.accent(1.0));
        self.put("groove", [L, middle - 2.0, R, middle + 2.0], block(2.0, GROOVE));
        let to = L + ((R - L) * clock.part(now)).max(4.0);
        self.put("way", [L, middle - 2.0, to, middle + 2.0], block(2.0, accent));
        self.y = middle + 14.0;
        let stop = |content: &mut Content| content.touch().timer = Countdown::Off;
        self.rounds(if over {
            [
                ("less", '\u{E72C}', say("1 phút nữa", "1 more min"), |content| content.count_down(60.0)),
                ("stop", '\u{E73E}', say("Xong", "Done"), stop),
                ("more", '\u{E710}', say("5 phút nữa", "5 more min"), |content| content.count_down(300.0)),
            ]
        } else {
            [
                ("stop", '\u{E711}', say("Bỏ", "Cancel"), stop),
                ("hold", if clock.runs() { '\u{F8AE}' } else { '\u{F5B0}' }, "", |content| {
                    let known = content.touch();
                    known.timer.hold(known.now);
                }),
                ("more", '\u{E710}', say("1 phút", "1 min"), |content| {
                    let known = content.touch();
                    known.timer.add(60.0, known.now);
                }),
            ]
        });
    }

    pub fn pomodoro(&mut self) {
        let all = self.known.pomodoro;
        self.middle(("phase", all.phase as u8), [L, self.y, R, self.y + 22.0], all.phase.name(), (14.0, 600, INK));
        self.y += 20.0;
        self.big(clock_text(all.left(self.known.now)), 44.0, INK);
        for n in 0..ROUNDS {
            let x = WIDE / 2.0 + (f32::from(n) - f32::from(ROUNDS - 1) / 2.0) * 18.0;
            let colour = if n < all.done { self.accent(1.0) } else { GROOVE };
            self.put(("round", n), [x - 4.0, self.y + 2.0, x + 4.0, self.y + 10.0], block(4.0, colour));
        }
        self.y += 22.0;
        let (sign, main) = match all.clock {
            Countdown::Off => ('\u{F5B0}', say("Bắt đầu", "Start")),
            Countdown::Runs { .. } => ('\u{F8AE}', say("Dừng", "Pause")),
            Countdown::Rests { .. } => ('\u{F5B0}', say("Tiếp", "Resume")),
        };
        self.rounds([
            ("rest", '\u{E72C}', say("Làm lại", "Start over"), |content| {
                content.touch().pomodoro = Default::default()
            }),
            ("work", sign, main, |content| {
                let known = content.touch();
                known.pomodoro.press(known.now);
            }),
            ("next", '\u{F8AD}', say("Bỏ qua", "Skip"), |content| content.touch().pomodoro.next()),
        ]);
    }

    pub fn tasks(&mut self) {
        let things = &self.known.things;
        let left =
            if things.tasks.is_empty() { String::new() } else { says!("Còn {}", "{} left", things.left_to_do()) };
        self.title(say("Việc cần làm", "To-do"), &left);
        self.entry('\u{E710}', say("Thêm việc, rồi bấm Enter", "Type a task, then press Enter"));
        self.list(|sheet| {
            for task in &things.tasks {
                let (t, b, which) = (sheet.y, sheet.y + 34.0, task.id);
                // It moves when it is done.
                let key = ("task", which);
                sheet.put((key, "row"), [L - 8.0, t, R - 26.0, b], Face::Area).does(move |content| {
                    content.change(|desk| desk.check(which));
                    Then::Stay
                });
                let (sign, ink) = if task.done { ('\u{E73D}', sheet.accent(1.0)) } else { ('\u{E739}', SOFT) };
                sheet.put((key, "check", task.done), [L, t, L + 20.0, b], symbol(sign, 15.0, ink));
                let ink = if task.done { [INK[0], INK[1], INK[2], 0.5] } else { INK };
                let words = text(&*task.text, 13.0, 400, ink, R - L - 62.0, Align::Left);
                sheet.put((key, "text"), [L + 30.0, t, R - 30.0, b], words);
                sheet.cross(key, (t, b), move |content| {
                    content.change(|desk| desk.tasks.retain(|task| task.id != which));
                });
                sheet.y = b;
            }
        });
    }

    pub fn notes(&mut self) {
        let notes = &self.known.things.notes;
        self.title(say("Ghi chú", "Notes"), if notes.is_empty() { "" } else { say("Bấm để chép", "Click to copy") });
        self.entry('\u{E710}', say("Ghi nhanh, rồi bấm Enter", "Type a note, then press Enter"));
        self.list(|sheet| {
            for note in notes {
                let (key, which, words) = (("note", note.id), note.id, note.it.clone());
                let (t, foot) = (sheet.y, sheet.lines(key, note, 3, move |content| content.copy(key, &words)));
                sheet.copied(key, (t, foot + 8.0));
                sheet.cross(key, (t, foot + 8.0), move |content| {
                    content.change(|desk| desk.notes.retain(|note| note.id != which));
                });
                sheet.y = foot + 14.0;
            }
        });
    }

    /// A text on a bed of its own, at most this many lines. Returns where they end; the bed
    /// goes on for 8 more.
    pub fn lines(
        &mut self,
        key: impl std::hash::Hash + Copy,
        words: &str,
        most: usize,
        does: impl Fn(&mut Content) + 'static,
    ) -> f32 {
        let wide = R - L - 54.0;
        let lines = broken(words, wide, most, |text| (self.width)(text, 13.0, 400));
        let (t, foot) = (self.y, self.y + 8.0 + lines.len() as f32 * 18.0);
        self.put((key, "row"), [L - 4.0, t, R + 4.0, foot + 8.0], block(11.0, FILL)).does(move |content| {
            does(content);
            Then::Stay
        });
        for (n, line) in lines.into_iter().enumerate() {
            let t = t + 8.0 + n as f32 * 18.0;
            self.left((key, "line", n), [L + 8.0, t, R - 46.0, t + 18.0], line, (13.0, 400, INK));
        }
        foot
    }

    pub fn files(&mut self) {
        let files = &self.known.things.files;
        self.title(
            say("File tạm", "File shelf"),
            if files.is_empty() { "" } else { say("Kéo ra để dùng", "Drag out to use") },
        );
        if files.is_empty() {
            self.nothing(&[
                say("Kéo file vào dock để đặt ở đây.", "Drag files onto the dock to put them here."),
                say("File vẫn nằm ở chỗ cũ, đây chỉ là lối tắt.", "Files stay where they are. These are shortcuts."),
            ]);
            return;
        }
        self.list(|sheet| {
            for file in files {
                let (t, b, which) = (sheet.y, sheet.y + 44.0, file.id);
                let (key, gone) = (("file", which), sheet.known.missing.contains(file));
                let row = sheet.put((key, "row"), [L - 8.0, t, R - 26.0, b], Face::Area);
                row.carries = Some(vec![file.it.clone()]);
                let (opens, shows) = (file.it.clone(), file.it.clone());
                row.more(move |_| {
                    show_in_folder(&shows.to_string_lossy());
                    Then::Leave
                });
                if !gone {
                    row.does(move |_| {
                        open_file(&opens);
                        Then::Close
                    });
                }
                let sign = if file.extension().is_none() { '\u{E8B7}' } else { '\u{E8A5}' };
                let ink = |alpha: f32| [INK[0], INK[1], INK[2], if gone { alpha * 0.5 } else { alpha }];
                sheet.put((key, "sign"), [L, t, L + 22.0, b], symbol(sign, 17.0, ink(1.0)));
                let name = file.file_name().unwrap_or(file.as_os_str()).to_string_lossy();
                let home = file.parent().map(|home| home.to_string_lossy()).unwrap_or_default();
                let below = if gone { say("Không còn ở chỗ cũ", "No longer where it was").into() } else { home };
                let mut line = |what, t, words, size, weight, ink| {
                    let words = text(words, size, weight, ink, R - L - 64.0, Align::Left);
                    sheet.put((key, what), [L + 32.0, t, R - 30.0, t + if weight == 600 { 19.0 } else { 17.0 }], words);
                };
                line("name", t + 4.0, name, 13.0, 600, ink(1.0));
                line("home", t + 22.0, below, 11.5, 400, ink(0.77));
                sheet.cross(key, (t, b), move |content| {
                    content.change(|desk| desk.files.retain(|file| file.id != which));
                });
                sheet.y = b;
            }
        });
        self.line("end");
        if files.len() > 1 {
            // One row for them all.
            let (key, all) = ("all files", self.content.files_at_hand());
            let (t, b, copies) = (self.y, self.y + ROW, all.clone());
            let name = says!("Cả {} file: kéo ra, hoặc bấm để chép", "All {}: drag out, or click to copy", all.len());
            let row = self.area(key, ROW, move |content| {
                take_files(copies.clone(), false);
                content.touch().copied = Some(id(key));
                Then::Stay
            });
            row.carries = Some(all);
            self.put((key, "sign"), [L, t, L + 20.0, b], symbol('\u{E8C8}', 14.0, INK));
            self.left((key, "name"), [L + 32.0, t, R - 20.0, b], name, (13.0, 400, INK));
            self.copied(key, (t, b));
            self.y = b;
        }
        self.button('\u{E74D}', say("Xóa hết", "Clear all"), |content| {
            content.change(|desk| desk.files.clear());
            Then::Stay
        });
        self.small_print(
            say("Nhấc File tạm khỏi dock để mang đi hết.", "Lift the shelf off the dock to take all of them."),
            SOFT,
        );
    }

    pub fn power(&mut self) {
        let known = self.known;
        self.title(say("Nguồn", "Power"), "");
        let all = [
            (Power::Lock, '\u{E72E}', say("Khóa máy", "Lock"), ""),
            (Power::Sleep, '\u{E708}', say("Ngủ", "Sleep"), ""),
            (
                Power::Restart,
                '\u{E777}',
                say("Khởi động lại", "Restart"),
                say("Bấm lần nữa để khởi động lại", "Click again to restart"),
            ),
            (
                Power::ShutDown,
                '\u{E7E8}',
                say("Tắt máy", "Shut down"),
                say("Bấm lần nữa để tắt máy", "Click again to shut down"),
            ),
        ];
        for (what, sign, name, sure) in all {
            if what != Power::Sleep || known.sleeps {
                let name = if known.asks == Some(what) { sure } else { name };
                self.button(sign, name, move |content| content.power(what));
            }
        }
        self.line("later");
        let put_off = |content: &mut Content, minutes| content.touch().put_off(minutes);
        let Some((at, _)) = known.off else {
            self.small_print(say("Tự tắt máy sau", "Shut down after"), SOFT);
            let all = [
                (say("30 phút", "30 min"), 30),
                (say("1 giờ", "1 hour"), 60),
                (say("2 giờ", "2 hours"), 120),
                (say("4 giờ", "4 hours"), 240),
            ];
            self.tiles(&all.map(|(name, minutes)| (name, Some(minutes))), put_off);
            return;
        };
        let words = says!("Máy sẽ tắt lúc {}", "The PC will shut down at {}", hour_text(at, known.east));
        self.left("off at", [L, self.y, R, self.y + 24.0], words, (14.0, 600, INK));
        self.y += 24.0;
        self.small_print(say("Trước đó 1 phút dock sẽ nhắc bạn.", "The dock will remind you 1 minute before."), SOFT);
        self.tiles(
            &[(say("Lùi 30 phút", "30 min later"), Some(30)), (say("Bỏ hẹn giờ", "Cancel timer"), None)],
            put_off,
        );
    }

    pub fn windows(&mut self) {
        let known = self.known;
        self.title(say("Cửa sổ đang mở", "Open windows"), "");
        if known.windows.is_empty() {
            self.nothing(&[say("Không có cửa sổ nào.", "No windows are open.")]);
        }
        self.list(|sheet| {
            for (window, name) in &known.windows {
                let (window, name) = (*window, if name.is_empty() { say("Không có tên", "No title") } else { name });
                sheet.choice(("window", window), name, known.front == Some(window), move |content| {
                    content.bring(window);
                    Then::Leave
                });
            }
        });
    }

    pub fn stopwatch(&mut self) {
        let watch = &self.known.stopwatch;
        let (time, runs) = (watch.time(self.known.now), watch.runs());
        // Tenths that nobody can read as they fly by would cost ten frames a second.
        self.big(if runs { passed_text(time) } else { exact_text(time) }, 44.0, INK);
        let (lap, sign) = if runs { ('\u{E7C1}', say("Ghi vòng", "Lap")) } else { ('\u{E72C}', say("Xóa", "Clear")) };
        let (press, main) = match (runs, time > 0.0) {
            (true, _) => ('\u{F8AE}', say("Dừng", "Pause")),
            (false, true) => ('\u{F5B0}', say("Tiếp", "Resume")),
            (false, false) => ('\u{F5B0}', say("Bắt đầu", "Start")),
        };
        let copy = if self.known.copied == Some(id("times")) { '\u{E73E}' } else { '\u{E8C8}' };
        self.rounds([
            ("lap", lap, sign, |content| {
                let known = content.touch();
                known.stopwatch.lap(known.now);
                known.copied = None;
            }),
            ("press", press, main, |content| {
                let known = content.touch();
                known.stopwatch.press(known.now);
            }),
            ("copy", copy, say("Chép", "Copy"), |content| {
                let known = content.touch();
                let laps = known.stopwatch.laps.iter().rev().zip(1..);
                let lines: String =
                    laps.map(|(lap, n)| says!("Vòng {n}: {}\n", "Lap {n}: {}\n", exact_text(*lap))).collect();
                let all = exact_text(known.stopwatch.time(known.now));
                content.copy("times", &says!("{lines}Tổng: {all}", "{lines}Total: {all}"));
            }),
        ]);
        if !watch.laps.is_empty() {
            self.line("laps");
        }
        self.list(|sheet| {
            for (n, lap) in watch.laps.iter().enumerate() {
                let (t, b, number) = (sheet.y, sheet.y + 28.0, watch.laps.len() - n);
                sheet.left(
                    ("lap", number),
                    [L, t, L + 120.0, b],
                    says!("Vòng {number}", "Lap {number}"),
                    (13.0, 400, SOFT),
                );
                sheet.right(("lap time", number), [R - 120.0, t, R, b], exact_text(*lap), (13.0, 600, INK));
                sheet.y = b;
            }
        });
    }

    pub fn calc(&mut self) {
        const TALL: f32 = 40.0;
        const GAP: f32 = 6.0;
        let result = calc(self.content.shelf.field.text());
        self.entry('\u{E8EF}', say("1.500.000 x 10%", "1,500,000 x 10%"));
        let (t, b) = (self.y - 4.0, self.y + 42.0);
        let (words, size, weight, ink) = match result {
            Ok(value) => (format!("= {}", number_text(value)), 26.0, 600, INK),
            Err(slip) => (slip_text(slip).into(), 14.0, 400, SOFT),
        };
        if let Ok(value) = result {
            self.put("result row", [L - 8.0, t, R + 8.0, b], Face::Area).does(move |content| {
                content.copy("result", &number_text(value));
                Then::Stay
            });
        }
        if !words.is_empty() {
            self.right(("result", size as i32), [L, t, R, b], words, (size, weight, ink));
        }
        self.y = b + 4.0;
        let wide = (R - L + GAP) / 4.0 - GAP;
        for (row, keys) in KEYS.iter().enumerate() {
            for (n, key) in keys.chars().enumerate() {
                let (l, t) = (L + n as f32 * (wide + GAP), self.y + row as f32 * (TALL + GAP));
                let rect = [l, t, l + wide, t + TALL];
                let digit = key.is_ascii_digit() || key == COMMA;
                let key = if key == COMMA { say(COMMA, '.') } else { key };
                let bed = match key {
                    '=' => self.accent(0.45),
                    _ if digit => [1.0, 1.0, 1.0, 0.13],
                    _ => FILL,
                };
                self.put(("key", key), rect, block(10.0, bed)).does(move |content| content.press_calc(key));
                let pen = (16.0, if digit { 600 } else { 400 }, INK);
                self.middle(("key name", key), rect, key.to_string(), pen);
            }
        }
        self.y += KEYS.len() as f32 * (TALL + GAP) + 2.0;
        let sums = &self.known.sums;
        self.list_within(150.0, |sheet| {
            for sum in sums {
                let (t, b, key, value) = (sheet.y, sheet.y + 30.0, ("sum", sum.id), sum.1);
                sheet.area(key, 30.0, move |content| {
                    content.copy(key, &number_text(value));
                    Then::Stay
                });
                sheet.left((key, "sum"), [L, t, L + 150.0, b], &*sum.0, (12.0, 400, SOFT));
                let words = text(number_text(value), 13.0, 600, INK, R - L - 180.0, Align::Right);
                sheet.put((key, "value"), [L + 158.0, t, R - 22.0, b], words);
                let copied = sheet.known.copied == Some(id(key));
                let (sign, ink) = if copied { ('\u{E73E}', sheet.accent(1.0)) } else { ('\u{E8C8}', SOFT) };
                sheet.put((key, "copy", copied), [R - 16.0, t, R, b], symbol(sign, 12.0, ink));
                sheet.y = b;
            }
        });
    }

    pub fn day_count(&mut self) {
        let (days, today) = (&self.known.things.days, self.known.today());
        self.title(say("Đếm ngày", "Countdown days"), "");
        self.entry('\u{E710}', say("Tên và ngày, rồi bấm Enter", "Name and date, then press Enter"));
        self.example(say(
            "Ví dụ: Tết 6/2/2027, hay sinh nhật mẹ 3/1",
            "Example: New Year 1/1/2027, or mom's birthday Jan 3",
        ));
        self.list(|sheet| {
            // Those that are over come last.
            let (gone, next): (Vec<_>, Vec<_>) = days.iter().partition(|day| day.1 < today);
            for one in next.into_iter().chain(gone.into_iter().rev()) {
                let (t, b, which, day) = (sheet.y, sheet.y + 46.0, one.id, one.1);
                let (key, (year, month, date), over) = (("day", which), date_of(day), day < today);
                let ink = if over { SOFT } else { INK };
                sheet.left((key, "name"), [L, t + 4.0, R - 136.0, t + 24.0], &*one.0, (13.0, 600, ink));
                let date = says!("{}/{year}", "{}, {year}", day_text(month, date));
                sheet.left((key, "date"), [L, t + 23.0, L + 120.0, t + 40.0], date, (12.0, 400, SOFT));
                let pen = (if over { 13.0 } else { 17.0 }, 600, ink);
                sheet.right((key, "left"), [R - 130.0, t, R - 30.0, b], days_text(day - today), pen);
                sheet.cross(key, (t, b), move |content| {
                    content.change(|desk| desk.days.retain(|day| day.id != which));
                });
                sheet.y = b;
            }
        });
    }

    pub fn reminders(&mut self) {
        let known = self.known;
        self.title(say("Nhắc việc", "Reminders"), "");
        self.entry('\u{E710}', say("Giờ và việc, rồi bấm Enter", "Time and what to do, then press Enter"));
        self.example(say(
            "Ví dụ: 14:30 họp, 30p uống nước, mai 8h gọi mẹ",
            "Example: 2:30pm meeting, tomorrow 8am call mom",
        ));
        self.list(|sheet| {
            for one in known.things.to_do() {
                let (t, which, wide) = (sheet.y, one.id, R - L - 34.0);
                let key = ("reminder", which);
                let when = when_text(one.at, known.now, known.east);
                let (when, ink) = if one.rang {
                    (says!("Tới giờ lúc {when}", "It was due at {when}"), HOT)
                } else {
                    (when, SOFT)
                };
                let what = text(&*one.text, 13.0, 600, INK, wide, Align::Left);
                sheet.put((key, "what"), [L, t + 4.0, R - 30.0, t + 24.0], what);
                let when = text(when, 12.0, 400, ink, wide, Align::Left);
                sheet.put((key, "when"), [L, t + 23.0, R - 30.0, t + 40.0], when);
                let drop = move |content: &mut Content| {
                    content.change(|desk| desk.reminders.retain(|one| one.id != which));
                };
                sheet.cross(key, (t, t + 46.0), drop);
                sheet.y = t + 46.0;
                if one.rang {
                    let (half, what) = ((R - L - 8.0) / 2.0, one.text.clone());
                    for (n, name) in [say("Xong", "Done"), say("Nhắc lại sau 10 phút", "Again in 10 minutes")]
                        .into_iter()
                        .enumerate()
                    {
                        let (l, what) = (L + n as f32 * (half + 8.0), what.clone());
                        let rect = [l, sheet.y, l + half, sheet.y + 32.0];
                        sheet.put((key, name), rect, block(10.0, FILL)).does(move |content| {
                            if n == 0 {
                                content.finish_reminder(which);
                            } else {
                                drop(content);
                                let at = content.touch().now + AGAIN;
                                content.change(|desk| desk.add_reminder(what.clone(), at));
                            }
                            Then::Stay
                        });
                        let words = text(name, 12.5, 600, INK, half - 6.0, Align::Middle);
                        sheet.put((key, name, "name"), rect, words);
                    }
                    sheet.y += 40.0;
                }
            }
        });
    }
}

/// Whether the user types something into its page.
pub fn is_typed(widget: Widget) -> bool {
    use Widget::{Calc, Cities, Days, Notes, Reminders, Tasks};
    matches!(widget, Tasks | Notes | Calc | Days | Reminders | Cities)
}
