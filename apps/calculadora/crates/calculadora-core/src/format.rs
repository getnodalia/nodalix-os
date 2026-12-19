//! Numbers to text.

/// A result the way a calculator shows it: at most 12 significant digits, so `0.1 + 0.2` is `0.3`,
/// no trailing zeros, a decimal point or comma as asked, and scientific notation for the very
/// large and the very small.
pub fn format_number(value: f64, comma: bool) -> String {
    let text = plain(value);
    if comma {
        text.replace('.', ",")
    } else {
        text
    }
}

fn plain(value: f64) -> String {
    if value == 0.0 {
        return "0".into();
    }
    if !value.is_finite() {
        return "—".into();
    }
    let magnitude = value.abs();
    if !(1e-6..1e15).contains(&magnitude) {
        let text = format!("{value:.11e}");
        let (mantissa, exponent) = text.split_once('e').unwrap_or((&text, "0"));
        let mantissa = trim(mantissa);
        let exponent: i32 = exponent.parse().unwrap_or(0);
        return format!("{mantissa}e{exponent}");
    }
    // 12 significant digits: digits before the point decide how many go after.
    let before = magnitude.log10().floor() as i32 + 1;
    let after = (12 - before).clamp(0, 15) as usize;
    trim(&format!("{value:.after$}"))
}

fn trim(text: &str) -> String {
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_string()
    } else {
        text.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_noise_goes_away() {
        assert_eq!(format_number(0.1 + 0.2, false), "0.3");
        assert_eq!(format_number(1.0 / 3.0, false), "0.333333333333");
        assert_eq!(format_number(2.0f64.sqrt(), false), "1.41421356237");
    }

    #[test]
    fn whole_numbers_have_no_point() {
        assert_eq!(format_number(42.0, false), "42");
        assert_eq!(format_number(-7.0, false), "-7");
        assert_eq!(format_number(0.0, false), "0");
        assert_eq!(format_number(-0.0, false), "0");
        assert_eq!(format_number(123456789012.0, false), "123456789012");
    }

    #[test]
    fn a_comma_when_asked() {
        assert_eq!(format_number(1.5, true), "1,5");
    }

    #[test]
    fn extremes_use_exponents() {
        assert_eq!(format_number(1e20, false), "1e20");
        assert_eq!(format_number(1.5e-9, false), "1.5e-9");
        assert_eq!(format_number(-2.5e30, false), "-2.5e30");
    }

    #[test]
    fn what_is_not_a_number() {
        assert_eq!(format_number(f64::NAN, false), "—");
        assert_eq!(format_number(f64::INFINITY, false), "—");
    }
}
