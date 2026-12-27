//! Things in lists that change while the user looks at them.

use std::{
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicU32, Ordering::Relaxed},
};

/// A thing with a number of its own that is never used again. A click means a number, never
/// a place: by the time it comes something else may stand there.
#[derive(Clone, Debug)]
pub struct Kept<T> {
    pub id: u32,
    pub it: T,
}

impl<T> From<T> for Kept<T> {
    fn from(it: T) -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(1);
        Self { id: NEXT.fetch_add(1, Relaxed), it }
    }
}

impl<T> Deref for Kept<T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.it
    }
}

impl<T> DerefMut for Kept<T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.it
    }
}

/// The number is not a part of what it is.
impl<T: PartialEq> PartialEq for Kept<T> {
    fn eq(&self, other: &Self) -> bool {
        self.it == other.it
    }
}

/// Puts it first. One that is the `same` gives its number to it and goes. Of those after
/// `most` nothing stays.
pub fn put_first<T>(list: &mut Vec<Kept<T>>, it: T, most: usize, same: impl Fn(&T) -> bool) {
    let mut new = Kept::from(it);
    if let Some(known) = list.iter().find(|known| same(known)) {
        new.id = known.id;
    }
    list.retain(|known| !same(known));
    list.insert(0, new);
    list.truncate(most);
}
