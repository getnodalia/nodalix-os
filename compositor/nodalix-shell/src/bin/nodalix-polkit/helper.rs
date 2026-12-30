// SPDX-License-Identifier: GPL-3.0-or-later
//! Talking to polkit's helper, the one program that may say a password was right. It is told
//! whose and for which request, asks what it needs line by line and ends with its verdict.
//! It tells polkit itself; nothing here can grant anything.

/// What the helper says.
#[derive(Debug, PartialEq, Eq)]
pub enum Said {
    /// A question to answer, and whether the answer must not be shown.
    Ask {
        question: String,
        hidden: bool,
    },
    /// Something the person should read.
    Note(String),
    Verdict(bool),
}

/// One line from the helper, without its newline.
pub fn read(line: &str) -> Option<Said> {
    let line = unescape(line);
    let after = |word: &str| line.strip_prefix(word).map(str::to_owned);
    if let Some(question) = after("PAM_PROMPT_ECHO_OFF ") {
        Some(Said::Ask {
            question,
            hidden: true,
        })
    } else if let Some(question) = after("PAM_PROMPT_ECHO_ON ") {
        Some(Said::Ask {
            question,
            hidden: false,
        })
    } else if let Some(note) = after("PAM_TEXT_INFO ").or_else(|| after("PAM_ERROR_MSG ")) {
        Some(Said::Note(note))
    } else {
        match line.as_str() {
            "SUCCESS" => Some(Said::Verdict(true)),
            "FAILURE" => Some(Said::Verdict(false)),
            _ => None,
        }
    }
}

/// The reverse of GLib's `g_strescape`: backslash sequences, with other bytes in octal.
fn unescape(text: &str) -> String {
    let mut bytes = text.bytes().peekable();
    let mut plain = Vec::with_capacity(text.len());
    while let Some(byte) = bytes.next() {
        if byte != b'\\' {
            plain.push(byte);
            continue;
        }
        let Some(next) = bytes.next() else {
            break;
        };
        plain.push(match next {
            b'b' => 8,
            b'f' => 12,
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'v' => 11,
            b'0'..=b'7' => {
                let mut value = u32::from(next - b'0');
                for _ in 0..2 {
                    let Some(digit) = bytes.next_if(|digit| (b'0'..=b'7').contains(digit)) else {
                        break;
                    };
                    value = value * 8 + u32::from(digit - b'0');
                }
                (value & 0xff) as u8
            }
            other => other,
        });
    }
    String::from_utf8_lossy(&plain).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn its_questions_notes_and_verdict_are_understood() {
        let ask = |question: &str, hidden| Said::Ask {
            question: question.into(),
            hidden,
        };
        assert_eq!(
            read("PAM_PROMPT_ECHO_OFF Password: "),
            Some(ask("Password: ", true))
        );
        assert_eq!(
            read("PAM_PROMPT_ECHO_ON login:"),
            Some(ask("login:", false))
        );
        assert_eq!(
            read("PAM_TEXT_INFO Pon el dedo"),
            Some(Said::Note("Pon el dedo".into()))
        );
        assert_eq!(
            read("PAM_ERROR_MSG Cuenta bloqueada"),
            Some(Said::Note("Cuenta bloqueada".into()))
        );
        assert_eq!(read("SUCCESS"), Some(Said::Verdict(true)));
        assert_eq!(read("FAILURE"), Some(Said::Verdict(false)));
        assert_eq!(read("algo raro"), None);
    }

    #[test]
    fn accents_arrive_escaped_and_are_read_back() {
        // "Contraseña: " as polkit sends it, byte by byte in octal.
        assert_eq!(
            read("PAM_PROMPT_ECHO_OFF Contrase\\303\\261a:\\t"),
            Some(Said::Ask {
                question: "Contraseña:\t".into(),
                hidden: true
            })
        );
        assert_eq!(
            read(r#"PAM_TEXT_INFO a\\b\"c\n\x"#),
            Some(Said::Note("a\\b\"c\nx".into()))
        );
    }
}
