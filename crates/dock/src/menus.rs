//! The small panels: the menus of the right button, and the windows of an app.

use std::path::PathBuf;

use dock_core::{
    WindowId,
    apps::{App, AppKey},
    clock::Countdown,
    row::ItemKey,
    says,
    speech::{say, told},
    taskband::Button,
    tray::Click,
    widgets::{Place, Widget, Widgets},
};
use dock_render::Align;
use dock_system::{
    actions::{
        close, command, end, obeys, open, open_as_admin, press_thumb, press_windows, run_task, show_in_folder,
        touch_keyboard,
    },
    music::{Cover, Wish},
    recent::{JumpList, Task},
};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{VK_A, VK_D, VK_R, VK_TAB},
    WindowsAndMessaging::{SC_CLOSE, SC_MAXIMIZE, SC_MINIMIZE, SC_MOVE, SC_RESTORE, SC_SIZE},
};

use crate::{
    content::Content,
    page::{Face, INK, LINE, Page, SOFT, Then, block, id, symbol, text},
    panels::Panel,
    sources::OWN,
    widgets::{Known, Small, cover_key},
};

const PAD: f32 = 8.0;
const ROW: f32 = 34.0;
/// Rows of a list that can be seen at once.
const ROWS: usize = 12;
const MENU: f32 = 236.0;
const LIST: f32 = 320.0;
/// The largest picture of a window.
const PICTURE: (f32, f32) = (200.0, 120.0);
/// More windows than this become a list of names.
const PICTURES: usize = 6;
/// How much room a button of the app has under it.
const THUMB: f32 = 32.0;
/// Lies on one that cannot be pressed now.
const VEIL: [f32; 4] = [0.05, 0.11, 0.11, 0.62];

/// A menu, from the top down.
struct Menu {
    page: Page,
    /// Entries so far.
    count: usize,
}

impl Menu {
    fn new(over: ItemKey) -> Self {
        Self { page: Page { size: (MENU, PAD), over: Some(over), ..Page::default() }, count: 0 }
    }

    /// How often the same words stand there already. Words of one name fly from the last page
    /// to their place on the next.
    fn nth(&self, words: &str) -> usize {
        (0..self.count).filter(|nth| self.page.parts.iter().any(|part| part.id == id(("text", words, *nth)))).count()
    }

    fn words(&mut self, words: &str, l: f32, tall: f32, (size, weight, colour): (f32, u16, [f32; 4])) {
        let (r, y, name) = (MENU - PAD - 10.0, self.page.size.1, ("text", words, self.nth(words)));
        self.page.put(name, [l, y, r, y + tall], text(words, size, weight, colour, r - l, Align::Left));
        self.page.size.1 += tall;
        self.count += 1;
    }

    fn title(&mut self, words: &str) {
        self.words(words, PAD + 10.0, 26.0, (12.0, 600, SOFT));
    }

    fn line(&mut self) {
        let y = self.page.size.1;
        self.page.put(("line", self.count), [PAD + 10.0, y + 4.0, MENU - PAD - 10.0, y + 5.0], block(0.0, LINE));
        self.page.size.1 += 9.0;
        self.count += 1;
    }

    fn row(&mut self, sign: char, words: &str, does: impl Fn(&mut Content) -> Then + 'static) {
        let (y, n, nth) = (self.page.size.1, self.count, self.nth(words));
        self.page.put(("row", words, nth), [PAD, y, MENU - PAD, y + ROW], Face::Area).does(does);
        self.page.put(("sign", n, sign), [PAD + 8.0, y, PAD + 28.0, y + ROW], symbol(sign, 14.0, INK));
        self.words(words, PAD + 38.0, ROW, (13.0, 400, INK));
    }

    /// The letter that clicks the last entry.
    fn letter(&mut self, letter: char) {
        let last = self.page.parts.iter_mut().rfind(|part| part.click.is_some());
        last.into_iter().for_each(|part| part.letter = Some(letter));
    }

    fn done(mut self) -> Page {
        self.page.size.1 += PAD;
        self.page
    }
}

