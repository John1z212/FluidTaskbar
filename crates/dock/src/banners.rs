//! The notifications Windows would show on the screen, in the glass of the dock over the
//! clock. Every button presses the one of Windows, which is still there but not seen.

use std::{
    collections::{BTreeMap, HashMap},
    rc::Rc,
    time::{Duration, Instant},
};

use dock_core::{
    apps::AppKey,
    notes::{Action, Note},
    options::Toggle,
    row::ItemKey,
    toasts::{Button, Press, Toast},
};
use dock_render::Align;
use dock_system::{
    actions::{let_others_front, open},
    activate::can,
    notifications::Fresh,
    toasts::{Toasts, usual_time},
};

use crate::{
    board::{Card, L, R, WIDE},
    content::Content,
    news::{News, tell},
    page::{FILL, Face, INK, LINE, Page, SOFT, Then, Width, block, id, text},
    panels::Panel,
    text_field::TextField,
};

/// So many are seen at once.
const MOST: usize = 3;
/// Some ask for more time than the user has chosen, and get this from Windows.
const LONGER: Duration = Duration::from_secs(25);
/// How long one stays at least once the pointer has left it.
const AFTER: Duration = Duration::from_millis(2500);
/// What nobody has seen for so long, as another panel is open, only goes on the list.
const OLD: Duration = Duration::from_secs(20);
/// After so long one that was put away, but is still there, is told to go once more.
const STUBBORN: Duration = Duration::from_secs(3);
/// So long Windows may still bring one that came while its window took none.
const LATE: Duration = Duration::from_secs(330);
const BUTTON: f32 = 32.0;
const GAP: f32 = 6.0;
/// Room for the button that sends an answer.
const SEND: f32 = 74.0;

struct Banner {
    toast: Toast,
    came: Instant,
    /// `None` until it shows, and for what stays.
    until: Option<Instant>,
    /// Its app wants it to stay longer.
    long: bool,
}

impl Banner {
    fn new(toast: Toast, came: Instant) -> Self {
        Self { toast, came, until: None, long: false }
    }
}

#[derive(Default)]
pub struct Banners {
    watch: Option<Toasts>,
    /// The apps with their own that it was told of.
    apps: BTreeMap<String, bool>,
    list: Vec<Banner>,
    /// What is there now, also if it was put away.
    now: Vec<Toast>,
    /// Those that were put away, and when. Windows may still have them for a moment.
    gone: HashMap<u64, (Toast, Instant)>,
    /// The window of Windows takes no new ones now.
    pub stuck: bool,
    /// What was shown from the list meanwhile. Windows brings it once more when it can.
    told: Vec<(Note, Instant)>,
}

impl Banners {
    pub fn any(&self) -> bool {
        !self.list.is_empty()
    }

    fn get(&self, key: u64) -> Option<&Toast> {
        self.list.iter().map(|banner| &banner.toast).find(|toast| toast.key == key)
    }
}

/// Whether Windows brings here what was shown from its list already.
fn is_same(toast: &Toast, note: &Note) -> bool {
    toast.exe.is_empty() && toast.app == note.app && toast.title == note.title && toast.text.starts_with(&note.text)
}

/// One from the list of Windows as Windows would show it.
fn toast_of(note: &Note) -> Toast {
    let ways = &note.ways;
    // What is typed stands before the button that sends it.
    let sends = ways.buttons.iter().position(|button| button.sends).unwrap_or(0);
    let button =
        |(n, one): (usize, &Action)| Button { part: 2 * n + 2, name: one.name.clone(), on: can(&one.act, ways) };
    let buttons: Vec<Button> = ways.buttons.iter().enumerate().map(button).collect();
    let answers = buttons.get(sends).is_some_and(|button| button.on);
    Toast {
        // Far from the numbers that count the messages of apps.
        key: u64::MAX - u64::from(note.id),
        app: note.app.clone(),
        title: note.title.clone(),
        text: note.text.clone(),
        urgent: ways.urgent,
        field: ways.field.as_ref().filter(|_| answers).map(|(_, hint)| (2 * sends + 1, hint.clone())),
        buttons,
        note: Some(note.id),
        ..Toast::default()
    }
}

