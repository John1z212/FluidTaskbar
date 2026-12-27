//! Files of the dock. One may have been damaged or edited by hand: what can be read is kept.

use std::{cell::Cell, fs, io, path::Path, thread, time::Duration};

use serde_json::{Map, Value};

pub type Object = Map<String, Value>;

/// Reads values, and remembers whether one of them was damaged.
#[derive(Default)]
pub struct Reader {
    pub broken: Cell<bool>,
}

impl Reader {
    /// The whole file. Nothing is in one that cannot be read.
    pub fn all(&self, text: &str) -> Object {
        match serde_json::from_str(text) {
            Ok(Value::Object(all)) => all,
            _ => {
                self.broken.set(true);
                Object::new()
            }
        }
    }

    /// One that is damaged is as if it was not there.
    pub fn get<'a, T>(&self, all: &'a Object, key: &str, read: impl FnOnce(&'a Value) -> Option<T>) -> Option<T> {
        let value = read(all.get(key)?);
        self.broken.set(self.broken.get() || value.is_none());
        value
    }

    /// Without the entries that are damaged.
    pub fn list<T>(&self, all: &Object, key: &str, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
        let list = self.get(all, key, Value::as_array)?;
        let good: Vec<T> = list.iter().filter_map(read).collect();
        self.broken.set(self.broken.get() || good.len() < list.len());
        Some(good)
    }
}

/// The object of this name in another one. What is in it stays.
pub fn own<'a>(all: &'a mut Object, key: &str) -> &'a mut Object {
    let value = all.entry(key).or_insert(Value::Null);
    if !value.is_object() {
        *value = Value::Object(Object::new());
    }
    let Value::Object(own) = value else { unreachable!() };
    own
}

/// A text with something in it.
pub fn words(value: &Value) -> Option<String> {
    value.as_str().filter(|text| !text.trim().is_empty()).map(Into::into)
}

/// Tries again for a second while another program, such as a virus scanner, holds the file.
fn patient<T>(mut work: impl FnMut() -> io::Result<T>) -> io::Result<T> {
    for _ in 0..20 {
        match work() {
            Err(e) if e.kind() != io::ErrorKind::NotFound => thread::sleep(Duration::from_millis(50)),
            done => return done,
        }
    }
    work()
}

/// One that is held would seem to be empty, and the next time it is saved everything in it would
/// be gone.
pub fn read(file: &Path) -> io::Result<String> {
    patient(|| fs::read(file)).map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// If something in it is damaged, a copy stays next to it, with "broken" in its name.
pub fn load<T: Default>(file: &Path, understand: impl FnOnce(&str) -> (T, bool)) -> T {
    let Ok(text) = read(file) else { return T::default() };
    let (all, broken) = understand(&text);
    if broken {
        // Without the copy the dock works just as well.
        let _ = fs::copy(file, file.with_extension("broken.json"));
    }
    all
}

/// Writes a file next to it first and then puts that in its place, so a crash leaves the old
/// one or the new one.
pub fn replace(file: &Path, text: &str) -> io::Result<()> {
    let new = file.with_extension("new.json");
    fs::write(&new, text)?;
    fs::File::options().write(true).open(&new)?.sync_all()?;
    patient(|| fs::rename(&new, file))
}