/// Opens a file with the app Windows has for it.
pub fn open_file(file: &std::path::Path) {
    open(&file.to_string_lossy(), |_| {});
}

/// What an app offers is at most so many groups of so many each.
const GROUPS: usize = 2;
const EACH: usize = 5;

/// `asks_end`: the user has asked once to end it.
pub fn app_menu(app: &App, JumpList { files: recent, tasks }: &JumpList, asks_end: bool) -> Page {
    let mut menu = Menu::new(ItemKey::App(app.key.clone()));
    let groups: Vec<_> = tasks.chunk_by(|a, b| a.group == b.group).collect();
    let offer = |menu: &mut Menu, tasks: &[Task], sign| {
        for task in tasks {
            let own = task.clone();
            menu.row(sign, &task.name, move |_| {
                run_task(&own, |_| {});
                Then::Close
            });
        }
        menu.line();
    };
    for group in groups.iter().filter(|group| !group[0].group.is_empty()).take(GROUPS) {
        menu.title(&group[0].group);
        offer(&mut menu, &group[..group.len().min(EACH)], '\u{E8A5}');
    }
    if !recent.is_empty() {
        menu.title(say("Gần đây", "Recent"));
        for (name, path) in recent {
            // Files of the same name are told apart by their folders.
            let alone = recent.iter().filter(|(other, _)| other == name).count() == 1;
            let folder = path.parent().and_then(|p| p.file_name()).filter(|_| !alone);
            let name = folder.map_or_else(|| name.clone(), |folder| format!("{name} ({})", folder.to_string_lossy()));
            let path: PathBuf = path.clone();
            menu.row('\u{E8A5}', &name, move |_| {
                open_file(&path);
                Then::Close
            });
        }
        menu.line();
    }
    for group in groups.iter().filter(|group| group[0].group.is_empty()) {
        offer(&mut menu, group, '\u{E945}');
    }
    let key = app.key.clone();
    menu.row(
        '\u{E8A7}',
        if app.windows.is_empty() { say("Mở", "Open") } else { say("Cửa sổ mới", "New window") },
        move |content| {
            content.open_app(&key);
            Then::Close
        },
    );
    if let Some(exe) = app.program() {
        let (admin, folder) = (exe.clone(), exe.clone());
        menu.row('\u{E7EF}', say("Chạy với quyền quản trị", "Run as administrator"), move |_| {
            open_as_admin(&admin);
            Then::Close
        });
        menu.row('\u{E838}', say("Mở vị trí file", "Open file location"), move |_| {
            show_in_folder(&folder);
            Then::Close
        });
    }
    menu.line();
    let (key, pinned) = (app.key.clone(), app.pinned);
    let (sign, words) = if pinned {
        ('\u{E77A}', say("Bỏ ghim khỏi dock", "Unpin from dock"))
    } else {
        ('\u{E718}', say("Ghim vào dock", "Pin to dock"))
    };
    menu.row(sign, words, move |content| {
        content.pin(&key, !pinned);
        Then::Close
    });
    if !app.windows.is_empty() {
        let windows = app.windows.clone();
        menu.row(
            '\u{E711}',
            if windows.len() == 1 { say("Đóng", "Close") } else { say("Đóng tất cả", "Close all") },
            move |_| {
                windows.iter().for_each(|window| close(*window));
                Then::Close
            },
        );
        let explorer = |exe: &String| exe.to_lowercase().ends_with("\\explorer.exe");
        let windows = app.windows.clone();
        // The desktop belongs to Explorer as well. Windows ends no program with more rights for the dock.
        if !app.exe.as_ref().is_some_and(explorer) && windows.iter().any(|window| obeys(*window)) {
            let words = if asks_end {
                say("Mất phần chưa lưu, vẫn tắt?", "Unsaved work is lost. End?")
            } else {
                say("Kết thúc tác vụ", "End task")
            };
            menu.row('\u{E74D}', words, move |content| {
                if !std::mem::replace(&mut content.panels.asks_end, true) {
                    return Then::Stay;
                }
                end(&windows);
                Then::Close
            });
        }
    }
    menu.done()
}

