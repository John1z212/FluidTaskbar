//! The dock's main loop and its hidden main window, which hears about changes to Explorer, the
//! monitors, the wallpaper and the power.

use std::{
    cell::Cell,
    mem::{replace, take},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use dock_core::{
    WindowId,
    apps::{Apps, Ask},
    config::{AltTab, Config, Maximized, WinKeyFor, WinTab},
    dodge::{Dodge, FullScreen, Pointer, covers, pointer},
    flight::Style,
    geometry::{HEIGHT, Rect},
    options::{Behind, Slider, Toggle},
    retry::{backoff, is_hopeless},
    row::ItemKey,
    speech::speak,
    switch::Turn,
    tray::Click,
    widgets::Widget,
};
use dock_system::{
    actions::{close, is_minimised, obeys},
    capture::CaptureEvent,
    com::aside,
    computer::{describe, screens},
    desktops::wallpaper,
    diary::{self, about},
    drop::is_carrying,
    explorer::{Bars, FreeSpace, has_taskbar},
    guard,
    home::{data_dir, fetch_spare, keep_spare, leave_old_folder, moved_pin, own_name, taskbar_backup},
    keys::{self, KeySignal},
    log,
    pins::windows_pins,
    plugged,
    start_apps::{AppsWatch, heard_change, watch_apps},
    state::on_battery,
    swipe::{Touchpad, front_outranks, has_touchpad, watch_swipe},
    taskbar::Taskbar,
    thumbnails,
    toasts::{self, Heard},
    tray::Said,
    watch::Watch,
    window_list::{
        self, Signal, WindowWatch, exists, fills_screen, from_the_top, front, has_screen, process_of, topmost,
    },
};
use windows::{
    Win32::{
        Foundation::{ERROR_ALREADY_EXISTS, GetLastError, HANDLE, HWND, LPARAM, LRESULT, WPARAM},
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx},
            LibraryLoader::GetModuleHandleW,
            Power::{POWERBROADCAST_SETTING, RegisterPowerSettingNotification},
            RemoteDesktop::{NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification},
            SystemServices::GUID_CONSOLE_DISPLAY_STATE,
            Threading::{CreateMutexW, GetCurrentProcess, INFINITE, TerminateProcess},
        },
        UI::{
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::*,
            Shell::ABN_POSCHANGED,
            WindowsAndMessaging::*,
        },
    },
    core::{Owned, PCWSTR, Result, w},
};

use crate::{
    args::Args,
    banners::Banners,
    bar::{Bar, Did, Frame},
    beat::Beat,
    content::{Content, START_TIME, windows_of},
    deck::Table,
    flights::{Flights, Ground, plain},
    grip::Button,
    measure::Recorder,
    news::{self, Due, Dues, News, OnCard, tell},
    page::{Does, Then, id},
    panels::{Panel, PanelNews},
    sources::OWN,
    sources::later,
    switcher::{AroundNow, Stage, TAP, Tray, goes_back},
    tale::{Tale, item},
};

/// Another bar at the edge of the screen changed, or the screen itself.
const WM_SPACE: u32 = WM_APP + 1;
/// Apps were installed or removed.
const WM_APPS: u32 = WM_APP + 2;
/// Which apps there are is read this long after the start and after a change: many come at once.
const APPS_FIRST: Duration = Duration::from_millis(1500);
const APPS: Duration = Duration::from_secs(3);
/// Windows tells of each font by itself, and many come together.
const FONTS: Duration = Duration::from_secs(1);
/// How long the taskbar of Windows is shown for a look.
const PEEK: Duration = Duration::from_secs(10);
/// How often the taskbar and the guard are looked at.
const CHECK: Duration = Duration::from_secs(5);
const READ_AGAIN: Duration = Duration::from_millis(500);
const RENAME: Duration = Duration::from_millis(400);
/// Free space above the bar when windows end there, at 96 dpi.
const GAP: f32 = 8.0;
/// How often to look where the pointer is while the dock is hidden, or called back over a
/// window. A window at the edge of the screen would take clicks from apps, and slow down games.
const LOOK: Duration = Duration::from_millis(80);
/// How often to see whether a window lies over the dock. The one in use tells at once when it
/// moves, but others move as well, and hearing all of them would never let it rest.
const COVER: Duration = Duration::from_secs(1);
/// How often to see whether it is time to ask for a newer version, and the first time: the net
/// may not be there at once when the computer starts.
const UPDATE: Duration = Duration::from_secs(30 * 60);
const UPDATE_FIRST: Duration = Duration::from_secs(20);
const SETTLED: Duration = Duration::from_secs(4);
/// How often the log tells what the dock costs, and the first time.
const STATE: Duration = Duration::from_secs(3600);
const STATE_FIRST: Duration = Duration::from_secs(60);
/// A bar that lived this long counts as working.
const LASTED: Duration = Duration::from_secs(10);
/// How long a hidden dock stays in sight when it calls the user.
const CALL: Duration = Duration::from_secs(8);
/// Who walks along the dock with the keyboard has gone after this long without a key.
const WALK: Duration = Duration::from_secs(8);
/// How often to see whether Alt is still held while the tray is there.
const HOLDS: Duration = Duration::from_millis(100);
/// How often to see whether another bubble has gone, so that the tray can come.
const CLEARS: Duration = Duration::from_millis(15);
/// How long the taskbar of Windows may take to come when somebody signs in.
const TASKBAR_WAIT: Duration = Duration::from_secs(15);
const GUARD_WAIT: Duration = Duration::from_secs(3);
/// How long the dock may take to end.
const ENDS: Duration = Duration::from_secs(3);

type Error = Box<dyn std::error::Error>;

thread_local! {
    /// What the shell sends when a window came or went, and when Explorer started.
    static SHELL: Cell<u32> = const { Cell::new(0) };
    static EXPLORER: Cell<u32> = const { Cell::new(0) };
}

pub fn run(args: Args) -> std::result::Result<(), Error> {
    // SAFETY: Creates a named mutex, owned for the whole run.
    let _single: Owned<HANDLE> = unsafe { Owned::new(CreateMutexW(None, false, &own_name("Local\\taskbar-dock"))?) };
    // SAFETY: Reads the error CreateMutexW just left.
    if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
        return Err("the dock is already running".into());
    }
    let moved = leave_old_folder();
    diary::begin();
    if moved > 0 {
        log!("dock: {moved} files of an older version moved to the folder of now");
    }
    if !args.keep_taskbar {
        wait_for_taskbar();
    }
    // SAFETY: Called once, before the first window; COM stays for the thread's whole life.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)?;
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        EXPLORER.set(RegisterWindowMessageW(w!("TaskbarCreated")));
    }
    let hwnd = window()?;
    news::wake(hwnd);
    // Without these the dock still works, but wakes up while nobody looks.
    // SAFETY: `hwnd` is this thread's own live window.
    unsafe {
        let _ = WTSRegisterSessionNotification(hwnd, NOTIFY_FOR_THIS_SESSION);
        let _ = RegisterPowerSettingNotification(hwnd.into(), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
    }
    let _keys = keys::watch(|signal| tell(News::Key(signal)))?;
    let watch = window_list::watch(hwnd, |signal| tell(News::Window(signal)))?;
    SHELL.set(watch.message);
    let mut host = Host::new(hwnd, args, watch)?;
    let mut result = Ok(());
    while host.turn() {
        if is_hopeless(host.failures) {
            // Better the taskbar of Windows than none. The guard starts the dock again.
            result = Err("the glass cannot be drawn".into());
            break;
        }
    }
    end_in_time(result.is_err());
    keys::take(false);
    host.content.banners = Banners::default();
    if host.replace && !host.over {
        give_back();
    }
    if let Some(recorder) = &host.recorder {
        recorder.save()?;
    }
    drop(host);
    keep_spare();
    log!("dock: ended");
    result
}

/// Windows may start the dock before it has made its taskbar, and then does not yet know how the user
/// has set that one. Without any the dock comes all the same.
fn wait_for_taskbar() {
    let since = Instant::now();
    if has_taskbar() {
        return;
    }
    while !has_taskbar() && since.elapsed() < TASKBAR_WAIT {
        std::thread::sleep(Duration::from_millis(20));
    }
    log!("dock: waited {} ms for the taskbar of Windows", since.elapsed().as_millis());
}