/// Which of those that are there now a click on `toast` is for: itself, or for an earlier message
/// of an app the last one of the same person, as that opens the same chat.
fn stands_for(toast: &Toast, there: &[Toast]) -> Option<u64> {
    if toast.exe.is_empty() || there.iter().any(|now| now.key == toast.key) {
        return Some(toast.key);
    }
    there.iter().find(|now| now.exe == toast.exe && now.title == toast.title).map(|now| now.key)
}

impl Content {
    /// Takes over the notifications of Windows, or gives them back.
    pub fn want_banners(&mut self) {
        let wanted = self.config.options[Toggle::Banners] && !cfg!(test);
        if !wanted {
            self.banners = Banners::default();
        } else if self.banners.watch.is_none() {
            self.banners.watch = Toasts::new(|heard| tell(News::Toasts(heard)));
        }
        if self.banners.apps != self.config.frames {
            self.banners.apps = self.config.frames.clone();
            self.banners.watch.iter().for_each(|watch| watch.set_apps(self.banners.apps.clone()));
        }
    }

    /// Those that Windows would show now.
    pub fn take_toasts(&mut self, toasts: Vec<Toast>, now: Instant) {
        let Banners { list, gone, now: there, told, watch, .. } = &mut self.banners;
        there.clone_from(&toasts);
        told.retain(|(_, since)| now < *since + LATE);
        gone.retain(|key, _| toasts.iter().any(|toast| toast.key == *key));
        // An app says the next thing in the same window. What it said before stays for its time.
        let mut before: HashMap<String, usize> = HashMap::new();
        for banner in list
            .iter()
            .filter(|banner| banner.toast.note.is_none() && toasts.iter().all(|toast| toast.key != banner.toast.key))
        {
            *before.entry(banner.toast.exe.clone()).or_default() += 1;
        }
        list.retain(|Banner { toast, .. }| {
            if toast.note.is_some() || toasts.iter().any(|now| now.key == toast.key) {
                return true;
            }
            let Some(left) = before.get_mut(&toast.exe) else { return false };
            *left -= 1;
            // Only the latest, or many in a row would go on for minutes.
            !toast.exe.is_empty() && *left < MOST - 1 && toasts.iter().any(|now| now.exe == toast.exe)
        });
        for toast in toasts {
            // Another message of an app may come in place of the one before.
            let other =
                |known: &Toast| !toast.exe.is_empty() && (&known.title, &known.text) != (&toast.title, &toast.text);
            gone.retain(|key, (known, _)| *key != toast.key || !other(known));
            if gone.contains_key(&toast.key) {
                continue;
            }
            match list.iter_mut().find(|known| known.toast.key == toast.key) {
                Some(known) if other(&known.toast) => *known = Banner::new(toast, now),
                Some(known) => known.toast = toast,
                None if let Some(at) = told.iter().position(|(note, _)| is_same(&toast, note)) => {
                    told.remove(at);
                    watch.iter().for_each(|watch| watch.press(toast.key, Press::Away));
                    gone.insert(toast.key, (toast, now));
                }
                None => list.push(Banner::new(toast, now)),
            }
        }
        let answers = self.panels.answers.filter(|key| self.banners.get(*key).is_some());
        self.panels.answers = answers;
    }

    /// Shows those of the list that Windows does not show, or not now.
    pub fn show_notes(&mut self, fresh: &[Fresh], now: Instant) {
        if !self.config.options[Toggle::Banners] {
            return;
        }
        let Banners { list, told, stuck, .. } = &mut self.banners;
        for one in fresh {
            let Some(note) = self.inbox.notes.get(one.id) else { continue };
            if !one.unshown && !*stuck {
                // It is there already. Only here it says for how long.
                if let Some(banner) = list.iter_mut().find(|banner| note.ways.long && is_same(&banner.toast, note)) {
                    (banner.long, banner.until) = (true, None);
                }
                continue;
            }
            if !one.unshown {
                told.push((note.clone(), now));
            }
            // Only the latest, or many in a row would go on for minutes.
            let mut others =
                list.iter().enumerate().filter(|(_, banner)| banner.toast.note.is_some() && !banner.toast.urgent);
            if let (Some((oldest, _)), true) = (others.next(), others.count() + 1 >= MOST) {
                list.remove(oldest);
            }
            list.push(Banner { long: note.ways.long, ..Banner::new(toast_of(note), now) });
        }
    }

