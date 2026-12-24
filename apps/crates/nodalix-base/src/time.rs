//! Times of day as people type them, and the colours they give their lists and calendars.

/// The colours offered for a list or a calendar.
pub const COLORS: &[&str] = &[
    "#3584e4", "#33d17a", "#f6d32d", "#ff7800", "#e01b24", "#9141ac", "#986a44", "#5e5c64",
];

/// Minutes after midnight for `9`, `09:30`, `23.59` or `18h`.
pub fn parse_time(text: &str) -> Option<u16> {
    let text = text.trim();
    let (hour, minute) = text.split_once([':', '.', 'h']).unwrap_or((text, "0"));
    let minute = if minute.is_empty() { "0" } else { minute };
    let (hour, minute): (u16, u16) = (hour.parse().ok()?, minute.parse().ok()?);
    (hour < 24 && minute < 60).then_some(hour * 60 + minute)
}

pub fn format_time(minutes: u16) -> String {
    format!("{:02}:{:02}", (minutes / 60) % 24, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn times_are_read_in_the_usual_ways() {
        for (text, minutes) in [("9", 540), ("09:30", 570), ("23.59", 1439), ("18h", 1080)] {
            assert_eq!(parse_time(text), Some(minutes), "{text}");
        }
        for bad in ["", "24:00", "9:60", "soon", "-1"] {
            assert_eq!(parse_time(bad), None, "{bad}");
        }
        assert_eq!(format_time(570), "09:30");
    }
}
