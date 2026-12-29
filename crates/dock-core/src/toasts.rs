//! The notifications that are on the screen now, as Windows describes the parts of them.

use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Text,
    Button,
    Field,
    Choice,
    Other,
}

/// One part, in the order they stand in the window.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub kind: Kind,
    /// What Windows calls it, and what it says.
    pub id: String,
    pub name: String,
    pub on: bool,
    /// The same for the same part. Only whole notifications have one.
    pub key: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Button {
    /// Which of the parts it is.
    pub part: usize,
    pub name: String,
    pub on: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Toast {
    pub key: u64,
    /// The program that drew it itself; empty for those of Windows.
    pub exe: String,
    pub app: String,
    pub title: String,
    pub text: String,
    /// It stays until the user does something, as an alarm or a call.
    pub urgent: bool,
    pub buttons: Vec<Button>,
    /// Where an answer can be typed, and what stands there until then.
    pub field: Option<(usize, String)>,
    /// The whole of it, and what puts it away.
    pub whole: usize,
    pub cross: Option<usize>,
    /// Its number in the list of Windows, if it comes from there and nobody else shows it.
    pub note: Option<u32>,
}

/// What the user does with one.
#[derive(Clone, Debug, PartialEq)]
pub enum Press {
    Body,
    /// This one of its buttons, with what was typed.
    Button(usize, Option<String>),
    Away,
}

/// Whether an app tells of a call: that one is for the app itself.
fn is_call(parts: &[Part]) -> bool {
    const CALLS: [&str; 9] =
        ["nghe", "từ chối", "chấp nhận", "answer", "decline", "accept", "reject", "cuộc gọi đến", "incoming call"];
    let says = |part: &Part| part.name.trim().to_lowercase();
    parts.iter().any(|part| CALLS.iter().any(|word| says(part).starts_with(word)) && part.kind != Kind::Text)
}

/// Programs that guard the computer: what they ask the user in a window of theirs has to be
/// answered there.
const GUARDS: [&str; 1] = ["avpui.exe"];

/// Whether what an app draws is for the app itself: a call, or a question of a guard.
pub fn is_its_own(parts: &[Part], exe: &str) -> bool {
    const CLOSE: [&str; 5] = ["close", "đóng", "dismiss", "hide", "ẩn"];
    let guard = GUARDS.iter().any(|guard| exe.to_lowercase().ends_with(guard));
    let asks = |part: &Part| {
        let name = part.name.trim().to_lowercase();
        let closes = is_sign(&name) || part.id.to_lowercase().contains("close") || CLOSE.contains(&&*name);
        matches!(part.kind, Kind::Button | Kind::Field | Kind::Choice) && part.on && !closes
    };
    is_call(parts) || guard && parts.iter().any(asks)
}

/// What an app says in a window of its own that looks like a notification. `None` without any
/// text, or if it is for the app itself.
pub fn own(parts: &[Part], exe: &str, app: &str) -> Option<Toast> {
    if is_its_own(parts, exe) {
        return None;
    }
    let mut texts: Vec<(usize, &str)> = Vec::new();
    for (n, part) in parts.iter().enumerate().filter(|(_, part)| part.kind == Kind::Text) {
        let text = part.name.trim();
        // Its own name stands above it anyway, and some tell the same twice.
        if !is_sign(text) && !closes(parts, n) && text != app && texts.iter().all(|(_, known)| *known != text) {
            texts.push((n, text));
        }
    }
    let (&(_, title), rest) = texts.split_first()?;
    // The first one may stand in a frame around the message, where a click does nothing.
    let &(whole, _) = texts.iter().max_by_key(|(_, text)| text.chars().count())?;
    let text = rest.iter().map(|(_, text)| *text).collect::<Vec<_>>().join(" ");
    // What comes next in the same window is another one.
    let key = (title.bytes().chain([0]).chain(text.bytes()))
        .fold(0xcbf2_9ce4_8422_2325, |key: u64, byte| (key ^ u64::from(byte)).wrapping_mul(0x100_0000_01b3));
    let (exe, app, title) = (exe.into(), app.into(), title.into());
    Some(Toast { key, exe, app, title, text, whole, ..Toast::default() })
}

/// Tells one message of an app from the next in the same window. Zalo sets the size of its
/// window anew for each, which then differs by a pixel or two, also if they say the same.
pub struct Says {
    said: u64,
    size: (i32, i32),
    since: Instant,
    /// When the size changed while the text did not.
    grown: Option<Instant>,
}

impl Says {
    /// The text and the size may change one after the other for the same message.
    const APART: Duration = Duration::from_millis(300);

    pub fn new(said: u64, size: (i32, i32), now: Instant) -> Self {
        Self { said, size, since: now, grown: None }
    }

    /// Whether this is what was said last.
    pub fn is(&self, said: u64) -> bool {
        self.said == said
    }

    /// Whether what stands there now is a new message.
    pub fn is_new(&mut self, said: u64, size: (i32, i32), now: Instant) -> bool {
        if said != self.said {
            *self = Self::new(said, size, now);
            return true;
        }
        let again = self.grown.take_if(|at| now.duration_since(*at) >= Self::APART);
        self.since = again.unwrap_or(self.since);
        if size != self.size {
            self.size = size;
            if now.duration_since(self.since) >= Self::APART {
                self.grown.get_or_insert(now);
            }
        }
        again.is_some()
    }
}

/// Whether this one letter is the cross of the window: some fonts of signs draw it for a plain letter.
fn closes(parts: &[Part], n: usize) -> bool {
    let button = n.checked_sub(1).is_some_and(|before| parts[before].id.to_lowercase().contains("close"));
    button && parts[n].name.trim().chars().count() == 1
}

/// Signs from a font of signs say nothing.
fn is_sign(text: &str) -> bool {
    text.chars().all(|c| ('\u{E000}'..='\u{F8FF}').contains(&c) || c.is_whitespace())
}

pub fn toasts(parts: &[Part]) -> Vec<Toast> {
    let mut all: Vec<Toast> = Vec::new();
    // Texts without an id of their own belong to the button or field before them.
    let mut inside = false;
    for (n, part) in parts.iter().enumerate() {
        if part.id.ends_with("ToastView") {
            let urgent = part.id != "NormalToastView";
            all.push(Toast { key: part.key, urgent, whole: n, ..Default::default() });
            inside = false;
            continue;
        }
        let Some(toast) = all.last_mut() else { continue };
        let name = part.name.trim().to_string();
        match (part.kind, &*part.id) {
            (Kind::Text, "SenderName") => toast.app = name,
            (Kind::Text, "Title") => toast.title = name,
            (Kind::Text, "") if inside => continue,
            (Kind::Text, "VerbText" | "PlaceholderTextContentPresenter") => {}
            (Kind::Text, _) if !is_sign(&name) => {
                toast.text.push_str(if toast.text.is_empty() { "" } else { " " });
                toast.text.push_str(&name);
            }
            (Kind::Button, "SettingsButton") => {}
            (Kind::Button, "DismissButton") => toast.cross = Some(n),
            (Kind::Button, _) => toast.buttons.push(Button { part: n, name, on: part.on }),
            (Kind::Field, _) if toast.field.is_none() => toast.field = Some((n, name)),
            _ => {}
        }
        inside = matches!(part.kind, Kind::Button | Kind::Field | Kind::Choice) || inside && part.kind == Kind::Other;
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts(all: &[(Kind, &str, &str)]) -> Vec<Part> {
        let part = |(n, (kind, id, name)): (usize, &(Kind, &str, &str))| Part {
            kind: *kind,
            id: id.to_string(),
            name: name.to_string(),
            on: true,
            key: n as u64,
        };
        all.iter().enumerate().map(part).collect()
    }

    #[test]
    fn a_notification_is_read_as_windows_builds_it() {
        use Kind::*;
        let read = toasts(&parts(&[
            (Other, "ToastCenterScrollViewer", ""),
            (Other, "NormalToastView", "New notification from Chat"),
            (Other, "AppLogo", ""),
            (Text, "SenderName", "Chat"),
            (Button, "SettingsButton", "Settings"),
            (Text, "", "\u{e10c}"),
            (Button, "DismissButton", "Move"),
            (Text, "DismissTextBlock", "\u{e711}"),
            (Text, "Title", "Mai"),
            (Text, "MessageText", "Tối nay?"),
            (Text, "", "Ảnh"),
            (Field, "Edit", "Trả lời"),
            (Field, "", "Trả lời"),
            (Other, "ContentElement", ""),
            (Text, "PlaceholderTextContentPresenter", "Trả lời"),
            (Button, "BuddyButton", "Gửi"),
            (Text, "", "Gửi"),
            (Button, "VerbButton", "Mở"),
            (Text, "VerbText", "Mở"),
            (Other, "PriorityToastView", "New notification from Clock"),
            (Text, "SenderName", "Clock"),
            (Text, "Title", "7:00"),
            (Choice, "", "5 phút"),
            (Text, "", "5 phút"),
            (Button, "VerbButton", "Tắt"),
        ]));
        assert_eq!(read.len(), 2);
        let (chat, clock) = (&read[0], &read[1]);
        assert_eq!((&*chat.app, &*chat.title, &*chat.text, chat.urgent), ("Chat", "Mai", "Tối nay? Ảnh", false));
        assert_eq!(chat.buttons.iter().map(|b| (b.part, &*b.name)).collect::<Vec<_>>(), [(15, "Gửi"), (17, "Mở")]);
        assert_eq!((&chat.field, chat.whole, chat.cross), (&Some((11, "Trả lời".into())), 1, Some(6)));
        assert_eq!((&*clock.text, clock.urgent, clock.buttons.len(), clock.cross), ("", true, 1, None));
        assert_eq!(toasts(&parts(&[(Text, "Title", "?")])), []);
    }

    #[test]
    fn what_an_app_draws_itself_is_read_but_a_call_is_left_alone() {
        use Kind::*;
        let read = |all: &[(Kind, &str, &str)]| own(&parts(all), r"C:\zalo.exe", "Zalo");
        let one =
            [(Other, "", "Zalo"), (Text, "", "Zalo"), (Text, "", "Mai"), (Text, "", "Mai"), (Text, "", "Tối nay?")];
        let first = read(&one).unwrap();
        assert_eq!((&*first.app, &*first.title, &*first.text, first.whole), ("Zalo", "Mai", "Tối nay?", 4));
        let next = read(&[(Text, "", "Mai"), (Text, "", "Nhé")]).unwrap();
        assert_ne!(next.key, first.key);
        assert_eq!(read(&[(Other, "", "Zalo"), (Text, "", " ")]), None);
        assert_eq!(read(&[(Text, "", "Mai"), (Button, "", "Từ chối"), (Button, "", "Nghe máy")]), None);
        // The word alone is no call.
        assert!(read(&[(Text, "", "Mai"), (Text, "", "Nghe nhạc không?")]).is_some());
    }

    #[test]
    fn what_a_guard_asks_stays_in_its_window() {
        use Kind::*;
        let says = [(Text, "", "Cập nhật xong"), (Button, "", "Đóng"), (Button, "", "\u{E711}")];
        let asks = [(Text, "", "Cho phép kết nối?"), (Button, "", "Cho phép"), (Button, "", "Chặn")];
        let guard = r"C:\Program Files (x86)\Kaspersky Lab\avpui.exe";
        assert!(own(&parts(&says), guard, "Kaspersky").is_some());
        assert_eq!(own(&parts(&asks), guard, "Kaspersky"), None);
        assert!(own(&parts(&asks), r"C:\zalo.exe", "Zalo").is_some());
    }

    #[test]
    fn the_same_words_once_more_are_a_new_message() {
        let begun = Instant::now();
        let at = |ms| begun + Duration::from_millis(ms);
        let mut says = Says::new(1, (622, 149), begun);
        let mut new = |ms, said, wide| says.is_new(said, (wide, 149), at(ms));
        // The size comes a moment after the text: still the same one.
        assert!(!new(150, 1, 623) && !new(900, 1, 623));
        // The same words, three times in a row.
        assert!(!new(1000, 1, 625) && !new(1150, 1, 625) && new(1300, 1, 625));
        assert!(!new(1400, 1, 627) && new(1750, 1, 628) && new(2100, 1, 628) && !new(9000, 1, 628));
        // The size first, and then other words: one message, not two.
        assert!(!new(9100, 1, 630) && new(9250, 2, 630) && !new(9900, 2, 630));
    }

    #[test]
    fn the_sign_that_closes_it_is_no_part_of_what_an_app_says() {
        use Kind::*;
        // As Zalo builds its window: the cross is the letter "b" of a font of signs.
        let says = |body: &str| {
            let window =
                [(Other, "zbg", ""), (Text, "", "Lan"), (Text, "", body), (Other, "closebtn", ""), (Text, "", "b")];
            own(&parts(&window), "zalo.exe", "Zalo").map(|toast| (toast.title, toast.text))
        };
        for body in ["Tối nay đi không", "b", "k"] {
            assert_eq!(says(body), Some(("Lan".into(), body.into())));
        }
    }
}
