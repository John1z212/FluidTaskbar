//! Whether the dock starts with Windows: a task of the user's own for the moment they sign in. Windows
//! takes half a minute to get to the entries that Task Manager lists, and so the dock has one of those
//! only where it may not make a task.

use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, WIN32_ERROR},
        Security::Authentication::Identity::{GetUserNameExW, NameSamCompatible},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
            Registry::*,
            TaskScheduler::*,
            Variant::VARIANT,
        },
    },
    core::{BSTR, HSTRING, PCWSTR, PWSTR, Result, w},
};

use crate::{home::own_name, log};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
/// Where Task Manager notes what the user turned off there.
const APPROVED: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\StartupApproved\\Run");

/// Needs COM on the calling thread.
pub struct Autostart {
    name: HSTRING,
    command: String,
    task: BSTR,
}

struct Task {
    ours: bool,
    enabled: bool,
}

impl Autostart {
    /// The entry of this program.
    pub fn new() -> Option<Self> {
        let exe = std::env::current_exe().ok()?;
        // All users of a computer share the names.
        let task = format!("{} {}", own_name("FluidTaskbar"), user().replace('\\', "-"));
        Some(Self { name: own_name("TaskbarDock"), command: format!("\"{}\"", exe.display()), task: task.into() })
    }

    /// What the entry in the list starts. `None` if there is none.
    fn command(&self) -> Option<String> {
        let mut command = [0_u16; 1024];
        let known = self.read(RUN, RRF_RT_REG_SZ, &mut command);
        let end = command.iter().position(|unit| *unit == 0).unwrap_or_default();
        known.then(|| String::from_utf16_lossy(&command[..end]))
    }

    /// The user has opened the dock. Starts with Windows from the `first` time on, until they say
    /// otherwise, and from where the program lies now.
    pub fn mind(&self, first: bool) -> Result<()> {
        if first {
            return self.set(true);
        }
        let listed = self.command();
        match self.task() {
            Some(task) if !task.enabled => Ok(()),
            // An older version, back for a while, may have made its entry again.
            Some(task) if task.ours => listed.map_or(Ok(()), |_| self.forget(RUN)),
            Some(_) => self.set(true),
            None if listed.is_some() && !self.is_refused() => self.set(true),
            None => Ok(()),
        }
    }

    pub fn is_on(&self) -> bool {
        let same = || self.command().is_some_and(|command| command.eq_ignore_ascii_case(&self.command));
        self.task().is_some_and(|task| task.ours && task.enabled) || same() && !self.is_refused()
    }

    /// Whether the user has turned the entry off in Task Manager.
    fn is_refused(&self) -> bool {
        let mut state = [0_u16; 32];
        self.read(APPROVED, RRF_RT_REG_BINARY, &mut state) && state[0] & 1 == 1
    }

    fn task(&self) -> Option<Task> {
        // SAFETY: Plain calls to objects that live here.
        unsafe {
            let task = tasks().ok()?.GetTask(&self.task).ok()?;
            let xml = task.Xml().ok()?.to_string().to_lowercase();
            let ours = xml.contains(&format!("<command>{}</command>", escaped(&self.command)).to_lowercase());
            Some(Task { ours, enabled: task.Enabled().ok()?.as_bool() })
        }
    }

    fn make_task(&self) -> Result<()> {
        let (user, nothing) = (user(), VARIANT::default());
        let xml = BSTR::from(recipe(&escaped(&user), &escaped(&self.command)));
        let (how, whose) = (TASK_CREATE_OR_UPDATE.0, VARIANT::from(BSTR::from(user)));
        // SAFETY: Plain calls with texts that outlive them.
        unsafe {
            tasks()?.RegisterTask(&self.task, &xml, how, &whose, &nothing, TASK_LOGON_INTERACTIVE_TOKEN, &nothing)?;
        }
        Ok(())
    }

    fn drop_task(&self) -> Result<()> {
        if self.task().is_none() {
            return Ok(());
        }
        // SAFETY: A plain call.
        unsafe { tasks()?.DeleteTask(&self.task, 0) }
    }

    fn read(&self, key: PCWSTR, kind: REG_ROUTINE_FLAGS, into: &mut [u16]) -> bool {
        let (mut size, into) = (size_of_val(into) as u32, Some(into.as_mut_ptr().cast()));
        // SAFETY: Writes at most `size` bytes.
        unsafe { RegGetValueW(HKEY_CURRENT_USER, key, &self.name, kind, None, into, Some(&mut size)) }.is_ok()
    }

    pub fn set(&self, on: bool) -> Result<()> {
        if !on {
            self.drop_task()?;
            self.forget(RUN)?;
        } else if let Err(e) = self.make_task() {
            log!("dock: no task to start with Windows, so it is in the list: {e}");
            self.write()?;
        } else {
            self.forget(RUN)?;
        }
        // What Task Manager noted about it is out of date.
        self.forget(APPROVED)
    }

    fn write(&self) -> Result<()> {
        let text: Vec<u16> = self.command.encode_utf16().chain([0]).collect();
        let (data, size) = (Some(text.as_ptr().cast()), size_of_val(&text[..]) as u32);
        // SAFETY: The text ends with a zero and is as long as said.
        unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, RUN, &self.name, REG_SZ.0, data, size) }.ok()
    }

    fn forget(&self, key: PCWSTR) -> Result<()> {
        // SAFETY: Both names end with a zero.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key, &self.name) } {
            WIN32_ERROR(0) | ERROR_FILE_NOT_FOUND => Ok(()),
            e => e.ok(),
        }
    }
}

