//! What the keyboard writes in the window in front, and whether Windows is light or dark.

use std::{
    mem::size_of,
    sync::{
        Arc,
        atomic::{AtomicIsize, Ordering::Relaxed},
    },
    time::Duration,
};

use dock_core::{
    WindowId,
    typing::{Typing, method},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME2, LOCALE_SLOCALIZEDDISPLAYNAME},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::{
                HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, REG_DWORD, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegGetValueW,
                RegSetKeyValueW,
            },
        },
        UI::{
            Input::{
                Ime::{IMC_SETCONVERSIONMODE, IMC_SETOPENSTATUS, ImmGetDefaultIMEWnd},
                KeyboardAndMouse::{GetKeyboardLayout, HKL},
            },
            Shell::SHLoadIndirectString,
            TextServices::*,
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, Result, w},
};

use crate::{
    com::{aside, with_com},
    log,
    watch::Watch,
    window_list::hwnd,
};

/// A keyboard or an input method the user has set up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    /// As Windows counts them. Input methods of one language share it.
    pub layout: isize,
    /// Such as "ENG".
    pub short: String,
    pub name: String,
    /// What the keys are called, such as "US" or "Microsoft Pinyin".
    pub keys: String,
    /// `None` for a plain keyboard.
    pub method: Option<(GUID, GUID)>,
    /// The one Windows takes when it turns to this language.
    pub usual: bool,
}

fn text(locale: u32, what: u32) -> String {
    let mut text = [0; 128];
    // SAFETY: A valid output of the size given.
    let len = unsafe { GetLocaleInfoW(locale, what, Some(&mut text)) };
    String::from_utf16_lossy(&text[..(len.max(1) - 1) as usize])
}

/// What Windows calls the keys of a plain keyboard.
fn keys_of(layout: isize) -> Option<String> {
    let (language, keys) = (layout as u32 & 0xFFFF, layout as u32 >> 16);
    // shortcut: the few keyboards that Windows numbers on its own (F…) stay without a name;
    // their number would have to be looked for among all of them.
    let id = if keys == 0 { language } else { Some(keys).filter(|keys| keys & 0xF000 != 0xF000)? };
    let key = HSTRING::from(format!("SYSTEM\\CurrentControlSet\\Control\\Keyboard Layouts\\{id:08X}"));
    let (mut says, mut size) = ([0u16; 256], 512);
    let into = Some(says.as_mut_ptr().cast());
    // SAFETY: Valid outputs of the sizes given, and what is read ends with a zero.
    unsafe {
        let name = w!("Layout Display Name");
        RegGetValueW(HKEY_LOCAL_MACHINE, &key, name, RRF_RT_REG_SZ, None, into, Some(&mut size)).ok().ok()?;
        let mut name = [0; 256];
        SHLoadIndirectString(PCWSTR(says.as_ptr()), &mut name, None).ok()?;
        PCWSTR(name.as_ptr()).to_string().ok()
    }
}

fn profiles() -> Result<ITfInputProcessorProfiles> {
    // SAFETY: Only makes the object.
    unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER) }
}

fn read_languages() -> Result<Vec<Language>> {
    let (profiles, mut found) = (profiles()?, Vec::new());
    // SAFETY: Plain COM calls with places that live as long as they run.
    unsafe {
        let all = profiles.cast::<ITfInputProcessorProfileMgr>()?.EnumProfiles(0)?;
        loop {
            let (mut one, mut count) = ([TF_INPUTPROCESSORPROFILE::default()], 0);
            if all.Next(&mut one, &mut count).is_err() || count == 0 {
                return Ok(found);
            }
            let [one] = one;
            if one.catid != GUID_TFCAT_TIP_KEYBOARD || one.dwFlags & TF_IPP_FLAG_ENABLED == 0 {
                continue;
            }
            let (id, locale) = ((one.clsid, one.guidProfile), u32::from(one.langid));
            let is_method = one.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR;
            let layout = [one.hkl, one.hklSubstitute].map(|layout| layout.0 as isize).into_iter().find(|it| *it != 0);
            let keys = if is_method {
                profiles.GetLanguageProfileDescription(&id.0, one.langid, &id.1).ok().map(|name| name.to_string())
            } else {
                layout.and_then(keys_of)
            };
            let mut usual = (GUID::zeroed(), GUID::zeroed());
            let asked = profiles.GetDefaultLanguageProfile(one.langid, &one.catid, &mut usual.0, &mut usual.1);
            found.push(Language {
                layout: layout.unwrap_or((locale << 16 | locale) as i32 as isize),
                short: text(locale, LOCALE_SISO639LANGNAME2).to_uppercase(),
                name: text(locale, LOCALE_SLOCALIZEDDISPLAYNAME),
                keys: keys.unwrap_or_default(),
                method: is_method.then_some(id),
                usual: asked.is_ok() && usual == id,
            });
        }
    }
}

