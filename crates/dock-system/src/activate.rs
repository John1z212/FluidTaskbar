//! What happens when the user clicks on a notification from the list of Windows, or on one of its
//! buttons. Windows tells the app then; it lets no other program do so for it, but says in the
//! notification what is to be told, and apps leave with it whom to tell. So this does the same:
//! a click on a message opens that chat, not only the app.

use std::{
    collections::HashMap,
    env::var_os,
    fs,
    path::{Path, PathBuf},
};

use dock_core::notes::{Act, Action, Ways};
use windows::{
    Data::Xml::Dom::{XmlDocument, XmlElement},
    Win32::{
        Storage::EnhancedStorage::{PKEY_AppUserModel_ID, PKEY_AppUserModel_ToastActivatorCLSID},
        System::{
            Com::{CLSCTX_LOCAL_SERVER, CoAllowSetForegroundWindow, CoCreateInstance},
            Registry::{HKEY_CLASSES_ROOT, RRF_RT_REG_SZ, RegGetValueW},
        },
        UI::{
            Notifications::{INotificationActivationCallback, NOTIFICATION_USER_INPUT_DATA},
            Shell::PropertiesSystem::{GPS_DEFAULT, IPropertyStore, SHGetPropertyStoreFromParsingName},
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, Result, w},
};

use crate::{actions::open, com::aside, log};

/// More buttons Windows does not take either.
const MOST: usize = 5;

/// Stands in the file of a shortcut before whom to tell: the number of that property, and that a
/// GUID follows. Few shortcuts have it, and asking Windows about each of them takes long.
const TELLS: &[u8] = &[26, 0, 0, 0, 0, 72, 0, 0, 0];

/// What a notification wants of a click. `payload`: as its app wrote it.
pub(crate) fn ways_of(payload: &str) -> Result<Ways> {
    let whole = XmlDocument::new()?;
    whole.LoadXml(&HSTRING::from(payload))?;
    let toast = whole.DocumentElement()?;
    let says = |of: &XmlElement, what: &str| of.GetAttribute(&HSTRING::from(what)).unwrap_or_default().to_string();
    let act = |of: &XmlElement, told: String| match &*says(of, "activationType").to_lowercase() {
        "protocol" => Act::Link(told),
        "system" if told.eq_ignore_ascii_case("dismiss") => Act::Away,
        // Windows alone can remind of it later.
        "system" => Act::None,
        _ => Act::Tell(told),
    };
    let all = |name: &str| -> Result<Vec<XmlElement>> {
        let list = toast.GetElementsByTagName(&HSTRING::from(name))?;
        (0..list.Length()?).map(|n| list.Item(n)?.cast()).collect()
    };
    let inputs = all("input")?;
    let field = inputs.iter().find(|input| says(input, "type").eq_ignore_ascii_case("text"));
    let field = field.map(|field| (says(field, "id"), says(field, "placeHolderContent")));
    let buttons = all("action")?.into_iter().filter(|one| !says(one, "placement").eq_ignore_ascii_case("contextMenu"));
    let buttons = buttons.take(MOST).map(|one| Action {
        name: says(&one, "content"),
        act: act(&one, says(&one, "arguments")),
        sends: field.as_ref().is_some_and(|(id, _)| !id.is_empty() && *id == says(&one, "hint-inputId")),
    });
    let buttons: Vec<Action> = buttons.filter(|button| !button.name.trim().is_empty()).collect();
    let launch = says(&toast, "launch");
    let calls = ["alarm", "reminder", "incomingcall"].contains(&&*says(&toast, "scenario").to_lowercase());
    Ok(Ways {
        whole: if launch.is_empty() { Act::None } else { act(&toast, launch) },
        // Without a button to end it Windows takes it for a usual one.
        urgent: calls && !buttons.is_empty(),
        long: says(&toast, "duration").eq_ignore_ascii_case("long"),
        // What is chosen from a list goes along as the app has set it.
        chosen: inputs
            .iter()
            .filter(|input| says(input, "type").eq_ignore_ascii_case("selection"))
            .map(|input| (says(input, "id"), says(input, "defaultInput")))
            .collect(),
        field,
        buttons,
        teller: None,
    })
}

/// Whom apps want to be told, by their ids. Asked once for each.
#[derive(Default)]
pub(crate) struct Tellers {
    known: HashMap<String, Option<u128>>,
    /// What the shortcuts in the start menu say.
    shortcuts: Option<HashMap<String, u128>>,
}

impl Tellers {
    /// `home`: where an app of the Store lies. The calling thread needs COM.
    pub fn of(&mut self, app_id: &str, home: impl FnOnce() -> Option<PathBuf>) -> Option<u128> {
        if let Some(known) = self.known.get(app_id) {
            return *known;
        }
        let shortcuts = &mut self.shortcuts;
        let found = registered(app_id)
            .or_else(|| shortcuts.get_or_insert_with(in_start_menu).get(&app_id.to_lowercase()).copied())
            .or_else(|| in_manifest(&String::from_utf8_lossy(&fs::read(home()?.join("AppxManifest.xml")).ok()?)));
        self.known.insert(app_id.into(), found);
        found
    }
}

fn number(text: &str) -> Option<u128> {
    let digits: String = text.trim().trim_matches(['{', '}']).split('-').collect();
    (digits.len() == 32).then(|| u128::from_str_radix(&digits, 16).ok()).flatten().filter(|id| *id != 0)
}

fn registered(app_id: &str) -> Option<u128> {
    let key = HSTRING::from(format!("AppUserModelId\\{app_id}"));
    let (mut text, mut size) = ([0_u16; 64], 128);
    // SAFETY: The buffer has the size given.
    let read = unsafe {
        let into = Some(text.as_mut_ptr().cast());
        RegGetValueW(HKEY_CLASSES_ROOT, &key, w!("CustomActivator"), RRF_RT_REG_SZ, None, into, Some(&mut size))
    };
    let end = text.iter().position(|unit| *unit == 0)?;
    read.is_ok().then(|| number(&String::from_utf16_lossy(&text[..end])))?
}

fn in_start_menu() -> HashMap<String, u128> {
    let folders = ["APPDATA", "PROGRAMDATA"]
        .iter()
        .filter_map(|root| Some(PathBuf::from(var_os(root)?).join(r"Microsoft\Windows\Start Menu\Programs")))
        .collect();
    in_shortcuts(folders)
}

fn in_shortcuts(mut folders: Vec<PathBuf>) -> HashMap<String, u128> {
    let tells = |file: &Path| fs::read(file).is_ok_and(|all| all.windows(TELLS.len()).any(|at| at == TELLS));
    let mut found = HashMap::new();
    while let Some(folder) = folders.pop() {
        for file in fs::read_dir(folder).into_iter().flatten().flatten() {
            let path = file.path();
            if file.file_type().is_ok_and(|kind| kind.is_dir()) {
                folders.push(path);
            } else if path.extension().is_some_and(|kind| kind.eq_ignore_ascii_case("lnk")) && tells(&path) {
                found.extend(in_shortcut(&path));
            }
        }
    }
    found
}

fn in_shortcut(file: &Path) -> Option<(String, u128)> {
    // SAFETY: Plain calls with a text that outlives them.
    let (app_id, teller) = unsafe {
        let about: IPropertyStore = SHGetPropertyStoreFromParsingName(&HSTRING::from(file), None, GPS_DEFAULT).ok()?;
        (about.GetValue(&PKEY_AppUserModel_ID).ok()?, about.GetValue(&PKEY_AppUserModel_ToastActivatorCLSID).ok()?)
    };
    Some((app_id.to_string().to_lowercase(), number(&teller.to_string())?))
}

fn in_manifest(text: &str) -> Option<u128> {
    let (_, after) = text.split_once("ToastActivatorCLSID=")?;
    number(after.get(1..)?.split(['"', '\'']).next()?)
}

/// Whether Windows may open this for an app: an address, but no file or place of the computer.
fn is_address(link: &str) -> bool {
    let Some((kind, _)) = link.split_once(':') else { return false };
    kind.len() > 1
        && kind.starts_with(|c: char| c.is_ascii_alphabetic())
        && kind.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c))
        && !["file", "shell"].contains(&&*kind.to_lowercase())
}

