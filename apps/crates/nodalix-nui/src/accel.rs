//! Keyboard shortcuts written once, `<Control><Shift>n`: the same text is matched against the
//! keys and shown to the person.

use eframe::egui::{Context, Key, KeyboardShortcut, Modifiers};

/// The shortcut `text` stands for.
pub fn parse(text: &str) -> Option<KeyboardShortcut> {
    let mut rest = text;
    let mut modifiers = Modifiers::NONE;
    while let Some(after) = rest.strip_prefix('<') {
        let (name, after) = after.split_once('>')?;
        modifiers = modifiers.plus(match name {
            "Control" => Modifiers::COMMAND,
            "Shift" => Modifiers::SHIFT,
            "Alt" => Modifiers::ALT,
            _ => return None,
        });
        rest = after;
    }
    let key = Key::from_name(rest).or_else(|| Key::from_name(&rest.to_uppercase()))?;
    Some(KeyboardShortcut::new(modifiers, key))
}

/// The shortcut as the person reads it.
pub fn label(text: &str, spanish: bool) -> String {
    let Some(shortcut) = parse(text) else {
        return String::new();
    };
    let mut parts = Vec::new();
    if shortcut.modifiers.command {
        parts.push("Ctrl".to_string());
    }
    if shortcut.modifiers.alt {
        parts.push("Alt".to_string());
    }
    if shortcut.modifiers.shift {
        parts.push(if spanish { "Mayús" } else { "Shift" }.to_string());
    }
    parts.push(key_name(shortcut.logical_key, spanish).to_string());
    parts.join("+")
}

/// The name printed on the key: a Spanish keyboard says "Supr", not "Delete".
fn key_name(key: Key, spanish: bool) -> &'static str {
    match key {
        Key::ArrowLeft => "←",
        Key::ArrowRight => "→",
        Key::ArrowUp => "↑",
        Key::ArrowDown => "↓",
        Key::Comma => ",",
        Key::Period => ".",
        Key::Questionmark => "?",
        Key::Plus => "+",
        Key::Minus => "-",
        Key::Slash => "/",
        Key::Delete if spanish => "Supr",
        Key::Space if spanish => "Espacio",
        Key::Enter if spanish => "Intro",
        Key::Backspace if spanish => "Retroceso",
        Key::Home if spanish => "Inicio",
        Key::End if spanish => "Fin",
        Key::PageUp if spanish => "Re Pág",
        Key::PageDown if spanish => "Av Pág",
        other => other.name(),
    }
}

/// Whether the keys of `text` were just pressed. They are taken: nothing else sees them.
pub fn pressed(ctx: &Context, text: &str) -> bool {
    let Some(shortcut) = parse(text) else {
        return false;
    };
    ctx.input_mut(|i| i.consume_shortcut(&shortcut))
}

/// The first of `table` whose keys were just pressed. Shortcuts with more modifiers are tried
/// first, so that `<Control><Shift>n` is not read as `<Control>n`.
pub fn first<T: Copy>(ctx: &Context, table: &[(&str, T)]) -> Option<T> {
    let mut ordered: Vec<&(&str, T)> = table.iter().collect();
    ordered.sort_by_key(|(text, _)| usize::MAX - text.matches('<').count());
    ordered
        .into_iter()
        .find(|(text, _)| pressed(ctx, text))
        .map(|(_, action)| *action)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcuts_are_read_and_written_back() {
        let shortcut = parse("<Control><Shift>n").expect("a shortcut");
        assert_eq!(shortcut.logical_key, Key::N);
        assert!(shortcut.modifiers.command && shortcut.modifiers.shift);
        assert_eq!(label("<Control><Shift>n", false), "Ctrl+Shift+N");
        assert_eq!(label("<Control>z", true), "Ctrl+Z");
        assert_eq!(label("F5", true), "F5");
        assert_eq!(label("Delete", true), "Supr");
        assert_eq!(label("<Alt>Return", true), "Alt+Intro");
        assert_eq!(label("<Alt>Left", false), "Alt+←");
        assert_eq!(label("<Control>Comma", true), "Ctrl+,");
        assert_eq!(label("<Control>Questionmark", true), "Ctrl+?");
        assert!(parse("<Super>x").is_none());
        assert!(parse("<Control>nothing").is_none());
    }
}