/// Those the user has set up, in the order Windows has them. Not for the thread that draws.
pub fn languages() -> Vec<Language> {
    read_languages().inspect_err(|e| log!("language: Windows does not tell of them: {e}")).unwrap_or_default()
}

/// What the window in use writes with, and what its input method says if that has modes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tongue {
    pub layout: isize,
    pub typing: Option<Typing>,
}

/// Missing in the bindings: `IMC_GETCONVERSIONMODE` and `IMC_GETOPENSTATUS`.
const GET_MODE: u32 = 1;
const GET_OPEN: u32 = 5;
/// A window that hangs has this long to answer.
const PATIENCE_MS: u32 = 150;

/// An app of the Store lies in a frame of another program.
fn inside(window: HWND) -> HWND {
    if window.is_invalid() {
        return window;
    }
    // SAFETY: A plain question.
    unsafe { FindWindowExW(Some(window), None, w!("Windows.UI.Core.CoreWindow"), None) }.unwrap_or(window)
}

/// The part of a window that the keys go to.
fn field(window: HWND) -> HWND {
    let window = inside(window);
    let mut about = GUITHREADINFO { cbSize: size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    // SAFETY: Plain questions; the structure carries its size.
    let known = unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        // 0 would mean the window in front.
        thread != 0 && GetGUIThreadInfo(thread, &mut about).is_ok()
    };
    if known && !about.hwndFocus.is_invalid() { about.hwndFocus } else { window }
}

/// Asks the input method of a window. `None` if it does not answer, such as in a program that
/// runs as administrator.
fn control(field: HWND, what: u32, value: u32) -> Option<u32> {
    let mut says = 0;
    // SAFETY: Waits for a short time only, and `says` lives as long.
    unsafe {
        let ime = Some(ImmGetDefaultIMEWnd(field)).filter(|ime| !ime.is_invalid())?;
        let (what, value) = (WPARAM(what as usize), LPARAM(value as isize));
        let sent =
            SendMessageTimeoutW(ime, WM_IME_CONTROL, what, value, SMTO_ABORTIFHUNG, PATIENCE_MS, Some(&mut says));
        (sent.0 != 0).then_some(says as u32)
    }
}

/// Which one this window writes with, and how.
fn tongue_of(window: HWND) -> Option<Tongue> {
    let field = field(window);
    // SAFETY: Plain questions; a window that is gone has no thread.
    let of = |window| unsafe {
        let thread = GetWindowThreadProcessId(window, None);
        (thread != 0).then(|| GetKeyboardLayout(thread).0 as isize).filter(|layout| *layout != 0)
    };
    // A console has none itself, but the window that writes for it does.
    // SAFETY: As above.
    let layout = of(field).or_else(|| of(unsafe { ImmGetDefaultIMEWnd(field) }))?;
    let ask = || Some(Typing { open: control(field, GET_OPEN, 0)? != 0, bits: control(field, GET_MODE, 0)? });
    Some(Tongue { layout, typing: method(layout).and_then(|_| ask()) })
}

pub struct Tongues(Arc<AtomicIsize>);