/// The threads that are waited for at the end ask other programs, and one of those may hang. The
/// guard gives everything back that is still taken then.
fn end_in_time(failed: bool) {
    let late = move || {
        std::thread::sleep(ENDS);
        log!("dock: something held up its end");
        // SAFETY: Concerns only this process.
        let _ = unsafe { TerminateProcess(GetCurrentProcess(), failed.into()) };
    };
    let _ = std::thread::Builder::new().name("end".into()).spawn(late);
}

/// Shows the taskbar of Windows again, if it was hidden.
fn give_back() {
    match taskbar_backup().map(|file| Taskbar::new(Bars, file)) {
        Ok(taskbar) if !taskbar.has_backup() => {}
        Ok(taskbar) => match taskbar.restore() {
            Ok(()) => log!("dock: taskbar restored"),
            Err(e) => log!("dock: taskbar not restored: {e}"),
        },
        Err(e) => log!("dock: taskbar not restored: {e}"),
    }
}

/// What this turn of the loop has to do, however many news ask for it.
#[derive(Default)]
struct Todo {
    /// Read which windows there are.
    read: bool,
    marks: bool,
    arrange: bool,
    /// See whether windows lie over the dock.
    cover: bool,
    /// The monitors or the space on them changed.
    moved: bool,
    repainted: bool,
    /// Something on the open panel changed.
    page: bool,
    /// The widgets may know something new.
    widgets: bool,
}

struct Host {
    hwnd: HWND,
    args: Args,
    /// The dock stands in the place of the taskbar.
    replace: bool,
    taskbar: Taskbar<Bars>,
    /// The taskbar has been given back for good.
    over: bool,
    /// The taskbar of Windows is shown for a while.
    peek: bool,
    content: Content,
    /// Only while the glass can be drawn.
    bar: Option<Bar>,
    failures: u32,
    built: Instant,
    flights: Flights,
    /// Windows minimised since the last turn.
    gone: Vec<WindowId>,
    /// The window a held button is about to move, at the last turn.
    held: Option<WindowId>,
    /// Has windows end above the bar.
    space: Option<FreeSpace>,
    recorder: Option<Recorder>,
    tale: Tale,
    /// The screens as the log knows them.
    screens: Arc<Mutex<Vec<String>>>,
    beat: Beat,
    dues: Dues,
    todo: Todo,
    news: Vec<News>,
    watch: WindowWatch,
    _apps: AppsWatch,
    battery: bool,
    locked: bool,
    screen_off: bool,
    full_screen: FullScreen,
    /// Whether an app fills the screen.
    full: bool,
    dodge: Dodge,
    /// Whether some window lies over the place of the dock, and when that was last seen.
    covered: bool,
    checked: Instant,
    looks: Option<Duration>,
    /// The bar slides out of sight, or is there. It `rests` once it cannot be seen.
    leaves: bool,
    rests: bool,
    /// Whether nobody can see the dock.
    away: bool,
    /// Windows as large as the screen fly over it.
    sweeps: bool,
    /// Where the user is who walks along the dock with the keyboard.
    walks: Option<ItemKey>,
    /// What there is to see of a change from window to window besides the tray.
    stage: Stage,
    /// The picture on the tray that a window flies out of, instead of its icon.
    tile: Option<(WindowId, Rect)>,
    /// Has the touchpad open what Win+Tab does, and whether it is to do so now.
    swipe: Option<Watch<Touchpad>>,
    swipes: bool,
    /// Whether the program in front has more rights: the touchpad stays with Windows then.
    outranked: bool,
}

impl Host {
    fn new(hwnd: HWND, args: Args, watch: WindowWatch) -> std::result::Result<Self, Error> {
        log!(
            "dock: FluidTaskbar {} starts, {}",
            env!("CARGO_PKG_VERSION"),
            if args == Args::default() { "as usual".into() } else { format!("{args:?}") }
        );
        fetch_spare();
        let file = data_dir()?.join("config.json");
        match Config::complete(&file) {
            Ok(true) => log!("dock: the settings have what is new in this version"),
            Ok(false) => {}
            Err(e) => log!("dock: the settings stay as the last version wrote them: {e}"),
        }
        let mut config = Config::load(&file);
        for pin in config.pins.iter_mut().flatten() {
            pin.open = moved_pin(&pin.open).unwrap_or_else(|| std::mem::take(&mut pin.open));
        }
        speak(config.speech);
        config.hover = args.hover.unwrap_or(config.hover);
        if args == Args::default() {
            // Somebody has opened it, and no test.
            let first = config.pins.is_none();
            crate::settings::know_start(move |entry| entry.mind(first));
        }
        let tale = Tale::new(&config);
        let apps = Apps::new(config.pins.clone().unwrap_or_else(windows_pins));
        let (replace, now) = (!args.keep_taskbar, Instant::now());
        let mut host = Self {
            hwnd,
            replace,
            taskbar: Taskbar::new(Bars, taskbar_backup()?),
            over: false,
            peek: false,
            content: Content::new(config, apps)?,
            bar: None,
            failures: 0,
            built: now,
            flights: Flights::new(args.stats.is_some()),
            gone: Vec::new(),
            held: None,
            space: replace.then(|| FreeSpace::new(hwnd, WM_SPACE)),
            recorder: args.stats.clone().map(Recorder::new),
            tale,
            screens: Arc::default(),
            beat: Beat::new(),
            dues: Dues::default(),
            todo: Todo { cover: true, ..Todo::default() },
            news: Vec::new(),
            watch,
            _apps: watch_apps(hwnd, WM_APPS),
            battery: on_battery(),
            locked: false,
            screen_off: false,
            full_screen: FullScreen::default(),
            full: false,
            dodge: Dodge::default(),
            covered: false,
            checked: now,
            looks: None,
            leaves: false,
            rests: false,
            away: false,
            sweeps: false,
            walks: None,
            stage: Stage::default(),
            tile: None,
            swipe: (replace && has_touchpad()).then(watch_swipe),
            swipes: false,
            outranked: front_outranks(),
            args,
        };
        if replace {
            host.check_taskbar();
        } else {
            // The last dock may have ended without giving it back.
            give_back();
        }
        log!("dock: started");
        aside("spare", keep_spare);
        aside("computer", || about(&format!("computer: FluidTaskbar {} on {}", env!("CARGO_PKG_VERSION"), describe())));
        host.look_at_screens();
        thumbnails::give_back();
        host.content.want_banners();
        if !host.content.config.options[Toggle::Banners] {
            // As above.
            aside("toasts", toasts::give_back);
        }
        host.build();
        if let Some(front) = host.content.front {
            host.full_screen.front(front, fills_screen(front));
        }
        host.watch.follow(host.content.front);
        let after = |secs: f32| Some(now + Duration::from_secs_f32(secs));
        host.dues.set(Due::Check, Some(now));
        host.dues.set(Due::Apps, Some(now + APPS_FIRST));
        host.dues.set(Due::Clock, Some(now));
        // The checks need not wait.
        let first = if host.args.as_version.is_some() { SETTLED } else { UPDATE_FIRST };
        host.dues.set(Due::Update, Some(now + first));
        host.dues.set(Due::State, Some(now + STATE_FIRST));
        host.dues.set(Due::End, host.args.seconds.map(|s| now + Duration::from_secs(s.into())));
        host.dues.set(Due::Second, after(1.0).filter(|_| host.recorder.is_some()));
        Ok(host)
    }

    /// Sees that the taskbar is hidden and a guard watches.
    fn check_taskbar(&self) {
        if self.replace && !self.over && !self.peek && self.is_guarded() && self.taskbar.needs_repair() {
            match self.taskbar.hide() {
                Ok(()) => log!("dock: taskbar hidden"),
                Err(e) => log!("dock: taskbar not hidden: {e}"),
            }
        }
    }

    /// Shows the taskbar of Windows for a while.
    fn peek(&mut self, on: bool, now: Instant) {
        if !self.replace || self.over || on == replace(&mut self.peek, on) {
            return;
        }
        if on {
            give_back()
        } else {
            self.check_taskbar()
        }
        self.dues.set(Due::Peek, on.then_some(now + PEEK));
        self.keep_free();
    }

