//! Which preview a file gets, from its content type.

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Image,
    Pdf,
    Video,
    Audio,
    /// Shown as text; the content is still checked, since a type can lie.
    Text,
    Folder,
    /// Nothing to draw: shown as a card with the file's details.
    Other,
}

/// The kind for a MIME type (as `gio` reports it).
pub fn classify(mime: &str, is_dir: bool) -> Kind {
    if is_dir || mime == "inode/directory" {
        return Kind::Folder;
    }
    let mime = mime.to_ascii_lowercase();
    let (top, sub) = mime.split_once('/').unwrap_or((mime.as_str(), ""));
    match (top, sub) {
        ("image", "vnd.djvu" | "x-xcf" | "vnd.adobe.photoshop" | "x-psd") => Kind::Other,
        ("image", _) => Kind::Image,
        ("video", _) => Kind::Video,
        ("audio", _) => Kind::Audio,
        ("application", "pdf" | "x-pdf") => Kind::Pdf,
        ("text", _) => Kind::Text,
        ("application", sub) if is_text_application(sub) => Kind::Text,
        _ => Kind::Other,
    }
}

fn is_text_application(sub: &str) -> bool {
    sub.ends_with("+xml")
        || sub.ends_with("+json")
        || matches!(
            sub,
            "json"
                | "xml"
                | "javascript"
                | "x-javascript"
                | "typescript"
                | "toml"
                | "yaml"
                | "x-yaml"
                | "sql"
                | "x-sh"
                | "x-shellscript"
                | "x-php"
                | "x-perl"
                | "x-ruby"
                | "x-python"
                | "x-desktop"
                | "x-subrip"
                | "x-ipynb+json"
                | "x-latex"
                | "x-tex"
                | "x-httpd-php"
                | "x-csh"
                | "x-awk"
                | "x-wine-extension-ini"
                | "ld-json"
                | "mbox"
        )
}

/// A file that has no useful type (`application/octet-stream`, `text/plain` by default…) may
/// still be text: the caller reads its start and asks [`crate::text`].
pub fn may_be_text(mime: &str) -> bool {
    matches!(
        mime,
        "application/octet-stream" | "application/x-zerosize" | ""
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_types() {
        assert_eq!(classify("image/png", false), Kind::Image);
        assert_eq!(classify("image/svg+xml", false), Kind::Image);
        assert_eq!(classify("image/webp", false), Kind::Image);
        assert_eq!(classify("application/pdf", false), Kind::Pdf);
        assert_eq!(classify("video/mp4", false), Kind::Video);
        assert_eq!(classify("audio/flac", false), Kind::Audio);
        assert_eq!(classify("text/x-rust", false), Kind::Text);
        assert_eq!(classify("application/json", false), Kind::Text);
        assert_eq!(classify("application/xhtml+xml", false), Kind::Text);
        assert_eq!(classify("inode/directory", false), Kind::Folder);
        assert_eq!(classify("anything", true), Kind::Folder);
    }

    #[test]
    fn what_cannot_be_drawn_is_a_card() {
        assert_eq!(classify("application/zip", false), Kind::Other);
        assert_eq!(classify("application/octet-stream", false), Kind::Other);
        assert_eq!(classify("image/vnd.djvu", false), Kind::Other);
        assert_eq!(classify("", false), Kind::Other);
        assert_eq!(classify("garbage", false), Kind::Other);
    }

    #[test]
    fn case_does_not_matter() {
        assert_eq!(classify("Image/PNG", false), Kind::Image);
    }

    #[test]
    fn untyped_files_may_be_text() {
        assert!(may_be_text("application/octet-stream"));
        assert!(!may_be_text("application/zip"));
    }
}