/// Whether the dock can do this for the app.
pub fn can(act: &Act, ways: &Ways) -> bool {
    match act {
        Act::Tell(_) => ways.teller.is_some(),
        Act::Link(link) => is_address(link),
        Act::Away => true,
        Act::None => false,
    }
}

/// Does it. `typed`: the answer of the user. `failed` is called on another thread if the app did
/// not take it.
pub fn act(app_id: &str, act: &Act, ways: &Ways, typed: Option<String>, failed: impl FnOnce() + Send + 'static) {
    match act {
        Act::Tell(told) => {
            let Some(teller) = ways.teller else { return failed() };
            let (app_id, told, mut inputs) = (app_id.to_string(), told.clone(), ways.chosen.clone());
            if let Some((id, _)) = &ways.field {
                inputs.push((id.clone(), typed.unwrap_or_default()));
            }
            aside("tell", move || {
                if let Err(e) = tell(&app_id, teller, &told, &inputs) {
                    log!("notes: the app did not take a click: {:#x}", e.code().0);
                    failed();
                }
            });
        }
        Act::Link(link) if is_address(link) => open(link, |done| {
            if !done {
                failed()
            }
        }),
        Act::Link(_) | Act::None => failed(),
        Act::Away => {}
    }
}

fn tell(app_id: &str, teller: u128, told: &str, inputs: &[(String, String)]) -> Result<()> {
    let inputs: Vec<_> = inputs.iter().map(|(key, value)| (HSTRING::from(key), HSTRING::from(value))).collect();
    let data = |(key, value): &(HSTRING, HSTRING)| NOTIFICATION_USER_INPUT_DATA {
        Key: PCWSTR(key.as_ptr()),
        Value: PCWSTR(value.as_ptr()),
    };
    let data: Vec<_> = inputs.iter().map(data).collect();
    // SAFETY: All texts outlive the calls.
    unsafe {
        let app: INotificationActivationCallback =
            CoCreateInstance(&GUID::from_u128(teller), None, CLSCTX_LOCAL_SERVER)?;
        // Or its window would only blink.
        let _ = CoAllowSetForegroundWindow(&app, None);
        app.Activate(&HSTRING::from(app_id), &HSTRING::from(told), &data)
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::c_void, sync::Mutex};

    use windows::{
        Win32::{
            System::Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoInitializeEx, CoRegisterClassObject, CoRevokeClassObject,
                IClassFactory, IClassFactory_Impl, IPersistFile, REGCLS_MULTIPLEUSE,
                StructuredStorage::{InitPropVariantFromCLSID, PROPVARIANT},
            },
            UI::{
                Notifications::INotificationActivationCallback_Impl,
                Shell::{IShellLinkW, ShellLink},
            },
        },
        core::{BOOL, IUnknown, Ref, implement},
    };

    use super::*;

    #[test]
    fn a_notification_says_what_its_clicks_are_for() {
        let chat = r#"<toast launch="chat=7&amp;at=3" duration="long"><visual/><actions>
            <input id="answer" type="text" placeHolderContent="Trả lời"/>
            <input id="when" type="selection" defaultInput="5"><selection id="5" content="5 phút"/></input>
            <action content="Gửi" arguments="send" activationType="background" hint-inputId="answer"/>
            <action content="Trang" arguments="https://a.b/c" activationType="protocol"/>
            <action content="Lát nữa" arguments="snooze" activationType="system"/>
            <action content="Bỏ qua" arguments="dismiss" activationType="system"/>
            <action content="Tắt tiếng" arguments="x" placement="contextMenu"/></actions></toast>"#;
        let ways = ways_of(chat).unwrap();
        assert_eq!((&ways.whole, ways.long, ways.urgent), (&Act::Tell("chat=7&at=3".into()), true, false));
        assert_eq!(ways.field, Some(("answer".into(), "Trả lời".into())));
        assert_eq!(ways.chosen, [("when".into(), "5".into())]);
        let acts = [Act::Tell("send".into()), Act::Link("https://a.b/c".into()), Act::None, Act::Away];
        assert_eq!(ways.buttons.iter().map(|one| one.act.clone()).collect::<Vec<_>>(), acts);
        assert_eq!(ways.buttons.iter().map(|one| one.sends).collect::<Vec<_>>(), [true, false, false, false]);
        // Nobody to tell: the button is there, but cannot be pressed.
        assert_eq!(ways.buttons.iter().map(|one| can(&one.act, &ways)).collect::<Vec<_>>(), [false, true, false, true]);
        let known = Ways { teller: Some(7), ..ways };
        assert!(can(&known.buttons[0].act, &known) && !can(&known.buttons[2].act, &known));
    }

    #[test]
    fn alarms_and_calls_stay_but_only_with_a_button() {
        let ways = |scenario: &str, action: &str| {
            ways_of(&format!("<toast scenario='{scenario}'><visual/><actions>{action}</actions></toast>")).unwrap()
        };
        let stop = "<action content='Tắt' arguments='dismiss' activationType='system'/>";
        assert!(["alarm", "reminder", "incomingCall"].iter().all(|kind| ways(kind, stop).urgent));
        assert!(!ways("alarm", "").urgent && !ways("default", stop).urgent && !ways("urgent", stop).urgent);
        assert_eq!(ways("alarm", stop).whole, Act::None);
        assert!(ways_of("no notification").is_err());
    }

    /// What the app was told: its id, what the click was for, and what was typed.
    static TOLD: Mutex<Vec<String>> = Mutex::new(Vec::new());

    #[implement(INotificationActivationCallback)]
    struct App;

    impl INotificationActivationCallback_Impl for App_Impl {
        fn Activate(
            &self,
            app_id: &PCWSTR,
            told: &PCWSTR,
            data: *const NOTIFICATION_USER_INPUT_DATA,
            count: u32,
        ) -> Result<()> {
            // SAFETY: Windows hands over as many as it says, and texts that end.
            let mut all = unsafe { vec![app_id.to_string().unwrap(), told.to_string().unwrap()] };
            for n in 0..count as usize {
                // SAFETY: The same.
                let one = unsafe { &*data.add(n) };
                // SAFETY: The same.
                all.push(unsafe { format!("{}={}", one.Key.to_string().unwrap(), one.Value.to_string().unwrap()) });
            }
            *TOLD.lock().unwrap() = all;
            Ok(())
        }
    }

    #[implement(IClassFactory)]
    struct Factory;

    impl IClassFactory_Impl for Factory_Impl {
        fn CreateInstance(&self, _: Ref<'_, IUnknown>, kind: *const GUID, into: *mut *mut c_void) -> Result<()> {
            let app: IUnknown = App.into();
            // SAFETY: As the caller of COM gave them.
            unsafe { app.query(kind, into).ok() }
        }

        fn LockServer(&self, _: BOOL) -> Result<()> {
            Ok(())
        }
    }

    #[test]
    fn the_app_hears_of_a_click_as_from_windows() {
        let teller = 0x5d0c_c4ec_7a37_4b0f_9d3e_1c1f_4a1d_c4ec;
        // SAFETY: The class is there until it is taken back at the end; several threads may use it.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            let factory: IClassFactory = Factory.into();
            let mark =
                CoRegisterClassObject(&GUID::from_u128(teller), &factory, CLSCTX_LOCAL_SERVER, REGCLS_MULTIPLEUSE)
                    .unwrap();
            let typed = [("answer".to_string(), "Đi chứ".to_string())];
            tell("Chat", teller, "chat=7", &typed).unwrap();
            CoRevokeClassObject(mark).unwrap();
        }
        assert_eq!(*TOLD.lock().unwrap(), ["Chat", "chat=7", "answer=Đi chứ"]);
        assert!(tell("Chat", 1, "x", &[]).is_err(), "nobody is there");
    }

    #[test]
    fn a_shortcut_says_whom_to_tell() {
        let folder = std::env::temp_dir().join(format!("dock-shortcuts-{}", std::process::id()));
        fs::create_dir_all(folder.join("deeper")).unwrap();
        let teller = 0x5d0c_c4ec_7a37_4b0f_9d3e_1c1f_4a1d_c4ed;
        // SAFETY: Plain calls with texts and values that outlive them.
        unsafe {
            CoInitializeEx(None, COINIT_MULTITHREADED).unwrap();
            for (name, tells) in [("deeper/Chat.lnk", true), ("Other.lnk", false)] {
                let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
                link.SetPath(w!(r"C:\Windows\explorer.exe")).unwrap();
                let about: IPropertyStore = link.cast().unwrap();
                about.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(name)).unwrap();
                if tells {
                    let teller = InitPropVariantFromCLSID(&GUID::from_u128(teller)).unwrap();
                    about.SetValue(&PKEY_AppUserModel_ToastActivatorCLSID, &teller).unwrap();
                }
                about.Commit().unwrap();
                link.cast::<IPersistFile>().unwrap().Save(&HSTRING::from(&*folder.join(name)), true).unwrap();
            }
        }
        let found = in_shortcuts(vec![folder.clone()]);
        fs::remove_dir_all(folder).unwrap();
        assert_eq!(found, HashMap::from([("deeper/chat.lnk".into(), teller)]));
    }

    #[test]
    fn only_addresses_are_opened() {
        assert!(["https://a.b", "ms-settings:display", "zalo:chat/1"].iter().all(|link| is_address(link)));
        let not = [r"C:\a.exe", "file:///C:/a.exe", "FILE://a", "shell:startup", r"\\a\b", "a.exe", "", ":x", "a b:c"];
        assert!(not.iter().all(|link| !is_address(link)));
    }

    #[test]
    fn whom_to_tell_is_read_as_apps_write_it() {
        let id = 0xa2c6cb58_c076_425c_acb7_6d19d64428cd;
        assert_eq!(number("{A2C6CB58-C076-425C-ACB7-6D19D64428CD}"), Some(id));
        assert_eq!((number(""), number("{00000000-0000-0000-0000-000000000000}"), number("x")), (None, None, None));
        let manifest =
            r#"<desktop:ToastNotificationActivation ToastActivatorCLSID="a2c6cb58-c076-425c-acb7-6d19d64428cd" />"#;
        assert_eq!((in_manifest(manifest), in_manifest("<Package/>")), (Some(id), None));
        // Windows' own ones are registered on every computer.
        assert!(crate::com::with_com(|| Tellers::default().of("Windows.Defender.SecurityCenter", || None)).is_some());
        assert_eq!(crate::com::with_com(|| Tellers::default().of("Dock.No.Such.App", || None)), None);
    }
}