    /// Starts a guard if there is none.
    fn is_guarded(&self) -> bool {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let started = guard::is_alive() || {
            guard::start(self.hwnd.0 as isize, &args, GUARD_WAIT)
                .inspect_err(|e| log!("dock: the guard could not start: {e}"))
                .unwrap_or(false)
        };
        if !started {
            log!("dock: no guard, the taskbar stays");
        }
        started
    }

    /// Has windows end above the bar, if the user wants that.
    fn keep_free(&self) {
        if let (Some(space), Some(bar)) = (&self.space, &self.bar) {
            let (_, monitor, scale) = bar.stands_at();
            let config = &self.content.config;
            let height = HEIGHT + config.options[Slider::Edge] + GAP;
            let above = config.maximized == Maximized::Above && !self.peek;
            let height = if above { height } else { 0.0 };
            space.keep(monitor, (height * scale).round() as i32);
        }
    }

    /// Remembers the settings and what is pinned.
    fn save(&mut self) {
        self.content.config.pins = Some(self.content.apps.pins());
        if let Err(e) = data_dir().and_then(|dir| self.content.config.save(&dir.join("config.json"))) {
            log!("dock: the settings could not be saved: {e}");
        }
        aside("spare", keep_spare);
        self.tale.settings(&self.content.config);
    }

    /// Writes down which screens there are, if those are others than before. Asking takes a while.
    fn look_at_screens(&self) {
        let known = self.screens.clone();
        aside("screens", move || {
            let mut known = known.lock().unwrap_or_else(PoisonError::into_inner);
            let now = screens();
            if *known != now {
                // The first time they are told of with the computer.
                if !known.is_empty() {
                    log!("screens: {}", now.join("; "));
                }
                *known = now;
            }
        });
    }

    /// Whether the glass bends the screen behind it, and not only the wallpaper.
    fn is_live(&self) -> bool {
        !self.args.wallpaper
            && match self.content.config.options.behind {
                Behind::Live => true,
                Behind::Saving => !self.battery,
                Behind::Wallpaper => false,
            }
    }

    fn build(&mut self) {
        self.flights.stop();
        let bar = Bar::new(self.replace, self.is_live(), self.args.demo, &mut self.content).and_then(|mut bar| {
            if self.recorder.is_some() {
                bar.measure()?;
            }
            Ok(bar)
        });
        match bar {
            Ok(mut bar) => {
                bar.away(self.away);
                bar.sweep(self.sweeps);
                bar.vanish(self.rests, &mut self.content);
                (self.bar, self.built) = (Some(bar), Instant::now());
                self.keep_free();
                self.dues.set(Due::Picture, Some(self.built + Duration::from_secs(1)));
            }
            Err(e) => self.failed(&e),
        }
    }

    fn failed(&mut self, e: &windows::core::Error) {
        self.flights.stop();
        if self.bar.take().is_some() && self.built.elapsed() > LASTED {
            self.failures = 0;
        }
        // Or the keys would go on belonging to windows that nobody sees.
        if let Err(e) = self.stop_switch() {
            log!("dock: Alt+Tab did not end well: {e}");
        }
        self.stage.stop();
        if self.content.panels.open == Some(Panel::Switch) {
            self.content.panels.close();
        }
        let wait = backoff(self.failures);
        log!("dock: the glass failed, trying again in {} ms: {e}", wait.as_millis());
        self.failures += 1;
        self.dues.set(Due::Build, Some(Instant::now() + wait));
    }

