// SPDX-License-Identifier: GPL-3.0-or-later
//! A password being written, for the lock and for a network. It is held here and nowhere
//! else, and wiped once used.

use zeroize::{Zeroize, Zeroizing};

/// No password is longer than this.
const LONGEST: usize = 512;

/// A written password on its way. It is not shown even when whatever carries it is.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(pub Zeroizing<String>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("••••")
    }
}

#[derive(Default)]
pub struct Entry {
    text: Zeroizing<String>,
    /// The system is being asked.
    pub checking: bool,
    /// The last one was refused and nothing has been written since.
    pub wrong: bool,
}

impl Entry {
    /// How many characters have been written, to show a dot for each.
    pub fn length(&self) -> usize {
        self.text.chars().count()
    }

    pub fn write(&mut self, text: &str) {
        if self.checking {
            return;
        }
        self.wrong = false;
        // Room for all of it from the start: growing would leave copies behind.
        if self.text.capacity() < LONGEST {
            self.text.reserve(LONGEST);
        }
        if self.text.len() + text.len() <= LONGEST {
            self.text.push_str(text);
        }
    }

    pub fn erase(&mut self) {
        self.wrong = false;
        self.text.pop();
    }

    pub fn clear(&mut self) {
        self.wrong = false;
        self.text.zeroize();
    }

    /// Hands the password over to be checked, if there is one and none is being checked.
    pub fn submit(&mut self) -> Option<Zeroizing<String>> {
        if self.checking || self.text.is_empty() {
            return None;
        }
        self.checking = true;
        self.wrong = false;
        Some(std::mem::take(&mut self.text))
    }

    /// The system said no.
    pub fn refused(&mut self) {
        self.checking = false;
        self.wrong = true;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_written_erased_and_cleared_by_characters() {
        let mut entry = Entry::default();
        entry.write("añ");
        entry.write("o");
        assert_eq!(entry.length(), 3);
        entry.erase();
        assert_eq!(entry.length(), 2);
        entry.clear();
        assert_eq!(entry.length(), 0);
        entry.erase();
        assert_eq!(entry.length(), 0);
    }

    #[test]
    fn it_is_handed_over_once_and_then_forgotten() {
        let mut entry = Entry::default();
        assert!(entry.submit().is_none());
        entry.write("secret");
        assert_eq!(
            entry.submit().as_deref().map(String::as_str),
            Some("secret")
        );
        assert!(entry.checking);
        assert_eq!(entry.length(), 0);
        // Nothing is taken while the system is being asked.
        entry.write("more");
        assert_eq!(entry.length(), 0);
        assert!(entry.submit().is_none());
    }

    #[test]
    fn a_refusal_is_said_until_something_is_written() {
        let mut entry = Entry::default();
        entry.write("x");
        entry.submit();
        entry.refused();
        assert!(entry.wrong && !entry.checking);
        entry.write("y");
        assert!(!entry.wrong);
    }

    #[test]
    fn it_does_not_grow_for_ever() {
        let mut entry = Entry::default();
        entry.write(&"a".repeat(5000));
        entry.write("b");
        assert!(entry.length() <= LONGEST);
    }
}
