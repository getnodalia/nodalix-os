//! The words of the information panel that take some working out.

/// The size of a picture in millions of pixels, when it is at least a tenth of one.
pub fn megapixels(width: i32, height: i32, comma: bool) -> Option<String> {
    let pixels = i64::from(width.max(0)) * i64::from(height.max(0));
    if pixels < 100_000 {
        return None;
    }
    let text = format!("{:.1} MP", pixels as f64 / 1e6);
    Some(if comma { text.replace('.', ",") } else { text })
}

/// Seconds as a player shows them: `1:05`, `1:02:03`.
pub fn duration(seconds: i64) -> String {
    let seconds = seconds.max(0);
    let (hours, minutes, seconds) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if hours > 0 {
        format!("{hours}:{minutes:02}:{seconds:02}")
    } else {
        format!("{minutes}:{seconds:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn megapixels_of_photos_not_of_icons() {
        assert_eq!(megapixels(4032, 3024, false).as_deref(), Some("12.2 MP"));
        assert_eq!(megapixels(4032, 3024, true).as_deref(), Some("12,2 MP"));
        assert_eq!(megapixels(64, 64, false), None);
        assert_eq!(megapixels(-1, 10, false), None);
    }

    #[test]
    fn durations() {
        assert_eq!(duration(0), "0:00");
        assert_eq!(duration(65), "1:05");
        assert_eq!(duration(3723), "1:02:03");
        assert_eq!(duration(-4), "0:00");
    }
}
