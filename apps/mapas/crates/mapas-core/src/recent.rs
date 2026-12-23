//! What was looked at lately, newest first.

/// Puts `item` first, takes out what is `same` as it, and keeps at most `most`.
pub fn remember<T>(list: &mut Vec<T>, item: T, same: impl Fn(&T, &T) -> bool, most: usize) {
    list.retain(|other| !same(other, &item));
    list.insert(0, item);
    list.truncate(most);
}