    /// Those from the list go when they are no longer on it.
    pub fn keep_noted(&mut self) {
        let notes = &self.inbox.notes;
        self.banners.list.retain(|banner| banner.toast.note.is_none_or(|id| notes.get(id).is_some()));
    }

    /// Puts away what has been there long enough, but not while the pointer is on it or the
    /// user types an answer. Returns when to come back.
    pub fn mind_banners(&mut self, now: Instant, hovered: bool) -> Option<Instant> {
        let (open, busy) = (self.panels.open.as_ref(), hovered || self.panels.answers.is_some());
        let (shows, listed) = (open == Some(&Panel::Banner), open == Some(&Panel::Notes));
        let (mut old, mut next) = (Vec::new(), None);
        let mut at = |then: Instant| next = Some(next.map_or(then, |next: Instant| next.min(then)));
        for (n, banner) in self.banners.list.iter_mut().enumerate() {
            if shows && n < MOST {
                let stays = if banner.long { usual_time().max(LONGER) } else { usual_time() };
                let until = banner.until.get_or_insert(now + stays);
                if busy {
                    *until = (*until).max(now + AFTER);
                }
            }
            let until = banner.until.unwrap_or(banner.came + OLD);
            if banner.toast.urgent {
            } else if now >= until || listed {
                old.push(banner.toast.key);
            } else {
                at(until);
            }
        }
        old.into_iter().for_each(|key| self.press_banner(key, Press::Away));
        let Banners { watch, list, gone, .. } = &mut self.banners;
        gone.retain(|key, (toast, since)| {
            if now < *since + STUBBORN {
                at(*since + STUBBORN);
                return true;
            }
            if toast.urgent {
                // Better once more than an alarm that nobody can end.
                list.push(Banner::new(toast.clone(), now));
                return false;
            }
            *since = now;
            at(now + STUBBORN);
            watch.iter().for_each(|watch| watch.press(*key, Press::Away));
            true
        });
        next
    }

    /// Whether one that has not been seen must not wait until another panel closes.
    pub fn is_called(&self) -> bool {
        self.banners.list.iter().any(|banner| banner.toast.urgent && banner.until.is_none())
    }

    /// Does what the user wants with one. It goes at once, whatever Windows still does.
    fn press_banner(&mut self, key: u64, what: Press) {
        let Banners { watch, list, gone, now: there, .. } = &mut self.banners;
        let Some(at) = list.iter().position(|banner| banner.toast.key == key) else { return };
        let toast = list.remove(at).toast;
        if let Some(id) = toast.note {
            if self.panels.answers == Some(key) {
                self.panels.answers = None;
            }
            match what {
                Press::Body => _ = self.open_note(id),
                Press::Button(n, typed) => _ = self.act_on_note(id, Some(n), typed),
                // An alarm is over then. All others stay on the list unless they were opened.
                Press::Away if toast.urgent => self.drop_note(id),
                Press::Away => {}
            }
            return;
        }
        gone.insert(key, (toast.clone(), Instant::now()));
        if self.panels.answers == Some(key) {
            self.panels.answers = None;
        }
        let Some(watch) = watch else { return };
        if what == Press::Away {
            return watch.press(key, what);
        }
        // The app is opened by a program that the user has not touched.
        let_others_front();
        match stands_for(&toast, there) {
            Some(key) => watch.press(key, what),
            // Its window tells of somebody else by now.
            None => open(&toast.exe, |_| {}),
        }
    }

    /// Sends what was typed below a notification.
    pub fn answer(&mut self) -> Then {
        let Some(key) = self.panels.answers else { return Then::Stay };
        let typed = self.shelf.field.text().to_string();
        if let Some(send) = self.banners.get(key).and_then(send_of) {
            self.press_banner(key, Press::Button(send, Some(typed)));
        }
        Then::Stay
    }

