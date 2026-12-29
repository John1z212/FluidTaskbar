//! The notifications of apps: their order, and which of them are new to the user.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
    time::{Duration, SystemTime},
};

use crate::{
    clock::{Now, date_text, time_text},
    says,
    speech::say,
};

/// What a click does.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Act {
    /// The app hears this.
    Tell(String),
    /// This address is opened.
    Link(String),
    /// Only the notification goes.
    Away,
    /// Nothing that the dock could do in place of Windows.
    #[default]
    None,
}

/// A button of a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Action {
    pub name: String,
    pub act: Act,
    /// It sends what was typed.
    pub sends: bool,
}

/// What an app wants to happen with its notification.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Ways {
    pub whole: Act,
    pub buttons: Vec<Action>,
    /// Where an answer can be typed: what the app calls that, and what stands there until then.
    pub field: Option<(String, String)>,
    /// What stands in its other fields.
    pub chosen: Vec<(String, String)>,
    /// It stays until the user does something, as an alarm or a call.
    pub urgent: bool,
    /// It stays longer than others.
    pub long: bool,
    /// The number by which Windows finds whom to tell.
    pub teller: Option<u128>,
}

/// What an app told the user.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub id: u32,
    /// The name of the app, and its id.
    pub app: String,
    pub app_id: String,
    pub title: String,
    pub text: String,
    pub at: SystemTime,
    pub ways: Ways,
}

/// Everything in the list of Windows.
#[derive(Debug)]
pub struct Notes {
    list: Vec<Note>,
    /// Everything up to here was looked at.
    seen: SystemTime,
    /// What the user took away. Windows may still have it for a moment.
    gone: HashSet<u32>,
    /// The same as `seen` for single apps, by their ids in small letters.
    apps: HashMap<String, SystemTime>,
}

impl Notes {
    /// What came before `now` is not news.
    pub fn new(now: SystemTime) -> Self {
        Self { list: Vec::new(), seen: now, gone: HashSet::new(), apps: HashMap::new() }
    }

    /// Takes over the whole list. Returns whether it is another one.
    pub fn set(&mut self, mut list: Vec<Note>) -> bool {
        self.gone.retain(|id| list.iter().any(|note| note.id == *id));
        list.retain(|note| !self.gone.contains(&note.id));
        self.order(list)
    }

    fn order(&mut self, mut list: Vec<Note>) -> bool {
        let mut newest: HashMap<String, SystemTime> = HashMap::new();
        for note in &list {
            let at = newest.entry(note.app_id.clone()).or_insert(note.at);
            *at = note.at.max(*at);
        }
        list.sort_by_cached_key(|n| (Reverse(newest[&n.app_id]), n.app_id.clone(), Reverse(n.at), n.id));
        let changed = list != self.list;
        self.list = list;
        changed
    }

    /// The newest first, and those of one app together.
    pub fn list(&self) -> &[Note] {
        &self.list
    }

    pub fn get(&self, id: u32) -> Option<&Note> {
        self.list.iter().find(|note| note.id == id)
    }

    /// The user takes this one away. Returns whether it was there.
    pub fn remove(&mut self, id: u32) -> bool {
        if self.get(id).is_none() {
            return false;
        }
        self.gone.insert(id);
        let left = self.list.iter().filter(|note| note.id != id).cloned().collect();
        self.order(left)
    }

    pub fn clear(&mut self) {
        self.gone.extend(self.list.iter().map(|note| note.id));
        self.list.clear();
    }

    /// The user looks at the list.
    pub fn looked(&mut self, now: SystemTime) {
        self.seen = now;
        self.apps.clear();
    }

    /// The user looks at a window of this app.
    pub fn used(&mut self, app_id: &str, now: SystemTime) {
        self.apps.insert(app_id.to_lowercase(), now);
    }

    /// Whether there is anything new.
    pub fn any_new(&self) -> bool {
        self.list.iter().any(|note| self.is_new(note))
    }

    fn is_new(&self, note: &Note) -> bool {
        note.at > self.seen && self.apps.get(&note.app_id.to_lowercase()).is_none_or(|used| note.at > *used)
    }

    /// How many of this app are new.
    pub fn count(&self, app_id: &str) -> usize {
        let app = app_id.to_lowercase();
        self.list.iter().filter(|note| note.app_id.to_lowercase() == app && self.is_new(note)).count()
    }
}

