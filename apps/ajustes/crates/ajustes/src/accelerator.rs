//! Keyboard shortcuts as GNOME stores them (`<Super>Return`, `XF86AudioPlay`): read from the
//! keys pressed, compared and shown.

use nodalix_nui::ui::{Event, Key, Modifiers};

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
    pub logo: bool,
}

impl Mods {
    pub fn none(self) -> bool {
        self == Self::default()
    }
}

/// The modifiers and the key of `text`, or `None` for what is not a shortcut.
pub fn parse(text: &str) -> Option<(Mods, String)> {
    let mut mods = Mods::default();
    let mut rest = text;
    while let Some(after) = rest.strip_prefix('<') {
        let (name, after) = after.split_once('>')?;
        match name.to_ascii_lowercase().as_str() {
            "shift" => mods.shift = true,
            "control" | "ctrl" | "primary" => mods.control = true,
            "alt" | "mod1" => mods.alt = true,
            "super" | "mod4" | "meta" => mods.logo = true,
            _ => return None,
        }
        rest = after;
    }
    if rest.is_empty() || rest == "disabled" {
        return None;
    }
    let key = if rest.chars().count() == 1 {
        rest.to_lowercase()
    } else {
        rest.to_string()
    };
    Some((mods, key))
}

/// The one way a shortcut is written, so two writings of it compare equal.
pub fn name(mods: Mods, key: &str) -> String {
    let mut out = String::new();
    for (on, word) in [
        (mods.shift, "<Shift>"),
        (mods.control, "<Control>"),
        (mods.alt, "<Alt>"),
        (mods.logo, "<Super>"),
    ] {
        if on {
            out.push_str(word);
        }
    }
    out.push_str(key);
    out
}

/// `text` written the one way; unchanged when it is not a shortcut.
pub fn canonical(text: &str) -> String {
    parse(text).map_or_else(|| text.to_string(), |(mods, key)| name(mods, &key))
}

/// The shortcut as the person reads it.
pub fn label(text: &str) -> Option<String> {
    let (mods, key) = parse(text)?;
    let mut parts: Vec<String> = Vec::new();
    for (on, word) in [
        (mods.shift, tr("Shift")),
        (mods.control, "Ctrl"),
        (mods.alt, "Alt"),
        (mods.logo, "Super"),
    ] {
        if on {
            parts.push(word.to_string());
        }
    }
    parts.push(match key.as_str() {
        "space" => tr("Space").to_string(),
        "Return" => tr("Return").to_string(),
        "Left" => tr("Left").to_string(),
        "Right" => tr("Right").to_string(),
        "Up" => tr("Up").to_string(),
        "Down" => tr("Down").to_string(),
        other if other.chars().count() == 1 => other.to_uppercase(),
        other => other
            .strip_prefix("XF86")
            .unwrap_or(other)
            .replace('_', " "),
    });
    Some(parts.join("+"))
}

/// The name GNOME has for a key; `None` for a modifier or a key it cannot store.
pub fn key_name(key: Key) -> Option<String> {
    let name = match key {
        Key::ArrowDown => "Down",
        Key::ArrowLeft => "Left",
        Key::ArrowRight => "Right",
        Key::ArrowUp => "Up",
        Key::Escape => "Escape",
        Key::Tab => "Tab",
        Key::Backspace => "BackSpace",
        Key::Enter => "Return",
        Key::Space => "space",
        Key::Insert => "Insert",
        Key::Delete => "Delete",
        Key::Home => "Home",
        Key::End => "End",
        Key::PageUp => "Page_Up",
        Key::PageDown => "Page_Down",
        Key::Copy => "XF86Copy",
        Key::Cut => "XF86Cut",
        Key::Paste => "XF86Paste",
        Key::Colon => "colon",
        Key::Comma => "comma",
        Key::Backslash => "backslash",
        Key::Slash => "slash",
        Key::Pipe => "bar",
        Key::Questionmark => "question",
        Key::Exclamationmark => "exclam",
        Key::OpenBracket => "bracketleft",
        Key::CloseBracket => "bracketright",
        Key::OpenCurlyBracket => "braceleft",
        Key::CloseCurlyBracket => "braceright",
        Key::Backtick => "grave",
        Key::Minus => "minus",
        Key::Period => "period",
        Key::Plus => "plus",
        Key::Equals => "equal",
        Key::Semicolon => "semicolon",
        Key::Quote => "apostrophe",
        Key::PrintScreen => "Print",
        Key::Pause => "Pause",
        Key::Menu => "Menu",
        Key::ScrollLock => "Scroll_Lock",
        Key::MediaPlayPause => "XF86AudioPlay",
        Key::MediaTrackNext => "XF86AudioNext",
        Key::MediaTrackPrevious => "XF86AudioPrev",
        Key::MediaStop => "XF86AudioStop",
        Key::AudioVolumeMute => "XF86AudioMute",
        Key::AudioVolumeDown => "XF86AudioLowerVolume",
        Key::AudioVolumeUp => "XF86AudioRaiseVolume",
        Key::BrowserBack => "XF86Back",
        Key::BrowserForward => "XF86Forward",
        Key::BrowserRefresh => "XF86Refresh",
        Key::BrowserSearch => "XF86Search",
        Key::BrowserHome => "XF86HomePage",
        Key::BrowserFavorites => "XF86Favorites",
        Key::BrowserStop => "XF86Stop",
        other => {
            let name = other.name();
            // Letters, digits and F keys are named after themselves.
            let letter = name.len() == 1 && name.chars().all(|c| c.is_ascii_alphanumeric());
            let function = name.starts_with('F')
                && name.len() > 1
                && name[1..].chars().all(|c| c.is_ascii_digit());
            return (letter || function).then(|| {
                if letter {
                    name.to_ascii_lowercase()
                } else {
                    name.to_string()
                }
            });
        }
    };
    Some(name.to_string())
}