/// The folder the task lies in. The one at the top is the only one that is always there.
fn tasks() -> Result<ITaskFolder> {
    let nothing = VARIANT::default();
    // SAFETY: Plain calls.
    unsafe {
        let service: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
        service.Connect(&nothing, &nothing, &nothing, &nothing)?;
        service.GetFolder(&BSTR::from("\\"))
    }
}

/// With the computer or the domain before it.
fn user() -> String {
    let mut name = [0_u16; 512];
    let mut length = name.len() as u32;
    // SAFETY: Writes at most `length` letters.
    let known = unsafe { GetUserNameExW(NameSamCompatible, Some(PWSTR(name.as_mut_ptr())), &mut length) };
    if known { String::from_utf16_lossy(&name[..length as usize]) } else { String::new() }
}

fn escaped(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// With no more rights than the user has. Without the settings below Windows would start it with less
/// of the processor, not on battery, and end it after three days.
fn recipe(user: &str, command: &str) -> String {
    format!(
        r#"<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
<RegistrationInfo><Description>Starts FluidTaskbar when you sign in. The switch is in its settings.</Description></RegistrationInfo>
<Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
<Principals><Principal id="Author"><UserId>{user}</UserId><LogonType>InteractiveToken</LogonType><RunLevel>LeastPrivilege</RunLevel></Principal></Principals>
<Settings>
<MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
<DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
<StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
<Priority>4</Priority>
</Settings>
<Actions Context="Author"><Exec><Command>{command}</Command></Exec></Actions>
</Task>"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::com::with_com;

    /// An entry that starts nothing, gone again at the end.
    struct Entry(Autostart);

    impl Drop for Entry {
        fn drop(&mut self) {
            let _ = self.0.set(false);
        }
    }

    fn entry(name: &str) -> Entry {
        let name = format!("TaskbarDock.UnitTest.{name}.{}", std::process::id());
        Entry(at(&name, "D:\\nothing here & <there>\\dock.exe"))
    }

    fn at(name: &str, exe: &str) -> Autostart {
        Autostart { name: name.into(), command: format!("\"{exe}\""), task: name.into() }
    }

    #[test]
    fn the_entry_of_an_older_version_becomes_a_task() {
        with_com(|| {
            let Entry(start) = &entry("Older");
            start.mind(false).unwrap();
            assert!(!start.is_on(), "nobody asked for it");
            start.write().unwrap();
            start.mind(false).unwrap();
            assert!(start.is_on() && start.task().is_some() && start.command().is_none());
            // The older version is back, and writes its own.
            start.write().unwrap();
            start.mind(false).unwrap();
            assert!(start.is_on() && start.command().is_none());
        });
    }

    #[test]
    fn it_starts_from_where_the_dock_lies_now() {
        with_com(|| {
            let Entry(start) = &entry("Lies");
            start.mind(true).unwrap();
            let moved = at(&start.name.to_string(), "D:\\elsewhere\\dock.exe");
            moved.mind(false).unwrap();
            assert!(moved.is_on() && !start.is_on());
        });
    }

    #[test]
    fn a_task_the_user_turned_off_stays_off() {
        with_com(|| {
            let Entry(start) = &entry("TaskOff");
            start.set(true).unwrap();
            // SAFETY: A plain call.
            unsafe { tasks().unwrap().GetTask(&start.task).unwrap().SetEnabled(false.into()) }.unwrap();
            start.mind(false).unwrap();
            assert!(!start.is_on());
            start.set(true).unwrap();
            assert!(start.is_on());
        });
    }

    #[test]
    fn where_no_task_can_be_made_it_is_in_the_list() {
        with_com(|| {
            // No name of a task may have these.
            let Entry(start) =
                &Entry(Autostart { task: "a:b|c".into(), ..at("TaskbarDock.UnitTest.List", "D:\\x.exe") });
            start.set(true).unwrap();
            assert!(start.is_on() && start.command().is_some());
        });
    }

    #[test]
    fn it_can_be_turned_on_and_off() {
        with_com(|| {
            let Entry(start) = &entry("Turn");
            assert!(!start.is_on());
            start.set(false).unwrap();
            let clock = std::time::Instant::now();
            start.set(true).unwrap();
            let made = clock.elapsed();
            assert!(start.is_on());
            println!("made in {made:?}, asked in {:?}", clock.elapsed() - made);
            start.set(false).unwrap();
            assert!(!start.is_on());
        });
    }

    #[test]
    fn an_entry_of_another_folder_does_not_count() {
        with_com(|| {
            let Entry(start) = &entry("Moved");
            start.set(true).unwrap();
            let moved = at(&start.name.to_string(), "D:\\elsewhere\\dock.exe");
            assert!(!moved.is_on());
            moved.set(true).unwrap();
            assert!(moved.is_on() && !start.is_on());
        });
    }

    #[test]
    fn what_task_manager_turned_off_is_off() {
        with_com(|| {
            let Entry(start) = &entry("Off");
            start.write().unwrap();
            let off = [3_u8, 0, 0, 0, 1, 2, 3, 4, 5, 6, 7, 8];
            let data = Some(off.as_ptr().cast());
            // SAFETY: As long as said.
            let wrote = unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, APPROVED, &start.name, REG_BINARY.0, data, 12) };
            assert!(wrote.is_ok() && !start.is_on());
            start.mind(false).unwrap();
            assert!(!start.is_on(), "the new version leaves it off");
            start.set(true).unwrap();
            assert!(start.is_on());
        });
    }
}
