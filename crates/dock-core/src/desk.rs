//! What the user lays down on the dock: things to do, notes, files, days,
//! reminders and cities.

use std::{
    io,
    path::{Path, PathBuf},
};

use serde_json::{Value, json};

use crate::{
    cities::zone,
    colour::{COLOURS, hex_text, read_hex},
    file::{self, Object, Reader, words},
    kept::{Kept, put_first},
    speech::figures,
};

/// More than anybody reads.
const MOST: usize = 200;
const CITIES: usize = 12;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub text: String,
    pub done: bool,
}

/// Something to be reminded of.
#[derive(Clone, Debug, PartialEq)]
pub struct Reminder {
    pub text: String,
    /// In seconds since 1970.
    pub at: f64,
    /// Whether the user was called. It stays until they say that it is done.
    pub rang: bool,
    /// Only the month still shows it.
    pub done: bool,
}

/// The latest is the first, but for days and reminders, where the next is the first.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Desk {
    pub tasks: Vec<Kept<Task>>,
    pub notes: Vec<Kept<String>>,
    /// Only where they are: the files stay there.
    pub files: Vec<Kept<PathBuf>>,
    /// Names, and days since 1970.
    pub days: Vec<Kept<(String, i64)>>,
    pub reminders: Vec<Kept<Reminder>>,
    /// Whose time is shown, in the order they were chosen.
    pub cities: Vec<Kept<String>>,
    /// Those picked from the screen.
    pub colours: Vec<Kept<[u8; 3]>>,
}

impl Desk {
    /// Whatever can be read. `true` if something could not.
    pub fn read(text: &str) -> (Self, bool) {
        fn list<T>(from: &Reader, all: &Object, key: &str, read: impl Fn(&Value) -> Option<T>) -> Vec<Kept<T>> {
            from.list(all, key, |value| read(value).map(Kept::from)).unwrap_or_default()
        }
        let from = Reader::default();
        let all = &from.all(text);
        let task = |v: &Value| Some(Task { text: words(v.get("text")?)?, done: v.get("done")?.as_bool()? });
        let day = |v: &Value| Some((words(v.get("name")?)?, v.get("day")?.as_i64()?));
        let reminder = |v: &Value| {
            let (text, at) = (words(v.get("text")?)?, v.get("at")?.as_f64()?);
            let done = v.get("done").and_then(Value::as_bool).unwrap_or(false);
            Some(Reminder { text, at, rang: v.get("rang")?.as_bool()?, done })
        };
        let desk = Self {
            tasks: list(&from, all, "tasks", task),
            notes: list(&from, all, "notes", words),
            files: list(&from, all, "files", |v| words(v).map(PathBuf::from)),
            days: list(&from, all, "days", day),
            reminders: list(&from, all, "reminders", reminder),
            cities: list(&from, all, "cities", |v| words(v).filter(|name| zone(name).is_some())),
            colours: list(&from, all, "colours", |v| read_hex(v.as_str()?)),
        };
        (desk, from.broken.get())
    }

    pub fn write(&self) -> String {
        fn list<T>(list: &[Kept<T>], write: impl Fn(&T) -> Value) -> Value {
            list.iter().map(|kept| write(kept)).collect()
        }
        let all = json!({
            "tasks": list(&self.tasks, |t| json!({ "text": t.text, "done": t.done })),
            "notes": list(&self.notes, |note| json!(note)),
            // A name Windows cannot write as text could not be opened again either.
            "files": self.files.iter().filter_map(|file| file.to_str()).collect::<Vec<_>>(),
            "days": list(&self.days, |(name, day)| json!({ "name": name, "day": day })),
            "reminders": list(&self.reminders, |r| match r.done {
                false => json!({ "text": r.text, "at": r.at, "rang": r.rang }),
                true => json!({ "text": r.text, "at": r.at, "rang": true, "done": true }),
            }),
            "cities": list(&self.cities, |city| json!(city)),
            "colours": list(&self.colours, |colour| json!(hex_text(*colour))),
        });
        format!("{all:#}\n")
    }

    pub fn load(file: &Path) -> Self {
        file::load(file, Self::read)
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        file::replace(file, &self.write())
    }

    /// False if there is nothing in it.
    pub fn add_task(&mut self, text: &str) -> bool {
        let text = text.trim();
        if !text.is_empty() {
            put_first(&mut self.tasks, Task { text: text.into(), done: false }, MOST, |_| false);
        }
        !text.is_empty()
    }

    pub fn add_note(&mut self, text: &str) -> bool {
        let text = text.trim();
        if !text.is_empty() {
            put_first(&mut self.notes, text.into(), MOST, |_| false);
        }
        !text.is_empty()
    }

    /// Done ones go below the others.
    pub fn check(&mut self, id: u32) {
        if let Some(at) = self.tasks.iter().position(|task| task.id == id) {
            let mut task = self.tasks.remove(at);
            task.done = !task.done;
            let to = if task.done { self.tasks.iter().take_while(|t| !t.done).count() } else { 0 };
            self.tasks.insert(to, task);
        }
    }