/// Follows what the window writes with whose number stands in `front`. It has to be told when to
/// look.
pub fn watch_tongue(front: Arc<AtomicIsize>, on: impl Fn(Tongue) + Send + 'static) -> Watch<Tongues> {
    // The key that changes it comes before the change.
    const SETTLES: Duration = Duration::from_millis(60);
    let look =
        |tongues: &mut Tongues| Some(tongues.0.load(Relaxed)).filter(|id| *id != 0).and_then(|id| tongue_of(hwnd(id)));
    Watch::new("language", SETTLES, |_| Ok(Tongues(front)), look, move |now| now.into_iter().for_each(&on))
}

impl Watch<Tongues> {
    /// Has this window write with another one.
    pub fn speak(&self, window: WindowId, language: Language) {
        self.tell(move |_| {
            // The input methods want a thread that draws nothing and is theirs alone.
            let turn = move || with_com(|| turn_to(hwnd(window), &language));
            if let Ok(Err(e)) = std::thread::spawn(turn).join() {
                log!("language: it could not be changed: {e}");
            }
            true
        });
    }

    /// Has the input method of this window write something else.
    pub fn write(&self, window: WindowId, typing: Typing) {
        self.tell(move |_| {
            write_so(hwnd(window), typing);
            true
        });
    }
}

fn turn_to(window: HWND, language: &Language) -> Result<()> {
    let (langid, layout) = (language.layout as u16, HKL(language.layout as *mut _));
    let (kind, (class, profile), keys) = match language.method {
        Some(id) => (TF_PROFILETYPE_INPUTPROCESSOR, id, HKL::default()),
        None => (TF_PROFILETYPE_KEYBOARDLAYOUT, Default::default(), layout),
    };
    // SAFETY: Plain COM calls, and a message that only carries numbers.
    unsafe {
        // Tells apart what shares a language; the window itself hears only the message.
        let how = TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE;
        let turned = profiles()
            .and_then(|all| all.cast::<ITfInputProcessorProfileMgr>())
            .and_then(|all| all.ActivateProfile(kind, langid, &class, &profile, keys, how));
        PostMessageW(Some(inside(window)), WM_INPUTLANGCHANGEREQUEST, WPARAM(0), LPARAM(language.layout))?;
        turned
    }
}

fn write_so(window: HWND, typing: Typing) {
    let field = field(window);
    control(field, IMC_SETOPENSTATUS, u32::from(typing.open));
    control(field, IMC_SETCONVERSIONMODE, typing.bits);
}

const THEME: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const APPS: PCWSTR = w!("AppsUseLightTheme");
const SYSTEM: PCWSTR = w!("SystemUsesLightTheme");

/// A number that the user's part of the registry holds. Quick enough for the thread that draws.
pub(crate) fn number(key: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut number, mut size) = (0u32, size_of::<u32>() as u32);
    let into = Some((&raw mut number).cast());
    // SAFETY: A valid output of the size given.
    let read = unsafe { RegGetValueW(HKEY_CURRENT_USER, key, name, RRF_RT_REG_DWORD, None, into, Some(&mut size)) };
    read.is_ok().then_some(number)
}

pub fn is_dark() -> bool {
    number(THEME, APPS) == Some(0)
}

/// Turns Windows and the apps over, and tells them, on a thread of its own: some are slow
/// to hear.
pub fn set_dark(dark: bool) {
    aside("theme", move || {
        if let Err(e) = write(dark) {
            log!("theme: it could not be changed: {e}");
        }
    });
}