/// A key that stands alone without a modifier: function keys, media keys, Print.
pub fn stands_alone(key: &str) -> bool {
    key.starts_with("XF86")
        || key == "Print"
        || (key.len() > 1 && key.starts_with('F') && key[1..].chars().all(|c| c.is_ascii_digit()))
}

/// What the keys of one event say while a shortcut is read. `logo` is kept up to date with the
/// Super key, which the toolkit reports as a key and not as a modifier.
pub fn pressed(event: &Event, held: Modifiers, logo: &mut bool) -> Option<(Mods, String)> {
    let with = |key: &str, logo: bool| {
        Some((
            Mods {
                shift: held.shift,
                control: held.ctrl,
                alt: held.alt,
                logo,
            },
            key.to_string(),
        ))
    };
    match event {
        Event::Key {
            key: Key::SuperLeft | Key::SuperRight,
            pressed,
            ..
        } => {
            *logo = *pressed;
            None
        }
        Event::Key {
            key,
            pressed: true,
            repeat: false,
            ..
        } => with(&key_name(*key)?, *logo),
        // Ctrl+C, X and V come as what they do.
        Event::Copy => with("c", *logo),
        Event::Cut => with("x", *logo),
        Event::Paste(_) => with("v", *logo),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_writings_of_a_shortcut_are_the_same() {
        assert_eq!(canonical("<Primary><Alt>T"), "<Control><Alt>t");
        assert_eq!(canonical("<Super><Shift>s"), "<Shift><Super>s");
        assert_eq!(canonical("XF86AudioPlay"), "XF86AudioPlay");
        assert_eq!(parse("disabled"), None);
    }

    #[test]
    fn keys_get_the_names_gnome_stores() {
        assert_eq!(key_name(Key::T).as_deref(), Some("t"));
        assert_eq!(key_name(Key::Num1).as_deref(), Some("1"));
        assert_eq!(key_name(Key::F5).as_deref(), Some("F5"));
        assert_eq!(key_name(Key::Enter).as_deref(), Some("Return"));
        assert_eq!(key_name(Key::PrintScreen).as_deref(), Some("Print"));
        assert_eq!(key_name(Key::ShiftLeft), None);
        assert!(stands_alone("F5") && stands_alone("Print") && stands_alone("XF86AudioMute"));
        assert!(!stands_alone("F") && !stands_alone("t"));
    }

    #[test]
    fn the_super_key_counts_while_it_is_held() {
        let mut logo = false;
        let key = |key, pressed| Event::Key {
            key,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(
            pressed(&key(Key::SuperLeft, true), Modifiers::NONE, &mut logo),
            None
        );
        let (mods, name) = pressed(&key(Key::E, true), Modifiers::NONE, &mut logo).unwrap();
        assert_eq!(super::name(mods, &name), "<Super>e");
        pressed(&key(Key::SuperLeft, false), Modifiers::NONE, &mut logo);
        assert!(!logo);
    }
}