    pub fn left_to_do(&self) -> usize {
        self.tasks.iter().filter(|task| !task.done).count()
    }

    /// False if it is there already, or is not known.
    pub fn add_city(&mut self, name: &str) -> bool {
        let new = zone(name).is_some() && self.cities.len() < CITIES && self.cities.iter().all(|city| **city != name);
        if new {
            self.cities.push(name.to_string().into());
        }
        new
    }

    /// One that is there already comes to the top.
    pub fn add_colour(&mut self, colour: [u8; 3]) {
        put_first(&mut self.colours, colour, COLOURS, |known| *known == colour);
    }

    /// Those that are there already come to the top.
    pub fn add_files(&mut self, files: impl IntoIterator<Item = PathBuf>) {
        // Windows does not tell capital letters from small ones.
        let low = |file: &Path| file.to_string_lossy().to_lowercase();
        for file in files {
            let name = low(&file);
            put_first(&mut self.files, file, MOST, |known| low(known) == name);
        }
    }

    /// One of the same name is moved.
    pub fn add_day(&mut self, name: String, day: i64) {
        put_first(&mut self.days, (name.clone(), day), usize::MAX, |(known, _)| *known == name);
        // After those of the same day.
        self.days.rotate_left(1);
        self.days.sort_by_key(|kept| kept.1);
        self.days.truncate(MOST);
    }

    /// The first day that is not over yet, and in how many days that is.
    pub fn next_day(&self, today: i64) -> Option<(&str, i64)> {
        self.days.iter().find(|kept| kept.1 >= today).map(|kept| (kept.0.as_str(), kept.1 - today))
    }

    pub fn add_reminder(&mut self, text: String, at: f64) {
        if self.reminders.len() >= MOST
            && let Some(old) = self.reminders.iter().position(|r| r.done)
        {
            self.reminders.remove(old);
        }
        self.reminders.push(Reminder { text, at, rang: false, done: false }.into());
        self.reminders.sort_by(|a, b| a.at.total_cmp(&b.at));
        self.reminders.truncate(MOST);
    }

    /// Those that are not done.
    pub fn to_do(&self) -> impl Iterator<Item = &Kept<Reminder>> {
        self.reminders.iter().filter(|reminder| !reminder.done)
    }

    /// Whether the time of any has come since the last time. Those are marked.
    pub fn mind_reminders(&mut self, now: f64) -> bool {
        const MONTH: f64 = 31.0 * 86_400.0;
        self.reminders.retain(|r| !r.done || r.at > now - MONTH);
        let due = self.reminders.iter_mut().filter(|r| !r.rang && !r.done && r.at <= now);
        due.map(|reminder| reminder.rang = true).count() > 0
    }
}