fn write(dark: bool) -> Result<()> {
    let (light, size) = (u32::from(!dark), size_of::<u32>() as u32);
    let from = Some((&raw const light).cast());
    let what = LPARAM(w!("ImmersiveColorSet").as_ptr() as isize);
    // SAFETY: The value is as long as said, and the texts end with a zero.
    unsafe {
        for name in [APPS, SYSTEM] {
            RegSetKeyValueW(HKEY_CURRENT_USER, THEME, name, REG_DWORD.0, from, size).ok()?;
        }
        SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), what, SMTO_ABORTIFHUNG, 500, None);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        sync::mpsc::channel,
        thread,
        time::{Duration, Instant},
    };

    use windows::Win32::System::StationsAndDesktops::{CreateDesktopW, HDESK, SetThreadDesktop};

    use super::*;

    #[test]
    fn there_is_one_and_it_has_a_name() {
        let all = thread::spawn(|| with_com(languages)).join().unwrap();
        assert!(!all.is_empty());
        for one in all {
            assert!(one.short.len() >= 2 && !one.name.is_empty() && one.layout != 0, "{one:?}");
            assert!(!one.keys.is_empty() || one.layout as u32 >> 28 == 0xF, "{one:?}");
        }
        assert_eq!(tongue_of(HWND::default()), None);
    }

    /// In a program of its own: Windows waits forever for a second desktop in one that has already
    /// asked its shell about files, as other tests here do.
    #[test]
    fn a_window_takes_every_language_and_every_mode() {
        let mut this = std::process::Command::new(std::env::current_exe().unwrap());
        let run = this.args(["--exact", "language::tests::on_a_desktop_of_its_own", "--ignored"]).output().unwrap();
        let said = String::from_utf8_lossy(&run.stdout);
        assert!(run.status.success() && said.contains("1 passed"), "{said}");
    }

    /// Nobody sees that desktop: what the user writes with stays as it is.
    #[test]
    #[ignore = "the test before this one runs it"]
    fn on_a_desktop_of_its_own() {
        // SAFETY: A desktop, a window and messages of this test only. The threads have no window
        // when they go there, and do nothing if they cannot.
        unsafe {
            let all_access = 0x1000_0000;
            let desk = CreateDesktopW(w!("dock-test"), None, None, Default::default(), all_access, None).unwrap();
            let desk = desk.0 as isize;
            let (tell, told) = channel();
            let types = thread::spawn(move || {
                SetThreadDesktop(HDESK(desk as *mut _)).unwrap();
                with_com(|| {
                    let style = WS_OVERLAPPEDWINDOW | WS_VISIBLE;
                    let (none, edit) = (WINDOW_EX_STYLE(0), w!("EDIT"));
                    let window = CreateWindowExW(none, edit, None, style, 0, 0, 300, 100, None, None, None, None);
                    tell.send(window.unwrap().0 as isize).unwrap();
                    let mut msg = MSG::default();
                    while GetMessageW(&mut msg, None, 0, 0).0 > 0 && msg.message != WM_APP {
                        DispatchMessageW(&msg);
                    }
                });
            });
            let window = told.recv().unwrap();
            let turns = thread::spawn(move || {
                SetThreadDesktop(HDESK(desk as *mut _)).unwrap();
                with_com(|| {
                    let window = hwnd(window);
                    let until = |want: &dyn Fn(Option<Tongue>) -> bool| {
                        let end = Instant::now() + Duration::from_secs(3);
                        while !want(tongue_of(window)) {
                            assert!(Instant::now() < end, "{:?}", tongue_of(window));
                            thread::sleep(Duration::from_millis(20));
                        }
                    };
                    let all = languages();
                    // There and back.
                    for language in all.iter().chain(all.iter().rev()) {
                        turn_to(window, language).unwrap();
                        until(&|now| now.is_some_and(|now| now.layout == language.layout));
                        let Some(method) = method(language.layout).filter(|_| language.method.is_some()) else {
                            continue;
                        };
                        until(&|now| now.is_some_and(|now| now.typing.is_some()));
                        for mode in method.modes {
                            let was = tongue_of(window).unwrap().typing.unwrap();
                            write_so(window, method.turned_to(mode, was));
                            until(&|now| now.and_then(|now| method.mode(now.typing?)) == Some(mode));
                        }
                    }
                });
            });
            let turned = turns.join();
            PostMessageW(Some(hwnd(window)), WM_APP, WPARAM(0), LPARAM(0)).unwrap();
            types.join().unwrap();
            assert!(turned.is_ok());
        }
    }
}
