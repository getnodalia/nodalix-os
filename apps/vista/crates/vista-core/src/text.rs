//! Reading a file as text without trusting it: a bounded read, a check for binary content, and
//! the encodings that matter on a desktop.

use std::io::{self, Read};
use std::path::Path;

/// How much of a file is shown. Larger files show their start and say so.
pub const LIMIT: usize = 2 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub struct Preview {
    pub text: String,
    /// The file goes on past what was read.
    pub truncated: bool,
}

/// The start of the file at `path` as text, or `None` when it is binary.
pub fn read(path: &Path) -> io::Result<Option<Preview>> {
    let file = std::fs::File::open(path)?;
    // One byte more than the limit tells whether there is more.
    let mut bytes = Vec::new();
    file.take(LIMIT as u64 + 1).read_to_end(&mut bytes)?;
    let truncated = bytes.len() > LIMIT;
    bytes.truncate(LIMIT);
    Ok(decode(&bytes).map(|text| Preview { text, truncated }))
}

/// `None` for binary content. A cut in the middle of a character is not binary.
pub fn decode(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return Some(utf16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return Some(utf16(rest, u16::from_be_bytes));
    }
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let head = &bytes[..bytes.len().min(8000)];
    if head.contains(&0) {
        return None;
    }
    let odd = head
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\n' | b'\r' | b'\t' | 0x0c | 0x1b))
        .count();
    if !head.is_empty() && odd * 10 > head.len() {
        return None;
    }
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn utf16(bytes: &[u8], word: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| word([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_text_and_bom() {
        assert_eq!(decode(b"hola\n").as_deref(), Some("hola\n"));
        assert_eq!(decode(b"\xEF\xBB\xBFhola").as_deref(), Some("hola"));
        assert_eq!(decode(b"").as_deref(), Some(""));
    }

    #[test]
    fn utf16_with_a_mark() {
        assert_eq!(decode(b"\xFF\xFEh\0i\0").as_deref(), Some("hi"));
        assert_eq!(decode(b"\xFE\xFF\0h\0i").as_deref(), Some("hi"));
    }

    #[test]
    fn binary_is_refused() {
        assert_eq!(decode(b"MZ\x90\0\x03\0\0\0"), None);
        assert_eq!(decode(&[1u8, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12]), None);
    }

    #[test]
    fn invalid_utf8_still_shows() {
        let text = decode(b"caf\xE9 au lait").unwrap();
        assert!(text.contains("au lait"));
    }

    #[test]
    fn terminal_escapes_are_text() {
        assert!(decode(b"\x1b[31mred\x1b[0m\n").is_some());
    }

    #[test]
    fn a_big_file_is_cut_and_says_so() {
        let dir = std::env::temp_dir().join(format!("vista-text-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let big = dir.join("big.txt");
        std::fs::write(&big, vec![b'a'; LIMIT + 10]).unwrap();
        let small = dir.join("small.txt");
        std::fs::write(&small, "x").unwrap();
        let p = read(&big).unwrap().unwrap();
        assert!(p.truncated);
        assert_eq!(p.text.len(), LIMIT);
        let p = read(&small).unwrap().unwrap();
        assert!(!p.truncated);
        assert!(read(&dir.join("missing")).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
