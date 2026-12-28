//! The folders the user does not want to find anything in.

use serde_json::Value;

/// More are no list of a person any more.
const MOST: usize = 100;

/// Each without a backslash at its end, and none of them in another one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hidden(Vec<String>);

impl Hidden {
    pub fn read(all: Vec<String>) -> Self {
        let mut hidden = Self::default();
        all.iter().for_each(|folder| _ = hidden.add(folder));
        hidden
    }

    /// `None` if there is nothing to keep.
    pub fn write(&self) -> Option<Value> {
        (!self.0.is_empty()).then(|| self.0.clone().into())
    }

    pub fn list(&self) -> &[String] {
        &self.0
    }

    /// Returns whether that changes anything. Those within it go, as it hides them, too.
    pub fn add(&mut self, folder: &str) -> bool {
        let folder = folder.trim().replace('/', "\\");
        let folder = folder.trim_end_matches('\\');
        if !is_whole(folder) || self.hides(folder) {
            return false;
        }
        self.0.retain(|other| !is_in(other, folder));
        self.0.push(folder.into());
        self.0.len() <= MOST || self.0.pop().is_none()
    }

    pub fn remove(&mut self, folder: &str) {
        self.0.retain(|other| other != folder);
    }

    /// Whether this is one of them, or lies in one.
    pub fn hides(&self, path: &str) -> bool {
        self.0.iter().any(|folder| is_in(path, folder))
    }

    /// What tells Everything to leave them out.
    pub fn as_query(&self) -> String {
        self.0.iter().map(|folder| format!(r#"!path:"{folder}\" "#)).collect()
    }
}

/// Whether it says from the drive or the computer on where it is.
fn is_whole(folder: &str) -> bool {
    let drive = folder.as_bytes().first().is_some_and(u8::is_ascii_alphabetic) && folder[1..].starts_with(':');
    let rest = if drive { &folder[2..] } else { folder.strip_prefix(r"\\").unwrap_or("?") };
    (rest.is_empty() || rest.starts_with('\\') || !drive) && !rest.contains(['"', '<', '>', '|', '?', '*', ':'])
}

/// Windows does not tell large letters from small ones.
fn is_in(path: &str, folder: &str) -> bool {
    let mut letters = path.chars().flat_map(char::to_lowercase);
    folder.chars().flat_map(char::to_lowercase).all(|letter| letters.next() == Some(letter))
        && letters.next().is_none_or(|next| next == '\\')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_hides_what_is_in_it_and_nothing_beside_it() {
        let mut hidden = Hidden::default();
        assert!(hidden.add(r"D:\Ảnh cũ\") && hidden.add("E:\\") && hidden.add(r"\\nas\film"));
        for path in [r"D:\Ảnh cũ", r"d:\ảnh CŨ\a\b.jpg", r"E:\", r"e:\x.txt", r"\\NAS\film\a.mkv"] {
            assert!(hidden.hides(path), "{path}");
        }
        for path in [r"D:\Ảnh cũ 2\a.jpg", r"D:\Ảnh", r"D:\", r"C:\D:\Ảnh cũ", r"\\nas\films", ""] {
            assert!(!hidden.hides(path), "{path}");
        }
        assert_eq!(hidden.as_query(), r#"!path:"D:\Ảnh cũ\" !path:"E:\" !path:"\\nas\film\" "#);
        hidden.remove("E:");
        assert!(!hidden.hides(r"E:\x.txt"));
    }

    #[test]
    fn a_folder_is_there_once_and_takes_those_within_along() {
        let mut hidden = Hidden::default();
        assert!(hidden.add(r"D:\a\b") && hidden.add("D:/a/c") && !hidden.add(r"d:\A\B\") && !hidden.add(r"D:\a\b\x"));
        assert!(hidden.add(r"D:\a"));
        assert_eq!(hidden.list(), [r"D:\a"]);
        for wrong in ["", " ", "\\", "a", r"a\b", "Đ:", r"\a", "D:a", "D:\\a\"b", "D:\\*", "1:\\a"] {
            assert!(!hidden.add(wrong), "{wrong:?}");
        }
        let many = Hidden::read((0..500).map(|n| format!(r"C:\{n}")).collect());
        assert_eq!(many.list().len(), MOST);
        assert_eq!(Hidden::default().write(), None);
    }
}
