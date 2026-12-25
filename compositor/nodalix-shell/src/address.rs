// SPDX-License-Identifier: GPL-3.0-or-later
//! Writing text into an address.

/// The bytes as an address can hold them: letters, digits, `-._~` and those in `kept` as they
/// are, the rest as numbers.
pub fn encoded(bytes: &[u8], kept: &str) -> String {
    let mut address = String::new();
    for &byte in bytes {
        if byte.is_ascii_alphanumeric()
            || b"-._~".contains(&byte)
            || kept.as_bytes().contains(&byte)
        {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spaces_accents_and_signs_are_written_as_numbers() {
        assert_eq!(
            encoded("/home/a b/é.png".as_bytes(), "/"),
            "/home/a%20b/%C3%A9.png"
        );
        assert_eq!(encoded(b"2+2 & more?", ""), "2%2B2%20%26%20more%3F");
    }
}
