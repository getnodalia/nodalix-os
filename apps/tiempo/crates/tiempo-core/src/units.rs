//! Forecasts come in metric units; these show them as the reader is used to.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Units {
    #[default]
    Metric,
    Imperial,
}

impl Units {
    /// The United States and a few others write temperature in Fahrenheit.
    pub fn of_locale(locale: &str) -> Self {
        let country = locale
            .split(['.', '@'])
            .next()
            .and_then(|l| l.split_once('_'))
            .map(|(_, c)| c);
        match country {
            Some("US" | "LR" | "MM" | "BS" | "KY" | "PW") => Self::Imperial,
            _ => Self::Metric,
        }
    }

    pub fn degrees(self, celsius: f64) -> String {
        let value = match self {
            Self::Metric => celsius,
            Self::Imperial => celsius.mul_add(1.8, 32.0),
        };
        // Never "-0°".
        format!("{}°", (value.round() + 0.0))
    }

    /// Wind, from metres per second.
    pub fn speed(self, metres: f64) -> String {
        match self {
            Self::Metric => format!("{:.0} km/h", metres * 3.6),
            Self::Imperial => format!("{:.0} mph", metres * 2.236_936),
        }
    }

    /// Rain, from millimetres.
    pub fn depth(self, millimetres: f64) -> String {
        match self {
            Self::Metric => format!("{millimetres:.1} mm"),
            Self::Imperial => format!("{:.2} in", millimetres / 25.4),
        }
    }
}

/// Which of the eight winds `degrees` is, 0 being north and 2 east.
pub fn compass(degrees: f64) -> usize {
    // The division is at most 8, so the conversion cannot lose anything.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let eighth = (degrees.rem_euclid(360.0) / 45.0).round() as usize;
    eighth % 8
}