    pub fn banner_page(&self, width: Width) -> Option<Page> {
        let mut page = Page { over: Some(ItemKey::Clock), aside: true, keeps: Some(id("banner")), ..Page::default() };
        let mut y = 8.0;
        for (n, banner) in self.banners.list.iter().take(MOST).enumerate() {
            let (toast, key, new) = (&banner.toast, banner.toast.key, page.parts.len());
            if n > 0 {
                page.put(("line", key), [L, y, R, y + 1.0], block(0.0, LINE));
                y += 5.0;
            }
            let note = self.inbox.notes.list().iter().find(|note| note.app == toast.app && note.title == toast.title);
            let known = self.start.apps.iter().find(|known| known.name == toast.app).map(|known| known.key.clone());
            let own = (!toast.exe.is_empty()).then(|| AppKey::new(None, &toast.exe));
            let icon = note.and_then(|note| self.icon_for(&note.app_id)).or(known).or(own);
            let card = Card {
                key: ("banner", key),
                app: &toast.app,
                title: &toast.title,
                text: &toast.text,
                when: String::new(),
                icon,
                ground: Face::Area,
            };
            y = self.card(
                card,
                y,
                &mut page,
                width,
                move |content| {
                    content.press_banner(key, Press::Body);
                    Then::Stay
                },
                move |content| {
                    content.press_banner(key, Press::Away);
                    Then::Stay
                },
            );
            y = self.put_buttons(toast, y, &mut page, width);
            page.parts[new..].iter_mut().for_each(|part| part.slides = Some(n as u32));
            if let Some(whole) = page.parts[new..].iter_mut().find(|part| part.id == id((("banner", key), "whole"))) {
                whole.swipe = Some(Rc::new(move |content| {
                    content.press_banner(key, Press::Away);
                    Then::Stay
                }));
            }
        }
        page.size = (WIDE, y + 8.0);
        self.banners.any().then_some(page)
    }

    /// The buttons of one from `top` down, and where an answer is typed. Returns where that ends.
    fn put_buttons(&self, toast: &Toast, top: f32, page: &mut Page, width: Width) -> f32 {
        let (key, mut y) = (toast.key, top);
        let (answers, send) = (self.panels.answers == Some(key), send_of(toast));
        let put = |page: &mut Page, n: usize, [l, t, r, b]: [f32; 4]| {
            let mut button = toast.buttons[n].clone();
            // Windows cannot know yet what is typed here.
            button.on |= answers && send == Some(n) && !self.shelf.field.text().is_empty();
            let named = |what| ("button", key, n, what);
            let part = page.put(named("ground"), [l, t, r, b], block(9.0, FILL));
            if button.on {
                part.does(move |content| {
                    let typed = content.panels.answers == Some(key);
                    let typed = typed.then(|| content.shelf.field.text().to_string());
                    content.press_banner(key, Press::Button(n, typed));
                    Then::Stay
                });
            }
            let ink = if button.on { INK } else { SOFT.map(|part| part * 0.6) };
            page.put(
                named("name"),
                [l + 6.0, t, r - 6.0, b],
                text(&*button.name, 12.5, 600, ink, r - l - 12.0, Align::Middle),
            );
        };
        if let (Some((_, hint)), Some(send)) = (&toast.field, send) {
            let place = [L, y, R - SEND - GAP, y + 36.0];
            if answers {
                self.shelf.field.put(page, place, '\u{E97A}', hint, self.caret(), width);
            } else {
                TextField::default().put(page, place, '\u{E97A}', hint, (self.caret().0, false), width);
                page.put(("answer", key), place, Face::Area).does(move |content| {
                    (content.panels.answers, content.shelf.field) = (Some(key), TextField::default());
                    content.panels.wake_caret();
                    Then::Stay
                });
            }
            put(page, send, [R - SEND, y, R, y + 36.0]);
            y += 36.0 + GAP;
        }
        let others: Vec<usize> = (0..toast.buttons.len()).filter(|n| Some(*n) != send).collect();
        for row in others.chunks(3) {
            let wide = (R - L + GAP) / row.len() as f32;
            for (at, n) in row.iter().enumerate() {
                let l = L + at as f32 * wide;
                put(page, *n, [l, y, l + wide - GAP, y + BUTTON]);
            }
            y += BUTTON + GAP;
        }
        y
    }
}

/// The button that sends what was typed: the one after the field.
fn send_of(toast: &Toast) -> Option<usize> {
    let (field, _) = toast.field.as_ref()?;
    toast.buttons.iter().position(|button| button.part > *field)
}

#[cfg(test)]
mod tests {
    use dock_core::notes::{Act, Ways};

    use super::*;
    use crate::panels::tests::{content, says, write};

    fn toast(key: u64, urgent: bool) -> Toast {
        let button = |part, name: &str| Button { part, name: name.into(), on: true };
        Toast {
            key,
            app: "Chat".into(),
            title: format!("Friend {key}"),
            text: "Tonight?".into(),
            urgent,
            buttons: vec![button(5, "Gửi"), button(7, "Mở")],
            field: Some((4, "Trả lời".into())),
            whole: 0,
            exe: String::new(),
            cross: Some(3),
            note: None,
        }
    }