/// What one window can do, as Windows has it behind the icon at its top.
pub fn window_menu(app: &App, window: WindowId, offers: &[u32]) -> Page {
    let mut menu = Menu::new(ItemKey::App(app.key.clone()));
    for (what, sign, words, letter) in [
        (SC_RESTORE, '\u{E923}', say("Khôi phục", "Restore"), 'r'),
        (SC_MOVE, '\u{E7C2}', say("Di chuyển", "Move"), 'm'),
        (SC_SIZE, '\u{E740}', say("Đổi cỡ", "Resize"), 's'),
        (SC_MINIMIZE, '\u{E921}', say("Thu nhỏ", "Minimize"), 'n'),
        (SC_MAXIMIZE, '\u{E922}', say("Phóng to", "Maximize"), 'x'),
        (SC_CLOSE, '\u{E711}', say("Đóng", "Close"), 'c'),
    ] {
        if !offers.contains(&what) {
            continue;
        }
        if what == SC_CLOSE {
            menu.line();
        }
        menu.row(sign, words, move |content| {
            match what {
                // These two fly.
                SC_RESTORE => content.bring(window),
                SC_MINIMIZE => content.wishes.push((window, false)),
                _ => command(window, what),
            }
            Then::Leave
        });
        menu.letter(letter);
    }
    menu.done()
}