    /// Sleeps until there is something to do. Returns whether it is time for the next frame.
    fn wait(&mut self) -> bool {
        if self.flights.any()
            || self.stage.moves()
            || !self.away && self.bar.as_ref().is_some_and(|bar| bar.wants_frame() || bar.plays())
        {
            self.beat.wait();
            return true;
        }
        let ms = self.dues.next().map_or(INFINITE, |at| {
            at.saturating_duration_since(Instant::now()).as_micros().div_ceil(1000).min(1 << 30) as u32
        });
        // SAFETY: Waits for messages of this thread only.
        unsafe { MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        self.beat.refresh();
        false
    }

    /// Waits for news, answers it and draws. False once the dock should end.
    fn turn(&mut self) -> bool {
        let frame = self.wait();
        messages();
        let now = Instant::now();
        let mut all = std::mem::take(&mut self.news);
        news::take(&mut all);
        for news in all.drain(..) {
            let (what, since) = (news.name(), Instant::now());
            if let Err(e) = self.hear(news, now) {
                self.failed(&e);
            }
            self.tale.did(what, since);
        }
        self.news = all;
        if self.content.wants.quit {
            return false;
        }
        if self.dues.take(Due::End, now) {
            return false;
        }
        let since = Instant::now();
        if let Err(e) = self.ring(now).and_then(|()| self.show(frame, now)) {
            self.failed(&e);
        }
        self.tale.did("the bar", since);
        self.tale.panel(self.content.panels.open.as_ref());
        true
    }

    fn hear(&mut self, news: News, now: Instant) -> Result<()> {
        match news {
            News::Pointer(at) => {
                self.walk(None, now);
                if let Some(bar) = &mut self.bar {
                    bar.pointer = at;
                }
            }
            News::Press(press) => match self.bar.as_mut().and_then(|bar| bar.press(press, &mut self.content)) {
                Some(Did::Click { key, button, ask, x }) => self.click(&key, button, ask, x, now)?,
                Some(Did::Drop(moved)) => {
                    self.todo.arrange = true;
                    if moved {
                        self.save();
                    }
                }
                None => {}
            },
            News::Panel(news) => self.hear_panel(news)?,
            News::Window(signal) => self.follow(signal, now),
            News::Captured(event) => {
                if event != CaptureEvent::Changed {
                    log!("dock: capture {event:?}");
                } else if let Some(recorder) = &mut self.recorder {
                    recorder.picture();
                }
                if let Some(bar) = &mut self.bar {
                    bar.captured(event, &self.content)?;
                }
            }
            News::Key(signal) => match signal {
                KeySignal::Desktop => {
                    self.bar.iter().for_each(Bar::retry_capture);
                    self.stop_switch()?;
                }
                KeySignal::Start => {
                    keys::heard();
                    self.click(&ItemKey::Start, Button::Left, Ask::Plain, 0.0, now)?;
                }
                KeySignal::With(VK_ESCAPE | VK_S | VK_Q, _) => {
                    self.click(&ItemKey::Start, Button::Left, Ask::Plain, 0.0, now)?
                }
                KeySignal::With(VK_D | VK_N, _) => self.click(&ItemKey::Clock, Button::Left, Ask::Plain, 0.0, now)?,
                KeySignal::With(VK_A, _) => self.quick()?,
                KeySignal::With(VK_X, _) => self.click(&ItemKey::Start, Button::Right, Ask::Plain, 0.0, now)?,
                KeySignal::With(VK_T, ask) => {
                    let step = if ask == Ask::New { VK_LEFT } else { VK_RIGHT };
                    self.walk(self.content.next_item(self.walks.as_ref(), step, true), now);
                }
                KeySignal::With(VK_B, _) => {
                    let all = [ItemKey::Drawer, ItemKey::Clock];
                    self.walk(all.into_iter().find(|key| self.content.scene.middle_of(key).is_some()), now);
                }
                // 1 is the first one, 0 the tenth.
                KeySignal::With(digit, ask) => {
                    let n = usize::from((digit.0 - VK_0.0 + 9) % 10);
                    let app = self.content.apps.list().get(n).map(|app| app.key.clone());
                    if let Some(app) = app {
                        let button = if ask == Ask::Menu { Button::Right } else { Button::Left };
                        self.click(&ItemKey::App(app), button, ask, 0.0, now)?;
                    }
                }
                KeySignal::Walk(step) => self.step(step, now)?,
                KeySignal::Switch(turn) => self.switch(turn, now)?,
                KeySignal::Tongue => self.content.shelf.look_at_tongue(),
            },
            News::Icon(name, icon) => {
                if icon.is_none() {
                    log!("icons: there is none, a letter takes its place");
                }
                if let Some(bar) = &mut self.bar {
                    bar.take_icon(&mut self.content, name, icon)?;
                }
            }
            News::Recent(app, list) => {
                if self.content.panels.open == Some(Panel::App(app)) {
                    self.content.panels.recent = list;
                    self.todo.page = true;
                }
            }
            News::Said(window, said) => {
                self.todo.read |= matches!(said, Said::Listed(_));
                if self.content.take_said(window, said) {
                    self.todo.arrange = true;
                    self.todo.page |= matches!(self.content.panels.open, Some(Panel::Windows { .. }));
                }
            }
            News::Toasts(Heard::Own(app)) => {
                self.content.config.frames.insert(app, false);
                self.content.wants.save = true;
            }
            News::Toasts(Heard::Now(toasts)) => {
                self.content.take_toasts(toasts, now);
                self.todo.page |= self.content.panels.open == Some(Panel::Banner);
            }
            News::Start(news) => self.todo.page |= self.content.take_start(news),
            News::Widgets(takes_over) => {
                takes_over(&mut self.content);
                self.todo.widgets = true;
            }
            // The next turn takes it.
            News::Picture => {}
            News::Card(what, at) => return self.hear_card(what, at, now),
            News::Files { bar: on_bar, news } => {
                if let Some((files, x)) = self.bar.as_mut().and_then(|bar| bar.hear_files(on_bar, news))
                    && self.content.leave_files(files, x)
                    && let Some(bar) = &mut self.bar
                {
                    self.todo.widgets = true;
                    bar.open_panel(&mut self.content, Panel::Widget(Widget::Files))?;
                }
            }
            News::Toasts(Heard::Stuck(stuck)) => self.content.banners.stuck = stuck,
            News::Notes(list, fresh) => {
                if !fresh.is_empty() || list.is_none() {
                    log!("notes: {:?} in the list, {} new", list.as_ref().map(Vec::len), fresh.len());
                }
                self.content.take_notes(list);
                self.content.show_notes(&fresh, now);
                self.todo.arrange = true;
                self.todo.page |= matches!(self.content.panels.open, Some(Panel::Notes | Panel::Banner));
            }
            News::Apps => self.dues.set(Due::Apps, Some(now + APPS)),
            News::Fonts => self.dues.set(Due::Fonts, Some(now + FONTS)),
            News::Failed(app) => {
                self.content.failed(&app);
                self.todo.marks = true;
                if let Some(bar) = &mut self.bar {
                    bar.open_panel(&mut self.content, Panel::Failed(app))?;
                }
            }
            News::Locked(on) => {
                log!("dock: {}", if on { "the screen is locked" } else { "the screen is unlocked" });
                self.locked = on;
            }
            News::ScreenOff(on) => {
                log!("dock: the screen is {}", if on { "off" } else { "on" });
                self.screen_off = on;
            }
            News::Power => {
                self.battery = on_battery();
                log!("dock: {}", if self.battery { "on battery" } else { "plugged in" });
                self.content.shelf.look();
                self.todo.widgets = true;
            }
            News::Time => {
                log!("dock: the clock was set, or the computer slept");
                self.dues.set(Due::Clock, Some(now));
            }
            News::Layout => {
                (self.todo.moved, self.todo.cover) = (true, true);
                self.look_at_screens();
            }
            News::Wallpaper => self.todo.repainted = true,
            News::Space => self.space.iter().for_each(FreeSpace::settle),
            News::Explorer => {
                // Others say so as well, to hear of the small icons.
                log!("dock: Explorer started again, or its small icons were asked for");
                self.check_taskbar();
                self.space.iter().for_each(FreeSpace::renew);
                self.swipe.iter().for_each(Watch::look);
            }
            News::Over => self.over = true,
            News::End => self.content.wants.quit = true,
        }
        Ok(())
    }

    /// Goes along the dock with the keyboard, or no longer.
    fn walk(&mut self, to: Option<ItemKey>, now: Instant) {
        if to.is_none() && self.walks.is_none() {
            return;
        }
        keys::walk(to.is_some());
        let stays = if to.is_some() { WALK } else { Duration::ZERO };
        self.dodge.show_for(stays, now);
        self.dues.set(Due::Look, Some(now));
        self.dues.set(Due::Walk, to.as_ref().map(|_| now + WALK));
        if let Some(bar) = &mut self.bar {
            bar.point_at(&self.content, to.as_ref());
        }
        self.walks = to;
    }

    /// Alt and Tab or Windows and Tab, and the keys that follow.
    fn switch(&mut self, turn: Turn, now: Instant) -> Result<()> {
        if let Turn::Begin { .. } | Turn::Spread = turn {
            // Too late: Windows shows its own.
            if !keys::heard_switch() {
                return Ok(());
            }
            self.walk(None, now);
            if let Some(bar) = self.bar.as_mut().filter(|_| self.content.panels.open.is_some()) {
                bar.close_panel(&mut self.content, true)?;
            }
            // Windows tells who is in front only a moment later, and that is too late for
            // somebody who presses the keys again and again.
            if let Some(front) = self.flights.coming().or_else(front) {
                self.content.came_to_front(front);
            }
            let only = self.args.test_windows;
            let (there, wait) = if let Turn::Begin { back } = turn {
                (self.content.begin_switch(back, only), TAP)
            } else {
                self.content.begin_spread(only);
                (true, Duration::ZERO)
            };
            let count = self.content.panels.tray.as_ref().map_or(0, |tray| tray.switch.windows().len());
            log!("switch: {}, {count} windows", if wait.is_zero() { "Win+Tab" } else { "Alt+Tab" });
            if there {
                self.dues.set(Due::Tray, Some(now + wait));
                if let Some(bar) = &self.bar {
                    if self.full {
                        // That window may be one of those that are always on top, too.
                        bar.rise()?;
                    }
                    let (_, monitor, _) = bar.stands_at();
                    self.stage.prepare(bar.device(), bar.lowest(), monitor);
                }
            } else {
                keys::end_switch();
            }
            return Ok(());
        }
        match (turn, &mut self.content.panels.tray) {
            (_, None) => {}
            (Turn::Choose, _) => return self.end_switch(true),
            (Turn::Cancel, _) => return self.end_switch(false),
            (Turn::Close, Some(tray)) => tray.switch.chosen().into_iter().for_each(close),
            (turn, Some(tray)) => {
                let stage = &mut self.stage;
                tray.turn(turn, |way| stage.deck().and_then(|deck| deck.beside(way)));
                self.todo.page |= self.content.panels.open == Some(Panel::Switch);
                // Who goes on wants to see where to.
                self.dues.hurry(Due::Tray, Some(now));
                let back = match turn {
                    Turn::On { back, .. } | Turn::Page { back } => back,
                    Turn::Toward(way) => goes_back(way),
                    _ => false,
                };
                self.deal_page(if back { -1.0 } else { 1.0 })?;
            }
        }
        Ok(())
    }

    /// Shows the tray, or sees whether it is still wanted.
    fn hold_switch(&mut self, now: Instant) -> Result<()> {
        let (Some(tray), Some(bar)) = (&mut self.content.panels.tray, &mut self.bar) else { return Ok(()) };
        let (all, dark, cards) = (tray.shows_all(), tray.darkens(), !tray.is_tray());
        match tray.look_around() {
            AroundNow::Same => {}
            AroundNow::Left => return self.stop_switch(),
            AroundNow::Desktops => {
                (self.todo.read, self.todo.page) = (true, true);
                // The windows of the other one come a little later.
                self.dues.set(Due::ReadAgain, Some(now + READ_AGAIN));
            }
        }
        // The keys say when Alt comes up, but not while a program with more rights is in front.
        let elsewhere = !bar.panel.hovered && self.stage.deck().is_none();
        if !all && !keys::holds_alt() || keys::holds_button() && elsewhere {
            return self.stop_switch();
        }
        let mut next = HOLDS;
        if self.content.panels.open != Some(Panel::Switch) {
            let bubble = &self.content.panels.bubble;
            if bubble.is_on() && bubble.grown().is_none() {
                next = CLEARS;
            } else {
                bar.open_panel(&mut self.content, Panel::Switch)?;
                let (_, monitor, _) = bar.stands_at();
                self.stage.darken(Some(dark), bar.device(), bar.lowest(), monitor);
                if cards {
                    self.deal(0.0);
                }
            }
        }
        self.dues.set(Due::Tray, Some(now + next));
        Ok(())
    }

    /// Lays the cards out anew if others are to be seen now, which come from this side.
    fn deal_page(&mut self, side: f32) -> Result<()> {
        let (Some(tray), Some(bar), Some(deck)) = (&self.content.panels.tray, &mut self.bar, self.stage.deck()) else {
            return Ok(());
        };
        if self.content.panels.open == Some(Panel::Switch) && !deck.has(&tray.switch.windows()[tray.sheet().shown]) {
            // Reads how large they are.
            bar.refresh_panel(&mut self.content)?;
            self.deal(side);
        }
        Ok(())
    }

    /// Lays the windows out as cards, or anew if there are others now.
    fn deal(&mut self, side: f32) {
        let (Some(tray), Some(bar)) = (&self.content.panels.tray, &mut self.bar) else { return };
        let (at, monitor, scale) = bar.stands_at();
        let names = bar.names(&tray.names(&self.content), scale);
        let root = |window: &WindowId| {
            let [l, t, r, b] = bar.icon_at(&self.content, &self.content.item_of(*window)?, false)?.edges();
            Some(((l + r) / 2.0, (t + b) / 2.0))
        };
        let table = Table {
            device: bar.device(),
            under: bar.lowest(),
            // One row less than the screen: Windows would take it for a game.
            place: Rect { b: monitor.b - 1, ..monitor },
            room: Rect { b: at.t, ..monitor },
            scale,
            show: tray.show,
            dyes: self.content.dyes(),
            desktop: wallpaper(),
            order: &from_the_top(&self.content.windows()),
            roots: tray.switch.windows()[tray.sheet().shown].iter().map(root).collect(),
            names,
        };
        self.stage.deal(table, tray, side);
    }

    /// The pointer moved or clicked there while the windows are cards in the air.
    fn hear_card(&mut self, what: OnCard, at: (i32, i32), now: Instant) -> Result<()> {
        if let OnCard::Wheel(far) = what {
            let turn = self.content.panels.tray.as_mut().and_then(|tray| tray.wheel(far));
            return turn.map_or(Ok(()), |turn| self.switch(turn, now));
        }
        let (Some(tray), Some(deck)) = (&mut self.content.panels.tray, self.stage.deck()) else { return Ok(()) };
        let window = deck.window_at(at);
        match (what, deck.crossed_at(at)) {
            (OnCard::Wheel(_), _) => {}
            (OnCard::Look, _) => {
                let was = tray.switch.chosen();
                if deck.look(at).is_some_and(|window| tray.switch.choose(window)) {
                    self.todo.page |= tray.switch.chosen() != was;
                }
            }
            (OnCard::Click, Some(window)) => close(window),
            (OnCard::Close, _) => window.into_iter().for_each(close),
            (OnCard::Click, None) => {
                let there = window.is_some_and(|window| tray.switch.choose(window));
                keys::end_switch();
                return self.end_switch(there);
            }
        }
        Ok(())
    }

    /// The tray goes although Alt may still be held.
    fn stop_switch(&mut self) -> Result<()> {
        keys::end_switch();
        self.end_switch(false)
    }

    /// Whether nobody can see the screen. Otherwise the dock is at most out of the way.
    fn unseen(&self) -> bool {
        self.locked || self.screen_off
    }

    /// Goes to the window that is chosen, or to none.
    fn end_switch(&mut self, choose: bool) -> Result<()> {
        self.dues.set(Due::Tray, None);
        let Some(tray) = self.content.panels.tray.take() else { return Ok(()) };
        log!("switch: {}", if choose { "to the chosen window" } else { "left" });
        // There may be none on this desktop.
        let (window, choose) = (tray.switch.chosen().unwrap_or(0), choose && tray.switch.chosen().is_some());
        let coming = self.flights.coming();
        let still = self.content.scene.calm || self.unseen();
        let mut leaps = false;
        if let Some(bar) = self.bar.as_mut().filter(|_| self.content.panels.open == Some(Panel::Switch)) {
            let tile = bar.part_at(&self.content, id(("switch picture", window)));
            bar.close_panel(&mut self.content, false)?;
            let (_, monitor, _) = bar.stands_at();
            self.stage.darken(None, bar.device(), bar.lowest(), monitor);
            if let Some(deck) = self.stage.deck() {
                let flies = choose && !still && deck.is_out();
                let minimised = is_minimised(window);
                self.tile = deck.place_of(window).filter(|_| flies && minimised).map(|tile| (window, tile));
                let all = from_the_top(&self.content.windows());
                self.stage.leave((flies && !minimised).then_some(window), &all, bar.lowest(), monitor);
                leaps = true;
            }
            // Out of a tray that has hardly begun to grow nothing can be seen to fly.
            let out = self.content.panels.bubble.grown().is_some_and(|grown| grown > 0.5);
            if let Some(tile) = tile.filter(|_| choose && !still && out) {
                if is_minimised(window) {
                    self.tile = Some((window, tile));
                } else if front() != Some(window) {
                    self.content.panels.bubble.lift(id(("switch picture", window)));
                    let all = self.content.windows();
                    self.stage.leap(window, tile, &from_the_top(&all), bar.lowest(), monitor);
                    leaps = true;
                }
            }
        }
        if choose {
            // Whoever is that quick does not wait for the last one to arrive.
            if !leaps {
                self.stage.land();
            }
            self.content.used.came_to_front(window);
            // One that is still on its way there goes back.
            if let Some(other) = coming.filter(|other| *other != window) {
                self.content.wishes.push((other, false));
            }
            if coming != Some(window) {
                self.content.bring(window);
            }
        }
        Ok(())
    }

    /// A key was pressed on the way.
    fn step(&mut self, key: Option<VIRTUAL_KEY>, now: Instant) -> Result<()> {
        let Some(at) = self.walks.clone() else { return Ok(()) };
        match key {
            Some(VK_LEFT | VK_RIGHT | VK_TAB | VK_HOME | VK_END) => {
                self.walk(self.content.next_item(Some(&at), key.unwrap_or_default(), false), now);
                return Ok(());
            }
            _ => self.walk(None, now),
        }
        match (key, &at) {
            (Some(VK_RETURN | VK_SPACE), _) => self.click(&at, Button::Left, Ask::Plain, 0.0, now),
            (Some(VK_APPS), _) => self.click(&at, Button::Right, Ask::Plain, 0.0, now),
            (Some(VK_UP), of) if of.app().is_some() => match &mut self.bar {
                Some(bar) => bar.open_panel(&mut self.content, Panel::Windows { of: of.clone(), passing: false }),
                None => Ok(()),
            },
            _ => Ok(()),
        }
    }

    fn click(&mut self, key: &ItemKey, button: Button, ask: Ask, x: f32, now: Instant) -> Result<()> {
        log!("click: {button:?} on {}", item(key));
        self.content.panels.stop_waiting();
        if let Some(tray) = self.content.panels.tray.as_mut().filter(|tray| tray.shows_all()) {
            // The dock is there meanwhile: an app goes to its window among those that are shown.
            let window = topmost(windows_of(&self.content.apps, key));
            let there = window.is_some_and(|window| tray.switch.choose(window)) && ask == Ask::Plain;
            keys::end_switch();
            let goes = there && button == Button::Left;
            self.end_switch(goes)?;
            if goes {
                return Ok(());
            }
        }
        let panel = match (button, key) {
            (Button::Right, ItemKey::Start) => Some(Panel::Tools),
            (Button::Right, ItemKey::App(app) | ItemKey::Window(app, _)) => {
                let window = topmost(windows_of(&self.content.apps, key)).filter(|_| ask == Ask::New);
                Some(window.map_or_else(|| Panel::App(app.clone()), |id| Panel::Window(app.clone(), id)))
            }
            (Button::Right, ItemKey::Tray(OWN)) => Some(Panel::Own),
            (Button::Right, ItemKey::Tray(small)) if self.content.shelf.known.is_deaf(*small) => {
                Some(Panel::Small(*small))
            }
            (Button::Right, ItemKey::Tray(small)) => {
                self.content.shelf.click_tray(*small, Click::Right);
                None
            }
            (Button::Right, ItemKey::Widget(widget)) => Some(Panel::Menu(*widget)),
            (Button::Right, ItemKey::Update) => Some(Panel::Update),
            (Button::Right, _) => Some(Panel::Dock),
            _ => {
                // A moment later, or it would be too early.
                self.dues.set(Due::Started, Some(now + START_TIME + Duration::from_millis(100)));
                self.content.click(key, if button == Button::Middle { Ask::New } else { ask }, x)
            }
        };
        let Some(bar) = &mut self.bar else { return Ok(()) };
        bar.wake();
        match (panel, &self.content.panels.open) {
            (Some(panel), open) if open.as_ref() != Some(&panel) => bar.open_panel(&mut self.content, panel),
            // A button on the widget itself.
            (None, _) if matches!(key, ItemKey::Widget(_)) => {
                self.todo.widgets = true;
                Ok(())
            }
            // A banner stays, whatever else is clicked.
            (None, Some(Panel::Banner)) => Ok(()),
            // Once more on the same item closes it.
            (panel, Some(_)) => bar.close_panel(&mut self.content, panel.is_some()),
            _ => Ok(()),
        }
    }

    /// The quick settings, wherever their widget is. Once more closes them.
    fn quick(&mut self) -> Result<()> {
        if self.content.panels.tray.is_some() {
            self.stop_switch()?;
        }
        self.content.panels.stop_waiting();
        let (panel, Some(bar)) = (Panel::Widget(Widget::Quick), &mut self.bar) else { return Ok(()) };
        bar.wake();
        self.todo.widgets = true;
        if self.content.panels.open.as_ref() == Some(&panel) {
            return bar.close_panel(&mut self.content, true);
        }
        bar.open_panel(&mut self.content, panel)
    }

    /// The window of the bubble heard something.
    fn hear_panel(&mut self, news: PanelNews) -> Result<()> {
        if let (PanelNews::Pointer(at), Some(bar)) = (news, &mut self.bar) {
            // Also once it is closed, or it would seem to be there in the next one.
            bar.panel.hovered = at.is_some();
        }
        if matches!(news, PanelNews::Key { key: VK_RETURN, .. }) {
            self.show_typed()?;
        }
        self.content.hear_panel(news).map_or(Ok(()), |does| self.act(&does))
    }

    /// Does what was chosen in the bubble.
    fn act(&mut self, does: &Does) -> Result<()> {
        let then = does(&mut self.content);
        (self.todo.page, self.todo.widgets) = (true, true);
        match &mut self.bar {
            Some(bar) if then != Then::Stay => bar.close_panel(&mut self.content, then == Then::Close),
            _ => Ok(()),
        }
    }

    /// What was typed is shown once, after the last letter, or before Enter.
    fn show_typed(&mut self) -> Result<()> {
        if take(&mut self.content.panels.typed)
            && let Some(bar) = &mut self.bar
        {
            bar.refresh_panel(&mut self.content)?;
            self.content.panels.bubble.choose_first();
        }
        Ok(())
    }

    /// Takes care of what the last choices asked for.
    fn settle(&mut self, now: Instant) -> Result<()> {
        if let Some(does) = self.content.panels.slid() {
            self.act(&does)?;
        }
        let wants = take(&mut self.content.wants);
        if wants.save {
            self.save();
            (self.todo.arrange, self.todo.cover, self.todo.read) = (true, true, true);
            // The clock may count the seconds now.
            self.dues.set(Due::Clock, Some(now));
        }
        self.todo.arrange |= wants.arrange;
        if let Some(window) = wants.window
            && let Some(tray) = &mut self.content.panels.tray
        {
            let there = tray.switch.choose(window);
            keys::end_switch();
            self.end_switch(there)?;
        }
        if let Some(bar) = &mut self.bar {
            self.todo.page |= wants.page;
            if wants.look {
                bar.restyle(&mut self.content)?;
            }
            if wants.frame {
                bar.wake();
            }
        }
        if wants.save {
            self.content.want_banners();
            self.keep_free();
        }
        if wants.peek {
            self.peek(true, now);
        }
        if let (Some(tab), Some(bar)) = (wants.settings, &mut self.bar) {
            bar.open_panel(&mut self.content, Panel::Settings)?;
            self.content.go_to(tab, 0);
            bar.refresh_panel(&mut self.content)?;
        }
        self.show_typed()
    }

    /// Something happened to other windows.
    fn follow(&mut self, signal: Signal, now: Instant) {
        self.todo.cover = true;
        match signal {
            // Nothing on the dock looks different.
            Signal::Moved => return,
            Signal::Minimised(id) => {
                self.content.used.put_away(id);
                return self.gone.push(id);
            }
            Signal::Changed => {
                self.todo.read = true;
                self.dues.set(Due::ReadAgain, Some(now + READ_AGAIN));
            }
            Signal::Front(id) => {
                self.walk(None, now);
                let outranked = front_outranks();
                if outranked != self.outranked {
                    log!("dock: the program in front has {} rights", if outranked { "more" } else { "no more" });
                }
                if replace(&mut self.outranked, outranked) {
                    keys::missed();
                }
                self.full_screen.front(id, fills_screen(id));
                self.todo.read |= self.content.came_to_front(id);
            }
            Signal::Renamed(_) => {
                // Some write how far they are there, many times a second.
                if self.content.config.options[Toggle::Titles] {
                    self.dues.hurry(Due::Rename, Some(now + RENAME));
                }
                return;
            }
            Signal::Attention(id) => self.todo.read |= self.content.wants_attention(id),
            Signal::FullScreen(id, fills) => self.full_screen.told(id, fills),
        }
        self.todo.marks = true;
    }

    /// Does what has its time.
    fn ring(&mut self, now: Instant) -> Result<()> {
        if self.dues.take(Due::Check, now) {
            self.dues.set(Due::Check, Some(now + CHECK));
            self.check_taskbar();
            self.todo.cover = true;
        }
        if self.dues.take(Due::State, now) {
            self.dues.set(Due::State, Some(now + STATE));
            self.tale.state();
        }
        if self.dues.take(Due::Second, now) {
            self.dues.set(Due::Second, Some(now + Duration::from_secs(1)));
            self.recorder.iter_mut().for_each(Recorder::tick);
        }
        self.todo.read |= self.dues.take(Due::ReadAgain, now);
        self.todo.marks |= self.dues.take(Due::Started, now);
        self.todo.arrange |= self.dues.take(Due::Rename, now);
        if self.dues.take(Due::Apps, now) {
            self.content.read_start();
        }
        if self.dues.take(Due::Fonts, now) {
            if let Some(bar) = &mut self.bar {
                bar.renew_fonts(&mut self.content)?;
            }
            self.content.fonts_changed();
            (self.todo.arrange, self.todo.page, self.todo.widgets) = (true, true, true);
        }
        if self.dues.take(Due::Tray, now) {
            self.hold_switch(now)?;
        }
        if self.dues.take(Due::Walk, now) {
            self.walk(None, now);
        }
        if self.dues.take(Due::Peek, now) {
            self.peek(false, now);
        }
        if self.dues.take(Due::Clock, now) {
            let minute = self.content.now.minute;
            self.todo.arrange |= self.content.tick();
            self.todo.widgets = true;
            if minute != self.content.now.minute {
                self.content.shelf.minute();
                if self.bar.as_ref().is_some_and(Bar::font_came) {
                    self.dues.set(Due::Fonts, Some(now));
                }
            }
            // How long ago something came changes with the clock, and how long it still takes.
            let counts = matches!(self.content.panels.open, Some(Panel::Notes | Panel::Widget(Widget::Claude)));
            self.todo.page |= minute != self.content.now.minute && counts;
            self.dues.set(Due::Clock, Some(now + self.content.next_tick(self.away)));
        }
        if self.dues.take(Due::Beat, now) {
            self.content.shelf.tick();
            self.todo.widgets = true;
        }
        self.todo.widgets |= self.dues.take(Due::Ring, now);
        if self.dues.take(Due::Update, now) {
            self.dues.set(Due::Update, Some(now + UPDATE));
            let own = (!self.args.test_copy).then(|| env!("CARGO_PKG_VERSION").to_string());
            if let Some(mine) = self.args.as_version.clone().or(own) {
                self.content.look_for_update(mine, now);
            }
        }
        // It is seen to in every turn.
        self.dues.take(Due::Banner, now);
        if self.dues.take(Due::Build, now) {
            self.build();
        }
        if self.dues.take(Due::Picture, now)
            && let Some(bar) = &mut self.bar
        {
            bar.insist(&self.content)?;
        }
        Ok(())
    }

    /// Brings the bar to what is known now, and draws it if it is time for that.
    fn show(&mut self, frame: bool, now: Instant) -> Result<()> {
        self.settle(now)?;
        let (mut todo, mut elsewhere) = (take(&mut self.todo), false);
        if todo.moved && self.bar.as_ref().is_some_and(|bar| !bar.is_well_placed()) {
            log!("dock: another monitor or card is the right one now");
            self.bar = None;
            self.build();
            elsewhere = true;
        }
        if let Some(bar) = self.bar.as_mut().filter(|_| todo.moved || todo.repainted) {
            elsewhere |= bar.relayout(&mut self.content, todo.repainted)?;
            self.keep_free();
        }
        if todo.read {
            self.full_screen.keep(exists);
            self.flights.keep(exists);
        }
        todo.arrange |= todo.read && self.content.read_windows();
        todo.page |= todo.read && matches!(self.content.panels.open, Some(Panel::Windows { .. }));
        if todo.read || todo.marks {
            self.watch.follow(self.content.front);
            self.content.set_marks();
            todo.arrange |= self.content.see_used_app();
        }
        if self.content.panels.tray.is_some() {
            let only = self.args.test_windows;
            let left = !todo.read || self.content.renew_tray(only);
            todo.page |= todo.read && left && self.content.panels.open == Some(Panel::Switch);
            if left && todo.read {
                self.deal_page(0.0)?;
            }
            // Something else took its place, or the screen is locked.
            let shown = self.content.panels.tray.as_ref().is_some_and(Tray::is_shown);
            if !left || shown && self.content.panels.open != Some(Panel::Switch) || self.unseen() {
                self.stop_switch()?;
            }
        }
        // Before the keys: it tells whether an app has the whole screen.
        self.make_room(todo.cover, now)?;
        window_list::mind_whole(self.content.front.filter(|_| self.full));
        let bar = !self.peek && self.bar.is_some();
        let (tests, free) = (self.args.test_windows.is_some(), !self.unseen());
        keys::take((self.replace || tests) && bar && self.content.config.win_key == WinKeyFor::Dock);
        let may = (self.replace || tests) && bar && free;
        let config = &self.content.config;
        keys::take_switch(may && config.alt_tab != AltTab::Windows, may && config.win_tab != WinTab::Windows);
        // Not away for a full screen: the keys go on to Windows there.
        let swipes = bar && config.win_tab != WinTab::Windows && !self.outranked;
        if swipes != replace(&mut self.swipes, swipes) {
            self.swipe.iter().for_each(|swipe| swipe.give(swipes));
        }
        if todo.moved {
            // Everything may lie elsewhere now.
            self.flights.stop();
        }
        if elsewhere {
            // Not each time Windows tells of the work area: nobody lays the cards out again.
            self.stage.stop();
        }
        self.fly(frame);
        let options = &self.content.config.options;
        let speed = (options[Slider::Speed], options[Slider::Switch]);
        if let (Some(tray), Some(deck)) = (&self.content.panels.tray, self.stage.deck()) {
            let shown = tray.sheet().shown;
            deck.follow(&tray.switch.windows()[shown.clone()], tray.switch.at() - shown.start);
        }
        let drawn = self.stage.step(now, self.beat.period(), speed, self.content.scene.calm);
        self.note(drawn);
        // The picture of a larger part of the screen goes first, and that takes another picture.
        let away = self.unseen() || self.rests && self.bar.as_ref().is_none_or(Bar::is_settled);
        let turned = away != replace(&mut self.away, away);
        if turned {
            log!("{}", if away { "dock: nobody looks, the glass rests" } else { "dock: back, the glass goes on" });
            self.dues.set(Due::Clock, Some(now));
            if !away {
                self.content.shelf.back();
            }
        }
        todo.widgets |= todo.marks || todo.read || self.content.sees_others(away);
        if todo.widgets {
            self.mind_widgets(now);
        }
        let live = self.is_live();
        let (Some(bar), content) = (&mut self.bar, &mut self.content) else {
            self.dues.set(Due::Panel, None);
            return Ok(());
        };
        if turned {
            bar.away(away);
        }
        let sweeps = self.stage.any() || content.panels.open == Some(Panel::Switch);
        if sweeps != replace(&mut self.sweeps, sweeps) {
            bar.sweep(sweeps);
        }
        if todo.arrange {
            bar.arrange(content)?;
        }
        if todo.arrange || todo.widgets && bar.follow_widgets(content)? {
            // The bar may be wider now.
            self.todo.cover = true;
        } else if todo.marks {
            bar.wake();
        }
        if content.dye.is_due(content.stain()) {
            bar.wake();
        }
        if todo.page || todo.widgets && content.shows_widgets() {
            bar.refresh_panel(content)?;
        }
        self.dues.set(Due::Banner, content.mind_banners(now, bar.panel.hovered));
        let free = content.panels.open.is_none() || content.panels.open != Some(Panel::Banner) && content.is_called();
        if content.banners.any() && free {
            bar.open_panel(content, Panel::Banner)?;
        } else if content.panels.open == Some(Panel::Banner) && !content.banners.any() {
            bar.close_panel(content, true)?;
        }
        bar.set_live(live, content)?;
        bar.follow_pointer(content)?;
        bar.follow_hover(content, now)?;
        self.dues.set(Due::Panel, content.panels.due());
        let mut drawn = None;
        if frame && !away && bar.wants_frame() {
            drawn = Some(bar.frame(content, self.beat.period())?);
        } else if frame && !away && bar.plays() {
            drawn = Some(bar.play(content, self.beat.period()));
        }
        if let Some(drawn) = drawn {
            self.recorder.iter_mut().for_each(|recorder| recorder.frame(&drawn));
            self.tale.frame(&drawn, self.beat.period());
        }
        // After the last frame, or it would wait until something happens.
        if (away || !bar.wants_frame()) && !self.flights.any() && !self.stage.any() {
            self.flights.tidy(bar.device());
            self.stage.tidy(bar.device());
            if !away {
                bar.tidy(content)?;
            }
            self.tale.rests();
        }
        Ok(())
    }

    /// Counts a frame, if there was one.
    fn note(&mut self, drawn: Option<Frame>) {
        let Some(drawn) = drawn else { return };
        self.recorder.iter_mut().for_each(|recorder| recorder.frame(&drawn));
        self.tale.frame(&drawn, self.beat.period());
    }

    /// Has windows fly into their icons and back.
    fn fly(&mut self, frame: bool) {
        let (wishes, mut gone) = (take(&mut self.content.wishes), take(&mut self.gone));
        // For tests: the windows of the user are left alone.
        gone.retain(|id| self.args.test_windows.is_none_or(|pid| process_of(*id) == pid));
        let held = self.content.held;
        if wishes.is_empty() && gone.is_empty() && held == replace(&mut self.held, held) && !self.flights.any() {
            return;
        }
        let Some(bar) = &self.bar else {
            return wishes.into_iter().for_each(|(window, opening)| plain(window, opening));
        };
        let (content, full_screen) = (&self.content, &self.full_screen);
        let config = &content.config;
        let (_, monitor, scale) = bar.stands_at();
        let icon = |window, opening| {
            // The dock may be out of sight, or will be once this window is gone.
            let others = || content.windows_seen(self.args.test_windows, Some(window));
            let hides = || {
                let seen = others();
                config.maximized == Maximized::Dodge && bar.pieces().iter().any(|piece| covers(&seen, *piece, monitor))
            };
            let tile = self.tile.filter(|(tile, _)| opening && *tile == window).map(|(_, place)| place);
            tile.or_else(|| {
                bar.icon_at(content, &content.item_of(window)?, if opening { self.leaves } else { hides() })
            })
        };
        let ground = Ground {
            device: bar.device(),
            under: bar.lowest(),
            monitor,
            scale,
            style: config.minimised,
            icon: &icon,
            tick: self.beat.last(),
            beat: self.beat.period(),
            speed: config.options[Slider::Speed],
            // One that comes out of its card belongs to the switching.
            fast: if self.tile.is_some() { config.options[Slider::Switch] } else { 1.0 },
        };
        let still = self.peek || self.locked || self.screen_off || content.scene.calm;
        // Nothing flies while an app fills the screen.
        let free = |ids: &[WindowId]| {
            let mut all = [content.front].into_iter().chain(ids.iter().map(|id| Some(*id)));
            config.minimised != Style::Windows
                && !still
                && !all.any(|id| full_screen.is_on(id, has_screen))
                // The effect of Windows cannot be turned off there: there would be two at once.
                && ids.iter().all(|id| obeys(*id))
        };
        for wish in wishes {
            self.flights.ask(&ground, wish, free(&[wish.0]));
        }
        self.flights.prepare(&ground, held, free(held.as_slice()));
        if !gone.is_empty() {
            self.flights.left(&ground, &gone, free(&gone));
        }
        let drawn = self.flights.turn(&ground, frame);
        self.note(drawn);
        // Later it comes out of its icon again.
        self.tile = self.tile.filter(|(window, _)| self.flights.coming() == Some(*window));
        for id in take(&mut self.flights.arrived) {
            if let (Some(key), Some(bar)) = (self.content.item_of(id), &mut self.bar) {
                self.content.scene.nudge(&key);
                bar.wake();
            }
        }
    }

    /// Has the widgets read what they show, and wakes the loop when they need it again.
    fn mind_widgets(&mut self, now: Instant) {
        // Not over a film: there the sound has to do.
        if self.content.mind_widgets(self.away, self.locked || self.screen_off) && !self.full {
            self.dodge.show_for(CALL, now);
            self.dues.set(Due::Look, Some(now));
        }
        let shelf = &self.content.shelf;
        self.dues.hurry(Due::Beat, shelf.next_beat().map(|wait| now + wait));
        // A little late rather than a little early, or it would have to wait twice. After a sleep
        // it comes late, but then the clock is looked at, too.
        let wait = |at: f64| Duration::from_secs_f64((at - shelf.known.now).clamp(0.0, 1e6) + 0.015);
        self.dues.set(Due::Ring, shelf.known.next_ring().map(|at| now + wait(at)));
    }

    /// Gets out of the way of windows, unless the user wants something from the dock.
    fn make_room(&mut self, cover: bool, now: Instant) -> Result<()> {
        let looked = self.dues.take(Due::Look, now);
        let Some(bar) = &mut self.bar else { return Ok(()) };
        let (place, monitor, _) = bar.stands_at();
        let config = &self.content.config;
        let (dodges, hides) = (config.maximized == Maximized::Dodge, config.options[Toggle::HideFull]);
        let full = self.full_screen.is_on(self.content.front, has_screen);
        // Noted also when it ends, or the keys would stay with Windows.
        if full != self.full {
            log!("dock: an app {} the whole screen", if full { "has" } else { "gives back" });
        }
        let begins = !replace(&mut self.full, full) && full;
        // Away from windows every look is for this.
        if cover || looked && (!self.dodge.is_covered() || now - self.checked >= COVER) {
            self.checked = now;
            let seen = self.content.windows_seen(self.args.test_windows, None);
            self.covered = dodges && bar.pieces().iter().any(|piece| covers(&seen, *piece, monitor));
            if let Some(front) = self.content.front {
                self.flights.note(front);
            }
        }
        self.dodge.cover(full && hides || self.covered);
        if looked && self.dodge.is_covered() {
            self.dodge.look(
                seen_pointer().map(|at| at.map_or(Pointer::Elsewhere, |at| pointer(at, place, monitor))),
                full,
                now,
            );
        }
        let looks = if self.dodge.is_covered() { Some(LOOK) } else { dodges.then_some(COVER) };
        let looks = looks.filter(|_| !self.peek && !self.locked && !self.screen_off);
        if looked || looks != self.looks {
            self.looks = looks;
            self.dues.set(Due::Look, looks.map(|every| now + every));
        }
        // The settings stay open while one tries things out, but not over a film.
        if begins && self.content.panels.open == Some(Panel::Settings) {
            bar.close_panel(&mut self.content, false)?;
        }
        // A banner comes up alone while the dock is out of the way.
        let banner = self.content.banners.any() || self.content.panels.bubble.is_on();
        let away = self.peek || self.dodge.is_away() && matches!(self.content.panels.open, None | Some(Panel::Banner));
        if away != self.leaves {
            (self.leaves, self.rests) = (away, false);
            self.content.scene.show(!away);
        } else if away && self.rests && banner {
            self.rests = false;
        } else if away && !self.rests && !banner && self.content.scene.hidden() {
            self.rests = true;
            log!("dock: out of the way");
        } else {
            return Ok(());
        }
        bar.vanish(self.rests, &mut self.content);
        bar.wake();
        Ok(())
    }
}

/// Where the pointer is; `Some(None)` while it is hidden, as while the user types or in games.
/// `None` while a button is held, as while a window is dragged, but for files: those may be
/// on their way to the dock.
fn seen_pointer() -> Option<Option<(i32, i32)>> {
    let mut info = CURSORINFO { cbSize: size_of::<CURSORINFO>() as u32, ..Default::default() };
    // SAFETY: Plain questions; `info` carries its size.
    unsafe {
        let held = [VK_LBUTTON, VK_RBUTTON].iter().any(|key| GetAsyncKeyState(i32::from(key.0)) < 0);
        let shown = GetCursorInfo(&mut info).is_ok() && info.flags == CURSOR_SHOWING;
        (!held || is_carrying()).then_some(shown.then_some((info.ptScreenPos.x, info.ptScreenPos.y)))
    }
}

/// Handles every waiting message.
fn messages() {
    let mut msg = MSG::default();
    // SAFETY: `msg` is valid for every call.
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            // For what is typed in Start.
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn window() -> Result<HWND> {
    // SAFETY: A valid class name and a window procedure that lives as long as the program.
    unsafe {
        let instance = GetModuleHandleW(None)?.into();
        let name = own_name("TaskbarDockHost");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            lpszClassName: PCWSTR(name.as_ptr()),
            ..Default::default()
        });
        // Not a message-only window: those do not hear "TaskbarCreated".
        let style = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        CreateWindowExW(style, &name, w!("FluidTaskbar"), WS_POPUP, 0, 0, 0, 0, None, None, Some(instance), None)
    }
}