    fn note(id: u32, title: &str) -> Note {
        let (app, title, text) = ("Chat".into(), title.into(), "Tonight?".into());
        Note { id, app, app_id: "Chat!1".into(), title, text, at: std::time::SystemTime::now(), ways: Ways::default() }
    }

    #[test]
    fn what_windows_does_not_show_comes_from_its_list() {
        let (mut content, now) = (content().0, Instant::now());
        content.config.options[Toggle::Banners] = true;
        let shown = |content: &Content| content.banners.list.iter().map(|one| one.toast.note).collect::<Vec<_>>();
        let fresh = |id, unshown| Fresh { id, unshown, urgent: false };
        content.take_notes(Some((1..=6).map(|id| note(id, &format!("Friend {id}"))).collect()));
        // Windows shows it itself.
        content.show_notes(&[fresh(1, false)], now);
        assert_eq!(shown(&content), []);
        content.show_notes(&[fresh(1, true), fresh(99, true)], now);
        assert_eq!(shown(&content), [Some(1)]);
        // What Windows tells of leaves it alone, and only the latest stay.
        content.take_toasts(vec![toast(1, false)], now);
        content.take_toasts(Vec::new(), now);
        content.show_notes(&[fresh(2, true), fresh(3, true), fresh(4, true)], now);
        assert_eq!(shown(&content), [Some(2), Some(3), Some(4)]);
        // It goes by itself, with a click on its cross, and with the one on the list.
        content.panels.open = Some(Panel::Banner);
        let until = content.mind_banners(now, false).unwrap();
        content.press_banner(u64::MAX - 3, Press::Away);
        content.take_notes(Some((3..=6).map(|id| note(id, "Friend")).collect()));
        assert_eq!(shown(&content), [Some(4)]);
        content.mind_banners(until, false);
        assert!(!content.banners.any() && content.banners.gone.is_empty());
        assert!(content.inbox.notes.get(4).is_some(), "it stays on the list");
        // Not if the user wants none.
        content.config.options[Toggle::Banners] = false;
        content.show_notes(&[fresh(5, true)], now);
        assert!(!content.banners.any());
    }

    #[test]
    fn one_from_the_list_has_its_buttons_its_time_and_a_place_to_answer() {
        let (mut content, now) = (content().0, Instant::now());
        content.config.options[Toggle::Banners] = true;
        let button = |name: &str, act, sends| Action { name: name.into(), act, sends };
        let tell = |what: &str| Act::Tell(what.into());
        let ways = Ways {
            buttons: vec![button("Mở", tell("open"), false), button("Gửi", tell("send"), true)],
            field: Some(("answer".into(), "Trả lời".into())),
            long: true,
            teller: Some(7),
            ..Ways::default()
        };
        let toast = toast_of(&Note { ways: ways.clone(), ..note(1, "Mai") });
        assert_eq!((send_of(&toast), toast.buttons.iter().all(|button| button.on)), (Some(1), true));
        // Nobody to tell: both buttons are grey, and no place to type for nothing.
        let toast = toast_of(&Note { ways: Ways { teller: None, ..ways.clone() }, ..note(1, "Mai") });
        assert!(toast.field.is_none() && toast.buttons.iter().all(|button| !button.on));
        // It stays longer, and an alarm until it is put away, with which it is over.
        let alarm = Note { ways: Ways { urgent: true, ..ways.clone() }, ..note(2, "7:00") };
        content.take_notes(Some(vec![Note { ways, ..note(1, "Mai") }, alarm]));
        let fresh = |id, urgent| Fresh { id, unshown: true, urgent };
        content.show_notes(&[fresh(1, false), fresh(2, true)], now);
        content.panels.open = Some(Panel::Banner);
        assert_eq!(content.mind_banners(now, false), Some(now + LONGER));
        content.mind_banners(now + LONGER, false);
        assert_eq!(content.banners.list.iter().map(|one| one.toast.note).collect::<Vec<_>>(), [Some(2)]);
        content.press_banner(u64::MAX - 2, Press::Away);
        assert!(!content.banners.any() && content.inbox.notes.get(2).is_none() && content.inbox.notes.get(1).is_some());
    }

