// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program receives for a key, a paste or the mouse, as xterm writes it.

use alacritty_terminal::term::TermMode;

/// The keys that have no letter of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Named {
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Right,
    Left,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    /// F1 to F12.
    Function(u8),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Mods {
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl Mods {
    /// The number an escape sequence carries for them; 1 is none.
    fn code(self) -> u8 {
        1 + u8::from(self.shift) + 2 * u8::from(self.alt) + 4 * u8::from(self.ctrl)
    }
}

pub fn named(key: Named, mods: Mods, mode: TermMode) -> Vec<u8> {
    let code = mods.code();
    // `ESC [ 1 ; m X` with modifiers; without them `ESC [ X`, or `ESC O X` when asked for.
    let letter = |x: char, application: bool| {
        if code > 1 {
            format!("\x1b[1;{code}{x}")
        } else if application {
            format!("\x1bO{x}")
        } else {
            format!("\x1b[{x}")
        }
        .into_bytes()
    };
    let tilde = |n: u8| {
        if code > 1 {
            format!("\x1b[{n};{code}~")
        } else {
            format!("\x1b[{n}~")
        }
        .into_bytes()
    };
    let application = mode.contains(TermMode::APP_CURSOR);
    let after_alt = |bytes: &[u8]| {
        let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
        out.extend_from_slice(bytes);
        out
    };
    match key {
        Named::Up => letter('A', application),
        Named::Down => letter('B', application),
        Named::Right => letter('C', application),
        Named::Left => letter('D', application),
        Named::Home => letter('H', application),
        Named::End => letter('F', application),
        Named::Insert => tilde(2),
        Named::Delete => tilde(3),
        Named::PageUp => tilde(5),
        Named::PageDown => tilde(6),
        Named::Function(n @ 1..=4) => letter(char::from(b'P' + n - 1), true),
        Named::Function(n) => {
            const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
            CODES
                .get(usize::from(n.saturating_sub(5)))
                .map_or_else(Vec::new, |&c| tilde(c))
        }
        Named::Enter if mode.contains(TermMode::LINE_FEED_NEW_LINE) => after_alt(b"\r\n"),
        Named::Enter => after_alt(b"\r"),
        Named::Tab if mods.shift => after_alt(b"\x1b[Z"),
        Named::Tab => after_alt(b"\t"),
        Named::Backspace if mods.ctrl => after_alt(b"\x08"),
        Named::Backspace => after_alt(b"\x7f"),
        Named::Escape => after_alt(b"\x1b"),
    }
}

/// The control character of Ctrl and a key.
pub fn control(c: char) -> Option<u8> {
    Some(match c.to_ascii_lowercase() {
        c @ 'a'..='z' => c as u8 - b'a' + 1,
        ' ' | '@' | '2' => 0,
        '[' | '3' => 27,
        '\\' | '4' => 28,
        ']' | '5' => 29,
        '^' | '~' | '6' => 30,
        '_' | '/' | '-' | '7' => 31,
        '?' | '8' => 127,
        _ => return None,
    })
}

/// A key that writes a character, held with Ctrl or Alt.
pub fn character(c: char, mods: Mods) -> Vec<u8> {
    let mut out = if mods.alt { vec![0x1b] } else { Vec::new() };
    if mods.ctrl {
        match control(c) {
            Some(byte) => out.push(byte),
            None => return Vec::new(),
        }
    } else {
        out.extend_from_slice(c.encode_utf8(&mut [0; 4]).as_bytes());
    }
    out
}

/// Pasted text. Line ends become returns and control characters are left out, so that nothing on
/// the clipboard can act as a key or end the bracket early.
pub fn paste(text: &str, mode: TermMode) -> Vec<u8> {
    let clean: String = text
        .replace("\r\n", "\r")
        .chars()
        .map(|c| if c == '\n' { '\r' } else { c })
        .filter(|&c| c == '\r' || c == '\t' || !c.is_control())
        .collect();
    if clean.is_empty() {
        return Vec::new();
    }
    if mode.contains(TermMode::BRACKETED_PASTE) {
        format!("\x1b[200~{clean}\x1b[201~").into_bytes()
    } else {
        clean.into_bytes()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Button {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    /// The pointer moving with nothing held.
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Press,
    Release,
    Motion,
}

/// What the program is told about the mouse at a cell of the screen, if it asked to be told.
pub fn mouse(
    button: Button,
    action: Action,
    column: usize,
    row: usize,
    mods: Mods,
    mode: TermMode,
) -> Option<Vec<u8>> {
    let wanted = match action {
        Action::Press | Action::Release => mode.intersects(TermMode::MOUSE_MODE),
        Action::Motion if button == Button::None => mode.contains(TermMode::MOUSE_MOTION),
        Action::Motion => mode.intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG),
    };
    if !wanted {
        return None;
    }
    let mut code: u8 = match button {
        Button::Left => 0,
        Button::Middle => 1,
        Button::Right => 2,
        Button::None => 3,
        Button::WheelUp => 64,
        Button::WheelDown => 65,
    };
    if action == Action::Motion {
        code += 32;
    }
    code += 4 * u8::from(mods.shift) + 8 * u8::from(mods.alt) + 16 * u8::from(mods.ctrl);
    let (x, y) = (column + 1, row + 1);
    if mode.contains(TermMode::SGR_MOUSE) {
        let end = if action == Action::Release { 'm' } else { 'M' };
        return Some(format!("\x1b[<{code};{x};{y}{end}").into_bytes());
    }
    // The older form names no button on release, and a byte cannot go past 223.
    if action == Action::Release {
        code = 3 + (code & !3);
    }
    let cell = |v: usize| u8::try_from(32 + v).ok();
    Some(vec![0x1b, b'[', b'M', 32 + code, cell(x)?, cell(y)?])
}

/// The wheel in a full-screen program that does not take the mouse: arrows, as `less` expects.
pub fn wheel_keys(lines: i32, mode: TermMode) -> Option<Vec<u8>> {
    if !mode.contains(TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL) {
        return None;
    }
    let key = if lines > 0 { Named::Up } else { Named::Down };
    Some(named(key, Mods::default(), mode).repeat(lines.unsigned_abs() as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONE: Mods = Mods {
        shift: false,
        alt: false,
        ctrl: false,
    };
    const CTRL: Mods = Mods { ctrl: true, ..NONE };
    const ALT: Mods = Mods { alt: true, ..NONE };
    const SHIFT: Mods = Mods {
        shift: true,
        ..NONE
    };

    #[test]
    fn arrows_follow_the_cursor_mode_and_carry_modifiers() {
        let plain = TermMode::empty();
        assert_eq!(named(Named::Up, NONE, plain), b"\x1b[A");
        assert_eq!(named(Named::Up, NONE, TermMode::APP_CURSOR), b"\x1bOA");
        assert_eq!(named(Named::Left, CTRL, TermMode::APP_CURSOR), b"\x1b[1;5D");
        assert_eq!(named(Named::End, SHIFT, plain), b"\x1b[1;2F");
    }

    #[test]
    fn the_other_named_keys() {
        let plain = TermMode::empty();
        assert_eq!(named(Named::Enter, NONE, plain), b"\r");
        assert_eq!(named(Named::Enter, ALT, plain), b"\x1b\r");
        assert_eq!(named(Named::Tab, SHIFT, plain), b"\x1b[Z");
        assert_eq!(named(Named::Backspace, NONE, plain), b"\x7f");
        assert_eq!(named(Named::Backspace, CTRL, plain), b"\x08");
        assert_eq!(named(Named::Delete, NONE, plain), b"\x1b[3~");
        assert_eq!(named(Named::PageUp, CTRL, plain), b"\x1b[5;5~");
        assert_eq!(named(Named::Function(1), NONE, plain), b"\x1bOP");
        assert_eq!(named(Named::Function(4), SHIFT, plain), b"\x1b[1;2S");
        assert_eq!(named(Named::Function(5), NONE, plain), b"\x1b[15~");
        assert_eq!(named(Named::Function(12), NONE, plain), b"\x1b[24~");
        assert!(named(Named::Function(30), NONE, plain).is_empty());
    }

    #[test]
    fn control_and_alt_letters() {
        assert_eq!(character('c', CTRL), [3]);
        assert_eq!(character('D', CTRL), [4]);
        assert_eq!(character(' ', CTRL), [0]);
        assert_eq!(character('[', CTRL), [27]);
        assert_eq!(character('f', ALT), b"\x1bf");
        assert_eq!(character('ñ', ALT), "\x1bñ".as_bytes());
        assert_eq!(character('b', Mods { alt: true, ..CTRL }), [27, 2]);
        assert!(character('ñ', CTRL).is_empty());
    }

    #[test]
    fn a_paste_cannot_type_keys_or_close_its_bracket() {
        let nasty = "a\r\nb\nc\x1b[201~d\x03\te";
        assert_eq!(paste(nasty, TermMode::empty()), b"a\rb\rc[201~d\te");
        assert_eq!(
            paste("x\ny", TermMode::BRACKETED_PASTE),
            b"\x1b[200~x\ry\x1b[201~"
        );
        assert!(paste("\x1b\x03", TermMode::BRACKETED_PASTE).is_empty());
    }

    #[test]
    fn the_mouse_only_when_asked_for() {
        let off = TermMode::empty();
        assert_eq!(mouse(Button::Left, Action::Press, 0, 0, NONE, off), None);
        let clicks = TermMode::MOUSE_REPORT_CLICK | TermMode::SGR_MOUSE;
        assert_eq!(
            mouse(Button::Left, Action::Press, 2, 4, NONE, clicks),
            Some(b"\x1b[<0;3;5M".to_vec())
        );
        assert_eq!(
            mouse(Button::Right, Action::Release, 0, 0, CTRL, clicks),
            Some(b"\x1b[<18;1;1m".to_vec())
        );
        assert_eq!(
            mouse(Button::Left, Action::Motion, 1, 1, NONE, clicks),
            None
        );
        assert_eq!(
            mouse(
                Button::Left,
                Action::Motion,
                1,
                1,
                NONE,
                TermMode::MOUSE_DRAG | TermMode::SGR_MOUSE
            ),
            Some(b"\x1b[<32;2;2M".to_vec())
        );
        let old = TermMode::MOUSE_REPORT_CLICK;
        assert_eq!(
            mouse(Button::Left, Action::Release, 0, 0, NONE, old),
            Some(vec![0x1b, b'[', b'M', 35, 33, 33])
        );
        assert_eq!(mouse(Button::Left, Action::Press, 500, 0, NONE, old), None);
    }

    #[test]
    fn the_wheel_types_arrows_in_full_screen_programs() {
        let mode = TermMode::ALT_SCREEN | TermMode::ALTERNATE_SCROLL;
        assert_eq!(wheel_keys(2, mode), Some(b"\x1b[A\x1b[A".to_vec()));
        assert_eq!(wheel_keys(-1, mode), Some(b"\x1b[B".to_vec()));
        assert_eq!(wheel_keys(1, TermMode::ALTERNATE_SCROLL), None);
    }
}
