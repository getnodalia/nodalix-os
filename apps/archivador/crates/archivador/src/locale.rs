// SPDX-License-Identifier: GPL-3.0-or-later
//! The person's language and formats for what GLib writes: month names, the decimal comma of
//! sizes, the system's error messages. A toolkit used to set this up; now the app does.

/// Takes the locale of the environment. To be called once, before any other thread starts.
/// Says whether the machine has it.
pub fn use_the_persons() -> bool {
    // SAFETY: nothing else runs yet, and the argument is a NUL-terminated string.
    !unsafe { libc::setlocale(libc::LC_ALL, c"".as_ptr()) }.is_null()
}