/// How long ago something was, in few words. `then` is its local time.
pub fn when(age: Duration, then: &Now, now: &Now) -> String {
    let day = |at: &Now| (at.year, at.month, at.day);
    match age.as_secs() / 60 {
        0 => say("Vừa xong", "Just now").into(),
        minutes @ 1..60 => says!("{minutes} phút", "{minutes} min"),
        _ if day(then) == day(now) => time_text(then, false, false),
        minutes if minutes < 48 * 60 && (then.weekday + 1) % 7 == now.weekday => say("Hôm qua", "Yesterday").into(),
        _ => date_text(then),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(second: u64) -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1000 + second)
    }

    fn note(id: u32, app: &str, second: u64) -> Note {
        let text = String::new;
        Note {
            id,
            app: app.into(),
            app_id: app.into(),
            title: text(),
            text: text(),
            at: at(second),
            ways: Ways::default(),
        }
    }

    fn ids(notes: &Notes) -> Vec<u32> {
        notes.list().iter().map(|note| note.id).collect()
    }

    #[test]
    fn newest_first_grouped_by_app() {
        let mut notes = Notes::new(at(0));
        let list = vec![note(1, "Mail", 1), note(2, "Chat", 2), note(3, "Mail", 3), note(4, "Zalo", 2)];
        assert!(notes.set(list.clone()));
        assert_eq!(ids(&notes), [3, 1, 2, 4]);
        assert!(!notes.set(list), "the same list again");
        assert!(notes.remove(3) && !notes.remove(3));
        assert_eq!(ids(&notes), [2, 4, 1]);
    }

    #[test]
    fn seen_notes_clear_the_dot() {
        let mut notes = Notes::new(at(5));
        notes.set(vec![note(1, "Mail", 1)]);
        assert!(!notes.any_new(), "it was there before the dock was");
        notes.set(vec![note(1, "Mail", 1), note(2, "Mail", 6), note(3, "Mail", 7), note(4, "Zalo", 7)]);
        assert!(notes.any_new());
        assert_eq!((notes.count("MAIL"), notes.count("Zalo"), notes.count("Chat")), (2, 1, 0));
        notes.looked(at(8));
        assert!(!notes.any_new());
        assert_eq!(notes.count("mail"), 0);
    }

    #[test]
    fn using_an_app_clears_its_own_number_only() {
        let mut notes = Notes::new(at(0));
        notes.set(vec![note(1, "Mail", 1), note(2, "Zalo", 1)]);
        notes.used("mail", at(2));
        assert_eq!((notes.count("Mail"), notes.count("Zalo"), notes.any_new()), (0, 1, true));
        notes.used("Zalo", at(2));
        assert!(!notes.any_new());
        notes.set(vec![note(3, "Mail", 3)]);
        assert_eq!(notes.count("Mail"), 1);
    }

    #[test]
    fn times_are_said_in_few_words() {
        let day = |day, weekday, hour| Now { year: 2026, month: 12, day, weekday, hour, minute: 5, second: 0 };
        let now = day(24, 4, 16);
        let said = |secs, then| when(Duration::from_secs(secs), &then, &now);
        assert_eq!(said(20, now), "Vừa xong");
        assert_eq!(said(5 * 60 + 3, now), "5 phút");
        assert_eq!(said(3 * 3600, day(24, 4, 13)), "13:05");
        assert_eq!(said(20 * 3600, day(23, 3, 20)), "Hôm qua");
        assert_eq!(said(3 * 86400, day(21, 1, 9)), "T2, 21/12");
    }

    #[test]
    fn what_was_taken_away_does_not_come_back() {
        let mut notes = Notes::new(at(0));
        notes.set(vec![note(1, "a", 1), note(2, "a", 2), note(3, "b", 3)]);
        notes.remove(1);
        notes.remove(2);
        // Windows still has it for a moment.
        assert!(!notes.set(vec![note(1, "a", 1), note(2, "a", 2), note(3, "b", 3)]), "{:?}", ids(&notes));
        notes.clear();
        assert!(!notes.set(vec![note(1, "a", 1), note(3, "b", 3)]));
        assert!(notes.set(vec![note(3, "b", 3), note(4, "b", 4)]));
        assert_eq!(notes.list().len(), 1);
    }
}