extern "system" fn procedure(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let what = wparam.0 as u32;
    let news = match msg {
        WM_APPS => {
            heard_change(wparam.0, lparam.0);
            News::Apps
        }
        WM_SPACE if what == ABN_POSCHANGED => News::Space,
        WM_WTSSESSION_CHANGE if what == WTS_SESSION_LOCK => News::Locked(true),
        WM_WTSSESSION_CHANGE if what == WTS_SESSION_UNLOCK => News::Locked(false),
        WM_POWERBROADCAST if what == PBT_APMPOWERSTATUSCHANGE => News::Power,
        WM_POWERBROADCAST if what == PBT_APMRESUMEAUTOMATIC => {
            tell(News::Power);
            News::Time
        }
        WM_POWERBROADCAST if what == PBT_POWERSETTINGCHANGE => {
            // SAFETY: For this message `lparam` points to such a structure.
            let setting = unsafe { &*(lparam.0 as *const POWERBROADCAST_SETTING) };
            if setting.PowerSetting != GUID_CONSOLE_DISPLAY_STATE {
                return LRESULT(1);
            }
            News::ScreenOff(setting.Data[0] == 0)
        }
        WM_FONTCHANGE => News::Fonts,
        WM_CLIPBOARDUPDATE => {
            later(|content| content.shelf.read_clip());
            return LRESULT(0);
        }
        WM_DEVICECHANGE => {
            // SAFETY: These are the parameters Windows sent.
            if let Some(device) = unsafe { plugged::heard(what, lparam.0) } {
                later(move |content| content.shelf.plugged(device));
            }
            return LRESULT(1);
        }
        WM_TIMECHANGE => News::Time,
        WM_DISPLAYCHANGE | WM_DPICHANGED => News::Layout,
        WM_SETTINGCHANGE if what == SPI_SETWORKAREA.0 => News::Layout,
        WM_SETTINGCHANGE if what == SPI_SETDESKWALLPAPER.0 => News::Wallpaper,
        WM_ENDSESSION if wparam.0 != 0 => {
            log!("dock: Windows is shutting down or signing out");
            // Windows ends the dock once this returns.
            give_back();
            News::Over
        }
        // A message to quit could be taken by a loop of Windows that runs inside a call of the dock.
        WM_CLOSE => News::End,
        _ if msg == EXPLORER.get() && msg != 0 => News::Explorer,
        _ if msg == SHELL.get() && msg != 0 => {
            window_list::heard(wparam.0, lparam.0);
            return LRESULT(0);
        }
        // SAFETY: Passes on exactly what Windows sent.
        _ => return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    };
    tell(news);
    LRESULT(isize::from(msg == WM_POWERBROADCAST))
}