    #[test]
    fn what_was_old_after_all_makes_room_for_the_new_one() {
        let (mut content, now) = (content().0, Instant::now());
        let says = |text: &str| Toast { exe: r"C:\Zalo.exe".into(), text: text.into(), ..toast(1, false) };
        let shown =
            |content: &Content| content.banners.list.iter().map(|one| one.toast.text.clone()).collect::<Vec<_>>();
        content.take_toasts(vec![says("cũ")], now);
        content.take_toasts(vec![says("mới")], now);
        assert_eq!(shown(&content), ["mới"]);
        // The user has put the old one away by then: the new one comes all the same.
        content.press_banner(1, Press::Away);
        content.take_toasts(vec![says("mới")], now);
        assert_eq!(shown(&content), [""; 0]);
        content.take_toasts(vec![says("mới nữa")], now);
        assert_eq!(shown(&content), ["mới nữa"]);
    }

    #[test]
    fn what_came_while_the_window_of_windows_was_stuck_is_not_shown_twice() {
        let (mut content, now) = (content().0, Instant::now());
        content.config.options[Toggle::Banners] = true;
        content.banners.stuck = true;
        content.take_notes(Some(vec![note(1, "Friend 1")]));
        content.show_notes(&[Fresh { id: 1, unshown: false, urgent: false }], now);
        assert_eq!(content.banners.list.len(), 1);
        content.press_banner(u64::MAX - 1, Press::Away);
        // Windows brings it later, and then another one that says the same.
        content.banners.stuck = false;
        content.take_toasts(vec![toast(1, false)], now);
        assert!(!content.banners.any());
        content.take_toasts(Vec::new(), now);
        content.take_toasts(vec![Toast { key: 2, ..toast(1, false) }], now);
        assert_eq!(content.banners.list.len(), 1);
    }

    #[test]
    fn a_banner_goes_by_itself_but_not_under_the_pointer_and_an_alarm_stays() {
        let (mut content, now) = (content().0, Instant::now());
        content.take_toasts(vec![toast(1, false), toast(2, true)], now);
        assert!(content.is_called(), "an alarm comes over whatever is open");
        content.panels.open = Some(Panel::Banner);
        let until = content.mind_banners(now, false).unwrap();
        assert_eq!(until, now + usual_time());
        assert!(!content.is_called());
        let late = until + Duration::from_secs(60);
        content.mind_banners(late, true);
        assert_eq!(content.banners.list.len(), 2, "the pointer is on it");
        assert_eq!(content.mind_banners(late, false), Some(late + AFTER));
        content.mind_banners(late + AFTER, false);
        assert_eq!(content.banners.list.iter().map(|one| one.toast.key).collect::<Vec<_>>(), [2]);
        // Windows still has it for a moment.
        content.take_toasts(vec![toast(1, false), toast(2, true)], late + AFTER);
        assert_eq!(content.banners.list.len(), 1);
        // An alarm that does not end after a click comes back.
        content.press_banner(2, Press::Away);
        assert!(!content.banners.any());
        content.mind_banners(Instant::now() + STUBBORN, false);
        assert!(content.banners.any());
        content.take_toasts(Vec::new(), now);
        assert!(!content.banners.any() && content.banners.gone.is_empty());
    }

    #[test]
    fn many_messages_in_a_row_stand_below_each_other_and_the_oldest_make_room() {
        let (mut content, now) = (content().0, Instant::now());
        let says = |key, who: &str| Toast { exe: r"C:\Zalo.exe".into(), title: who.into(), ..toast(key, false) };
        let shown = |content: &Content| content.banners.list.iter().map(|one| one.toast.key).collect::<Vec<_>>();
        for key in 1..=5 {
            content.take_toasts(vec![toast(90, false), says(key, "Mai")], now);
        }
        assert_eq!(shown(&content), [90, 3, 4, 5]);
        // One that was put away does not come back, and a click on an earlier one is for the last.
        content.press_banner(5, Press::Away);
        content.take_toasts(vec![toast(90, false), says(5, "Mai")], now);
        assert_eq!(shown(&content), [90, 3, 4]);
        let there = &content.banners.now;
        assert_eq!((stands_for(&says(3, "Mai"), there), stands_for(&says(3, "Lan"), there)), (Some(5), None));
        assert_eq!(stands_for(&toast(7, false), there), Some(7));
        // The app takes its window away, as when the user opens it.
        content.take_toasts(vec![toast(90, false)], now);
        assert_eq!(shown(&content), [90]);
    }