/// The menu that Windows has behind its Start button, and with Windows and X. The letters are those
/// of the English Windows: many know them by heart.
pub fn tools_menu() -> Page {
    let mut menu = Menu::new(ItemKey::Start);
    let settings = [
        ('\u{E71D}', say("Ứng dụng đã cài", "Installed apps"), "ms-settings:appsfeatures", 'p'),
        ('\u{E945}', say("Nguồn và pin", "Power & battery"), "ms-settings:powersleep", 'o'),
        ('\u{E839}', say("Kết nối mạng", "Network connections"), "ms-settings:network", 'w'),
        ('\u{E770}', say("Hệ thống", "System"), "ms-settings:about", 'y'),
    ];
    let tools = [
        ('\u{E772}', say("Quản lý thiết bị", "Device Manager"), "devmgmt.msc", 'm'),
        ('\u{EDA2}', say("Quản lý đĩa", "Disk Management"), "diskmgmt.msc", 'k'),
        ('\u{E7F8}', say("Quản lý máy tính", "Computer Management"), "compmgmt.msc", 'g'),
        ('\u{E7BA}', say("Trình xem sự kiện", "Event Viewer"), "eventvwr.msc", 'v'),
    ];
    let usual = [
        ('\u{E9D9}', "Task Manager", "taskmgr.exe", 't'),
        ('\u{E713}', say("Cài đặt Windows", "Windows settings"), "ms-settings:", 'n'),
        ('\u{EC50}', "File Explorer", "explorer.exe", 'e'),
    ];
    let open_all = |menu: &mut Menu, all: &[(char, &str, &'static str, char)]| {
        for &(sign, words, what, letter) in all {
            menu.row(sign, words, move |_| {
                open(what, |_| {});
                Then::Close
            });
            menu.letter(letter);
        }
    };
    menu.row('\u{E7C4}', say("Mọi cửa sổ đang mở", "All open windows"), |_| {
        press_windows(Some(VK_TAB));
        Then::Close
    });
    menu.row('\u{E765}', say("Bàn phím cảm ứng", "Touch keyboard"), |_| {
        touch_keyboard();
        Then::Close
    });
    menu.line();
    menu.row('\u{E756}', "Terminal", |_| {
        // Not every computer has it.
        open("wt.exe", |worked| {
            if !worked {
                open("powershell.exe", |_| {});
            }
        });
        Then::Close
    });
    menu.letter('i');
    menu.row('\u{E7EF}', say("Terminal quyền quản trị", "Terminal (administrator)"), |_| {
        open_as_admin("wt.exe");
        Then::Close
    });
    menu.letter('a');
    menu.line();
    open_all(&mut menu, &usual);
    menu.line();
    menu.row('\u{E756}', say("Chạy", "Run"), |_| {
        press_windows(Some(VK_R));
        Then::Close
    });
    menu.letter('r');
    menu.row('\u{E7E8}', say("Tắt máy, đăng xuất", "Shut down or sign out"), |content| {
        let then = content.open_powers();
        content.start.letters = true;
        then
    });
    menu.letter('u');
    menu.row('\u{E8FC}', say("Hiện desktop", "Show desktop"), |_| {
        press_windows(Some(VK_D));
        Then::Close
    });
    menu.letter('d');
    let (first, tall) = (menu.page.parts.len(), std::mem::replace(&mut menu.page.size.1, PAD));
    open_all(&mut menu, &settings);
    menu.line();
    open_all(&mut menu, &tools);
    // In one column it would be as tall as the screen of many a laptop.
    menu.page.shift(first, MENU);
    menu.page.size = (2.0 * MENU, tall.max(menu.page.size.1));
    menu.done()
}

/// What a widget can do, and then what stands in the menu of the dock.
pub fn widget_menu(widget: Widget, known: &Known, widgets: &Widgets) -> Page {
    use Widget::*;
    let mut menu = Menu::new(ItemKey::Widget(widget));
    menu.title(widget.name());
    fn touch(menu: &mut Menu, sign: char, words: &str, does: fn(&mut Known)) {
        menu.row(sign, words, move |content| {
            does(content.touch());
            Then::Close
        });
    }
    let hold = |runs| {
        if runs { ('\u{F8AE}', say("Tạm dừng", "Pause")) } else { ('\u{F5B0}', say("Chạy tiếp", "Resume")) }
    };
    match widget {
        Timer if known.timer != Countdown::Off => {
            let (sign, words) = hold(known.timer.runs());
            touch(&mut menu, sign, words, |known| known.timer.hold(known.now));
            touch(&mut menu, '\u{E711}', say("Bỏ hẹn giờ", "Cancel timer"), |known| known.timer = Countdown::Off);
        }
        Timer => {
            for minutes in [5, 15, 25] {
                menu.row('\u{ECC5}', &says!("Đặt {minutes} phút", "Set {minutes} minutes"), move |content| {
                    content.count_down(f64::from(minutes) * 60.0);
                    Then::Close
                });
            }
        }
        Pomodoro => {
            let new = known.pomodoro.clock == Countdown::Off;
            let (sign, words) =
                if new { ('\u{F5B0}', say("Bắt đầu", "Start")) } else { hold(known.pomodoro.clock.runs()) };
            touch(&mut menu, sign, words, |known| known.pomodoro.press(known.now));
            touch(&mut menu, '\u{F8AD}', say("Bỏ qua", "Skip"), |known| known.pomodoro.next());
            touch(&mut menu, '\u{E72C}', say("Làm lại", "Start over"), |known| known.pomodoro = Default::default());
        }
        Stopwatch => {
            let new = known.stopwatch.time(known.now) == 0.0;
            let (sign, words) =
                if new { ('\u{F5B0}', say("Bắt đầu", "Start")) } else { hold(known.stopwatch.runs()) };
            touch(&mut menu, sign, words, |known| known.stopwatch.press(known.now));
            if !new {
                touch(&mut menu, '\u{E72C}', say("Về 0", "Reset to 0"), |known| known.stopwatch = Default::default());
            }
        }
        Power if known.off.is_some() => {
            touch(&mut menu, '\u{E711}', say("Bỏ hẹn tắt máy", "Cancel shutdown"), |known| known.off = None)
        }
        Music if known.track.is_some() => {
            for (sign, words, wish) in [
                ('\u{E768}', say("Phát hoặc dừng", "Play or pause"), || Wish::PlayPause),
                ('\u{E893}', say("Bài sau", "Next song"), || Wish::Next),
                ('\u{E892}', say("Bài trước", "Previous song"), || Wish::Previous),
            ] as [(char, &str, fn() -> Wish); 3]
            {
                menu.row(sign, words, move |content| {
                    content.shelf.ask_music(wish());
                    Then::Close
                });
            }
        }
        Weather => menu.row('\u{E7B7}', say("Đổi nơi xem thời tiết", "Change weather location"), Content::find_city),
        Language => {
            let (method, typing) = known.method().map_or((None, Default::default()), |(it, now)| (Some(it), now));
            for mode in method.into_iter().flat_map(|method| method.modes) {
                let is = method.and_then(|method| method.mode(typing)) == Some(mode);
                let words = format!("{}   {}", mode.sign, told(mode.name));
                menu.row(if is { '\u{E73E}' } else { ' ' }, &words, move |content| {
                    if let Some(method) = method {
                        content.write(method.turned_to(mode, typing));
                    }
                    Then::Close
                });
            }
        }
        _ => {}
    }
    let windows = match widget {
        Quick => Some((say("Cài đặt âm thanh", "Sound settings"), "ms-settings:sound")),
        Net => Some((say("Cài đặt mạng", "Network settings"), "ms-settings:network")),
        Disks => Some((say("Cài đặt lưu trữ", "Storage settings"), "ms-settings:storagesense")),
        Bin => Some((say("Mở thùng rác", "Open Recycle Bin"), "shell:RecycleBinFolder")),
        Language => Some((say("Ngôn ngữ và bàn phím", "Language and keyboard"), "ms-settings:regionlanguage")),
        Devices => Some((say("Bluetooth và thiết bị", "Bluetooth & devices"), "ms-settings:bluetooth")),
        Power => Some((say("Nguồn và pin", "Power & battery"), "ms-settings:powersleep")),
        InUse => Some((say("Quyền riêng tư", "Privacy"), "ms-settings:privacy")),
        _ => None,
    };
    if let Some((words, what)) = windows {
        menu.row('\u{E713}', words, move |_| {
            open(what, |_| {});
            Then::Close
        });
    }
    let to = |menu: &mut Menu, sign: char, words: &str, place: Place| {
        menu.row(sign, words, move |content| {
            content.config.widgets.put(widget, place);
            (content.wants.save, content.wants.look) = (true, true);
            Then::Close
        });
    };
    if widget.only_calls() {
        return common(menu);
    }
    if widgets.place(widget) == Place::Dock {
        to(&mut menu, '\u{E70D}', say("Chuyển vào kho", "Move to Widgets"), Place::Drawer);
    }
    to(&mut menu, '\u{E738}', say("Tắt tiện ích này", "Turn off this widget"), Place::Off);
    menu.row('\u{E70F}', say("Chọn tiện ích", "Choose widgets"), move |content| content.open_settings_of(widget));
    menu.line();
    common(menu)
}

pub fn dock_menu() -> Page {
    common(Menu::new(ItemKey::Clock))
}

/// What to do about a newer version of the dock. `can`: the dock can fetch it by itself.
pub fn update_menu(version: &str, can: bool) -> Page {
    let mut menu = Menu::new(ItemKey::Update);
    menu.title(&format!("FluidTaskbar {version}"));
    if can {
        menu.row('\u{E896}', say("Cập nhật ngay", "Update now"), Content::get_update);
    }
    menu.row('\u{E8A7}', say("Xem bản mới", "See what's new"), Content::see_update);
    menu.line();
    menu.row('\u{E893}', say("Bỏ qua bản này", "Skip this version"), Content::skip_update);
    menu.row('\u{ED1A}', say("Tắt tới khi mở lại dock", "Hide until next start"), Content::hide_update);
    menu.done()
}

/// What the small icon of the dock offers: the shortest way out.
pub fn own_menu(known: &Known) -> Page {
    let kept = known.small(OWN).is_some_and(|small| small.kept);
    let mut menu = Menu::new(if kept { ItemKey::Tray(OWN) } else { ItemKey::Drawer });
    menu.title("FluidTaskbar");
    menu.row('\u{E713}', say("Cài đặt dock", "Dock settings"), Content::open_settings);
    menu.line();
    leave(&mut menu);
    menu.done()
}

/// For a small icon whose program does not hear of clicks, what the menu of such a program is
/// mostly opened for.
pub fn small_menu(small: &Small, asks_end: bool) -> Page {
    let key = small.entry.key;
    let mut menu = Menu::new(if small.kept { ItemKey::Tray(key) } else { ItemKey::Drawer });
    menu.title(&small.says().0);
    menu.row('\u{E8A7}', say("Mở app", "Open app"), move |content| {
        content.shelf.click_tray(key, Click::Left);
        Then::Close
    });
    if small.kept {
        menu.row('\u{E77A}', say("Bỏ khỏi dock", "Take off the dock"), move |content| {
            content.keep_small(key, false);
            Then::Close
        });
    } else {
        menu.row('\u{ED1A}', say("Ẩn icon này", "Hide this icon"), move |content| {
            content.hide_small(key, true);
            content.panels.open = Some(Panel::Drawer);
            Then::Stay
        });
    }
    let window = small.entry.window as isize;
    // As in the menu of an app.
    if !small.program.starts_with("explorer.exe") && obeys(window) {
        menu.line();
        let words = if asks_end {
            say("Mất phần chưa lưu, vẫn tắt?", "Unsaved work is lost. End?")
        } else {
            say("Kết thúc tác vụ", "End task")
        };
        menu.row('\u{E74D}', words, move |content| {
            if !std::mem::replace(&mut content.panels.asks_end, true) {
                return Then::Stay;
            }
            end(&[window]);
            Then::Close
        });
    }
    menu.done()
}

fn leave(menu: &mut Menu) {
    menu.row('\u{E7E8}', say("Thoát dock", "Quit dock"), |content| {
        content.wants.quit = true;
        Then::Close
    });
}

/// The dock itself.
fn common(mut menu: Menu) -> Page {
    menu.row('\u{E9E9}', say("Cài đặt nhanh", "Quick settings"), |_| {
        press_windows(Some(VK_A));
        Then::Close
    });
    menu.row('\u{E9D9}', "Task Manager", |_| {
        open("taskmgr.exe", |_| {});
        Then::Close
    });
    menu.row('\u{E8FC}', say("Hiện desktop", "Show desktop"), |_| {
        press_windows(Some(VK_D));
        Then::Close
    });
    menu.line();
    menu.row('\u{E713}', say("Cài đặt dock", "Dock settings"), Content::open_settings);
    menu.line();
    menu.row('\u{E90E}', say("Hiện taskbar gốc 10 giây", "Windows taskbar for 10 sec"), |content| {
        content.wants.peek = true;
        Then::Close
    });
    leave(&mut menu);
    menu.done()
}

/// Tells that an app could not be opened. `pinned`: its icon can be taken off the dock.
pub fn failed_menu(name: &str, over: ItemKey, pinned: bool) -> Page {
    let app = if let ItemKey::App(app) = &over { Some(app.clone()) } else { None };
    let mut menu = Menu::new(over);
    menu.title(&says!("Không mở được {name}", "Could not open {name}"));
    if let Some(app) = app.filter(|_| pinned) {
        menu.row('\u{E77A}', say("Bỏ ghim khỏi dock", "Unpin from dock"), move |content| {
            content.pin(&app, false);
            Then::Close
        });
    }
    menu.row('\u{E711}', say("Để sau", "Not now"), |_| Then::Close);
    menu.done()
}

/// A window of an app as the bubble shows it.
pub struct WindowLook {
    pub id: WindowId,
    pub title: String,
    /// How wide and tall its picture is. `None` if Windows has none, as for a window that was
    /// minimised all along.
    pub size: Option<(f32, f32)>,
    /// What the app offers under it.
    pub buttons: Vec<Button<Cover>>,
}

pub fn windows_page(app: &App, over: ItemKey, windows: &[WindowLook]) -> Page {
    let mut page = Page { over: Some(over), ..Page::default() };
    let icon = || Face::Icon(app.key.clone());
    let list = windows.len() > PICTURES;
    let (wide, mut tall) = if list { (LIST - 2.0 * PAD, ROW) } else { (PICTURE.0 + 2.0 * PAD, PICTURE.1 + 42.0) };
    let buttons = |window: &WindowLook| {
        let there = |button: &&Button<Cover>| button.is_there() && button.picture.is_some();
        window.buttons.iter().filter(there).cloned().collect::<Vec<_>>()
    };
    if !list && windows.iter().any(|window| !buttons(window).is_empty()) {
        tall += THUMB;
    }
    for (n, window) in windows.iter().enumerate() {
        let at = n as f32;
        let (l, t) = if list { (PAD, PAD + at * ROW) } else { (PAD + at * wide, PAD) };
        let (r, id) = (l + wide, window.id);
        let app: AppKey = app.key.clone();
        page.put(("tile", id), [l, t, r, t + tall], Face::Area)
            .does(move |content| {
                content.bring(id);
                Then::Leave
            })
            .more(move |content| {
                content.panels.open = Some(Panel::Window(app.clone(), id));
                Then::Stay
            });
        let title = |size, l: f32, r: f32| text(&window.title, size, 400, INK, r - l, Align::Left);
        if list {
            page.put(("picture", id), [l + 8.0, t + 8.0, l + 26.0, t + 26.0], icon());
            page.put(("title", id), [l + 38.0, t, r - 46.0, t + ROW], title(13.0, l + 38.0, r - 46.0));
        } else {
            page.put(("title", id), [l + PAD, t + 4.0, r - 34.0, t + 30.0], title(12.0, l + PAD, r - 38.0));
        }
        let cross = [r - 32.0, t + 4.0, if list { r - 4.0 } else { r - 6.0 }, t + 30.0];
        page.put(("close", id), cross, symbol('\u{E711}', 10.0, SOFT)).does(move |_| {
            close(id);
            // The others can still be seen.
            Then::Stay
        });
        if !list {
            let (face, (w, h)) = match window.size {
                Some((w, h)) if w > 0.0 && h > 0.0 => {
                    let fit = (PICTURE.0 / w).min(PICTURE.1 / h).min(1.0);
                    (Face::Window(id), (w * fit, h * fit))
                }
                _ => (icon(), (48.0, 48.0)),
            };
            let (x, y) = (l + wide / 2.0, t + 30.0 + PAD / 2.0 + PICTURE.1 / 2.0);
            page.put(("picture", id), [x - w / 2.0, y - h / 2.0, x + w / 2.0, y + h / 2.0], face);
            let buttons = buttons(window);
            let (mut x, y) = (x - buttons.len() as f32 * THUMB / 2.0, t + tall - THUMB - 2.0);
            for button in buttons {
                let place = [x, y, x + THUMB, y + THUMB - 2.0];
                let (part, dismisses) = (button.id, button.dismisses());
                if button.is_on() {
                    page.put(("thumb", id, part), place, Face::Area).does(move |_| {
                        press_thumb(id, part);
                        if dismisses { Then::Leave } else { Then::Stay }
                    });
                }
                let icon = [x + 8.0, y + 7.0, x + 24.0, y + 23.0];
                let look = button.picture.as_ref().map_or(Face::Area, |picture| Face::Picture(cover_key(picture)));
                page.put(("thumb picture", id, part), icon, look);
                if !button.is_on() {
                    page.put(("thumb veil", id, part), icon, block(3.0, VEIL));
                }
                x += THUMB;
            }
        }
    }
    let count = windows.len();
    if list {
        let (whole, seen) = (count as f32 * ROW, count.min(ROWS) as f32 * ROW);
        page.size = (LIST, seen + 2.0 * PAD);
        if count > ROWS {
            page.scroll(0, 0, [0.0, PAD, LIST, PAD + seen], whole);
        }
    } else {
        page.size = (2.0 * PAD + wide * count.max(1) as f32, 2.0 * PAD + tall);
    }
    page
}