/// Such as "1,2 MB". Whole numbers from ten on: more is noise.
pub fn size_text(bytes: f64) -> String {
    let (mut n, mut units) = (bytes.max(0.0), ["B", "KB", "MB", "GB", "TB"].iter().peekable());
    let mut unit = units.next();
    while n >= 999.5 && units.peek().is_some() {
        (n, unit) = (n / 1024.0, units.next());
    }
    let unit = unit.copied().unwrap_or_default();
    let places = usize::from(unit != "B" && n < 9.95);
    figures(format!("{n:.places$} {unit}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn everything_comes_back_as_saved() {
        let mut desk = Desk::default();
        assert!(desk.add_task(" Mua sữa ") && desk.add_task("Gọi mẹ") && !desk.add_task("  "));
        assert!(desk.add_note("dòng một\ndòng hai"));
        desk.add_files([PathBuf::from("D:\\a.txt"), PathBuf::from("D:\\b.txt")]);
        desk.check(desk.tasks[0].id);
        desk.add_day("Tết".into(), 20_855);
        desk.add_reminder("Họp".into(), 1_800_000_000.5);
        assert_eq!(Desk::read(&desk.write()), (desk, false));
    }

    #[test]
    fn what_is_done_stays_for_a_month_and_calls_nobody() {
        let mut desk = Desk::default();
        desk.add_reminder("a".into(), 100.0);
        desk.add_reminder("b".into(), 200.0);
        desk.reminders[0].done = true;
        assert!(!desk.mind_reminders(150.0));
        assert_eq!((desk.to_do().count(), desk.reminders.len()), (1, 2));
        let (read, broken) = Desk::read(&desk.write());
        assert!(!broken && read.reminders[0].done && !read.reminders[1].done);
        assert!(desk.mind_reminders(100.0 + 32.0 * 86_400.0));
        // Whoever was away for so long still hears of the other one.
        assert_eq!(desk.reminders.iter().map(|r| &*r.text).collect::<Vec<_>>(), ["b"]);
    }

    #[test]
    fn a_reminder_calls_once_and_stays() {
        let mut desk = Desk::default();
        desk.add_reminder("b".into(), 200.0);
        desk.add_reminder("a".into(), 100.0);
        assert_eq!(desk.reminders[0].text, "a");
        assert!(!desk.mind_reminders(99.0) && desk.mind_reminders(100.0) && !desk.mind_reminders(101.0));
        // The computer slept over the other one.
        assert!(desk.mind_reminders(9000.0));
        assert!(desk.reminders.len() == 2 && desk.reminders.iter().all(|r| r.rang));
    }

    #[test]
    fn the_next_day_is_the_one_that_counts() {
        let mut desk = Desk::default();
        assert_eq!(desk.next_day(10), None);
        for (name, day) in [("c", 30), ("a", 5), ("b", 12), ("c", 25)] {
            desk.add_day(name.into(), day);
        }
        assert_eq!((desk.next_day(10), desk.next_day(12)), (Some(("b", 2)), Some(("b", 0))));
        assert_eq!((desk.next_day(13), desk.days.len()), (Some(("c", 12)), 3));
    }

    #[test]
    fn what_is_damaged_is_left_out_and_the_rest_stays() {
        let (desk, broken) =
            Desk::read(r#"{"tasks":[{"text":"a","done":false},{"text":3}],"notes":"x","files":["D:\\a"]}"#);
        assert!(broken && desk.notes.is_empty());
        assert_eq!((desk.tasks.len(), desk.files.len()), (1, 1));
        assert_eq!(Desk::read("{"), (Desk::default(), true));
        assert_eq!(Desk::read("{}"), (Desk::default(), false));
    }

    #[test]
    fn a_damaged_file_is_kept_beside_the_new_one() {
        let dir = std::env::temp_dir().join(format!("dock-desk-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("desk.json");
        assert_eq!(Desk::load(&file), Desk::default());
        fs::write(&file, "{\"tasks\":[1]}").unwrap();
        let mut desk = Desk::load(&file);
        assert!(desk.add_task("a"));
        desk.save(&file).unwrap();
        assert_eq!(Desk::load(&file), desk);
        assert_eq!(fs::read_to_string(dir.join("desk.broken.json")).unwrap(), "{\"tasks\":[1]}");
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_another_program_holds_is_waited_for() {
        use std::os::windows::fs::OpenOptionsExt;
        let dir = std::env::temp_dir().join(format!("dock-held-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let file = dir.join("desk.json");
        let mut desk = Desk::default();
        assert!(desk.add_task("a"));
        desk.save(&file).unwrap();
        // As a virus scanner does it. Lets go of it after a while.
        let hold = |share| {
            let held = fs::File::options().read(true).share_mode(share).open(&file).unwrap();
            std::thread::spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(150));
                drop(held);
            })
        };
        let ends = hold(0);
        assert!(fs::read(&file).is_err());
        assert_eq!(Desk::load(&file), desk, "or the next save would lose it all");
        ends.join().unwrap();
        assert!(desk.add_task("b"));
        // Others may read and write it, but not put another one in its place.
        let ends = hold(3);
        desk.save(&file).unwrap();
        ends.join().unwrap();
        assert_eq!(Desk::load(&file), desk);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn what_is_done_goes_below_and_comes_back_up() {
        let mut desk = Desk::default();
        ["c", "b", "a"].iter().for_each(|text| assert!(desk.add_task(text)));
        desk.check(desk.tasks[0].id);
        let order = |desk: &Desk| desk.tasks.iter().map(|t| t.text.clone()).collect::<String>();
        assert_eq!((order(&desk), desk.left_to_do()), ("bca".into(), 2));
        desk.check(desk.tasks[1].id);
        assert_eq!(order(&desk), "bca");
        desk.check(desk.tasks[2].id);
        assert_eq!((order(&desk), desk.left_to_do()), ("abc".into(), 2));
        desk.check(u32::MAX);
    }

    #[test]
    fn a_file_lies_there_only_once() {
        let mut desk = Desk::default();
        desk.add_files(["D:\\a", "D:\\b", "d:\\A"].map(PathBuf::from));
        assert_eq!(desk.files, ["d:\\A", "D:\\b"].map(|file| Kept::from(PathBuf::from(file))));
    }

    #[test]
    fn a_city_stands_there_once_and_comes_back() {
        let mut desk = Desk::default();
        assert!(desk.add_city("Tokyo") && desk.add_city("London"));
        assert!(!desk.add_city("Tokyo") && !desk.add_city("Atlantis"));
        assert_eq!(Desk::read(&desk.write()), (desk, false));
        assert!(Desk::read(r#"{"cities":["Atlantis"]}"#).1);
    }

    #[test]
    fn sizes_are_short() {
        let all = [0.0, 900.0, 1000.0, 1_258_291.0, 15_728_640.0, 512e9];
        assert_eq!(all.map(size_text), ["0 B", "900 B", "1,0 KB", "1,2 MB", "15 MB", "477 GB"]);
    }

    #[test]
    fn a_click_means_the_row_it_was_made_on() {
        let mut desk = Desk::default();
        assert!(desk.add_task("a") && desk.add_task("b"));
        let b = desk.tasks[0].id;
        // Another one comes before the click is there.
        assert!(desk.add_task("c"));
        desk.check(b);
        let done: Vec<_> = desk.tasks.iter().filter(|task| task.done).map(|task| task.text.as_str()).collect();
        assert_eq!(done, ["b"]);
    }
}