    #[test]
    fn what_waits_too_long_behind_another_panel_only_goes_on_the_list() {
        let (mut content, now) = (content().0, Instant::now());
        content.take_toasts(vec![toast(1, false)], now);
        content.panels.open = Some(Panel::Settings);
        assert_eq!(content.mind_banners(now, false), Some(now + OLD));
        content.mind_banners(now + OLD, false);
        assert!(!content.banners.any());
        content.banners.gone.clear();
        content.take_toasts(vec![toast(3, false)], now);
        content.panels.open = Some(Panel::Notes);
        content.mind_banners(now, false);
        assert!(!content.banners.any(), "the list shows it already");
    }

    #[test]
    fn three_are_seen_and_an_answer_takes_the_keyboard() {
        let (mut content, now) = (content().0, Instant::now());
        content.take_toasts((1..=4).map(|key| toast(key, false)).collect(), now);
        content.panels.open = Some(Panel::Banner);
        let width = &mut |text: &str, size: f32, _: u16| text.chars().count() as f32 * size * 0.5;
        let page = content.banner_page(width).unwrap();
        let titles = says(&page).into_iter().filter(|text| text.starts_with("Friend")).collect::<Vec<_>>();
        assert_eq!(titles, ["Friend 1", "Friend 2", "Friend 3"]);
        assert!(!content.panels.wants_keys(), "it must not take the keyboard from the user");
        let field = page.parts.iter().find(|part| part.id == id(("answer", 1_u64))).unwrap();
        field.click.clone().unwrap()(&mut content);
        assert!(content.panels.wants_keys());
        write(&mut content, "có");
        assert_eq!(content.shelf.field.text(), "có");
        content.add_typed();
        assert!(!content.panels.wants_keys());
        assert_eq!(content.banners.list.len(), 3);
        assert_eq!(content.banners.gone.keys().collect::<Vec<_>>(), [&1]);
    }

    #[test]
    fn a_program_that_is_nowhere_else_has_its_icon_on_its_banner() {
        let mut content = content().0;
        content.take_toasts(vec![Toast { exe: r"D:\Lạ\La.exe".into(), ..toast(1, false) }], Instant::now());
        content.panels.open = Some(Panel::Banner);
        let page = content.banner_page(&mut |_: &str, _: f32, _: u16| 50.0).unwrap();
        let app = page.parts.iter().find_map(|part| if let Face::Icon(app) = &part.face { Some(app) } else { None });
        assert!(content.start.order(app.unwrap(), 32).is_some());
        let store = AppKey::new(Some("Some.App_1!x"), "");
        assert!(content.start.order(&store, 32).is_none(), "there is no file to take it from");
    }

    #[test]
    fn a_banner_is_pushed_away_to_the_right() {
        let (mut content, now) = (content().0, Instant::now());
        content.take_toasts(vec![toast(1, false), toast(2, false)], now);
        content.panels.open = Some(Panel::Banner);
        let page = content.banner_page(&mut |text: &str, _: f32, _: u16| text.len() as f32 * 6.0).unwrap();
        let bubble = &mut content.panels.bubble;
        bubble.show(page, 0.0, 900.0, |_| None);
        let x = |bubble: &crate::bubble::Bubble, key: u64| {
            let icon = id((("banner", key), "icon"));
            bubble.parts().find(|shown| shown.part.id == icon).unwrap().rect[0]
        };
        while bubble.step(0.01) {}
        let rest = (x(bubble, 1), x(bubble, 2));
        let mut push = |by: f32| {
            bubble.pointer(Some((150.0, 20.0)));
            bubble.press(true, false);
            bubble.pointer(Some((150.0 + by, 20.0)));
            bubble.step(0.01);
            assert_eq!((x(bubble, 1), x(bubble, 2)), (rest.0 + by.max(0.0), rest.1), "only the held one moves");
            bubble.press(false, false)
        };
        assert!(push(40.0).is_none(), "not far enough");
        push(90.0).unwrap()(&mut content);
        assert_eq!(content.banners.list.iter().map(|one| one.toast.key).collect::<Vec<_>>(), [2]);
    }
}
