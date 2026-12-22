//! Unit conversion: length, mass, temperature and the rest of what a calculator converts.

/// A unit: `(value + offset) * factor` takes it to the base unit of its kind.
#[derive(Debug)]
pub struct Unit {
    /// English name, the key for translations.
    pub name: &'static str,
    pub symbol: &'static str,
    factor: f64,
    offset: f64,
}

/// A kind of quantity and its units.
#[derive(Debug)]
pub struct Category {
    pub name: &'static str,
    pub units: &'static [Unit],
}

const fn unit(name: &'static str, symbol: &'static str, factor: f64) -> Unit {
    Unit {
        name,
        symbol,
        factor,
        offset: 0.0,
    }
}

const fn degrees(name: &'static str, symbol: &'static str, factor: f64, offset: f64) -> Unit {
    Unit {
        name,
        symbol,
        factor,
        offset,
    }
}

/// US measures for volume; data in both decimal and binary multiples.
pub const CATEGORIES: &[Category] = &[
    Category {
        name: "Length",
        units: &[
            unit("Millimetres", "mm", 0.001),
            unit("Centimetres", "cm", 0.01),
            unit("Metres", "m", 1.0),
            unit("Kilometres", "km", 1000.0),
            unit("Inches", "in", 0.0254),
            unit("Feet", "ft", 0.3048),
            unit("Yards", "yd", 0.9144),
            unit("Miles", "mi", 1609.344),
            unit("Nautical miles", "nmi", 1852.0),
        ],
    },
    Category {
        name: "Mass",
        units: &[
            unit("Milligrams", "mg", 0.000_001),
            unit("Grams", "g", 0.001),
            unit("Kilograms", "kg", 1.0),
            unit("Tonnes", "t", 1000.0),
            unit("Ounces", "oz", 0.028_349_523_125),
            unit("Pounds", "lb", 0.453_592_37),
            unit("Stone", "st", 6.350_293_18),
        ],
    },
    Category {
        name: "Temperature",
        units: &[
            degrees("Celsius", "°C", 1.0, 273.15),
            degrees("Fahrenheit", "°F", 5.0 / 9.0, 459.67),
            unit("Kelvin", "K", 1.0),
        ],
    },
    Category {
        name: "Area",
        units: &[
            unit("Square centimetres", "cm²", 0.0001),
            unit("Square metres", "m²", 1.0),
            unit("Hectares", "ha", 10_000.0),
            unit("Square kilometres", "km²", 1_000_000.0),
            unit("Square feet", "ft²", 0.092_903_04),
            unit("Acres", "ac", 4_046.856_422_4),
        ],
    },
    Category {
        name: "Volume",
        units: &[
            unit("Millilitres", "mL", 0.001),
            unit("Litres", "L", 1.0),
            unit("Cubic metres", "m³", 1000.0),
            unit("Teaspoons", "tsp", 0.004_928_921_593_75),
            unit("Tablespoons", "tbsp", 0.014_786_764_781_25),
            unit("Cups", "cup", 0.236_588_236_5),
            unit("Pints", "pt", 0.473_176_473),
            unit("Gallons", "gal", 3.785_411_784),
        ],
    },
    Category {
        name: "Speed",
        units: &[
            unit("Metres per second", "m/s", 1.0),
            unit("Kilometres per hour", "km/h", 1.0 / 3.6),
            unit("Miles per hour", "mph", 0.447_04),
            unit("Knots", "kn", 1852.0 / 3600.0),
        ],
    },
    Category {
        name: "Time",
        units: &[
            unit("Milliseconds", "ms", 0.001),
            unit("Seconds", "s", 1.0),
            unit("Minutes", "min", 60.0),
            unit("Hours", "h", 3600.0),
            unit("Days", "d", 86_400.0),
            unit("Weeks", "wk", 604_800.0),
        ],
    },
    Category {
        name: "Data",
        units: &[
            unit("Bytes", "B", 1.0),
            unit("Kilobytes", "kB", 1e3),
            unit("Megabytes", "MB", 1e6),
            unit("Gigabytes", "GB", 1e9),
            unit("Terabytes", "TB", 1e12),
            unit("Kibibytes", "KiB", 1024.0),
            unit("Mebibytes", "MiB", 1_048_576.0),
            unit("Gibibytes", "GiB", 1_073_741_824.0),
            unit("Tebibytes", "TiB", 1_099_511_627_776.0),
        ],
    },
];

/// `value` of `from`, in `to`. Both are of the same category.
pub fn convert(value: f64, from: &Unit, to: &Unit) -> f64 {
    (value + from.offset) * from.factor / to.factor - to.offset
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::format_number;

    /// `value` from one symbol to another, as the calculator would show it.
    fn shown(category: &str, value: f64, from: &str, to: &str) -> String {
        let category = CATEGORIES
            .iter()
            .find(|c| c.name == category)
            .expect("category");
        let unit = |symbol: &str| {
            category
                .units
                .iter()
                .find(|u| u.symbol == symbol)
                .expect("unit")
        };
        format_number(convert(value, unit(from), unit(to)), false)
    }

    #[test]
    fn everyday_conversions() {
        assert_eq!(shown("Length", 1.0, "in", "cm"), "2.54");
        assert_eq!(shown("Length", 5.0, "km", "mi"), "3.10685596119");
        assert_eq!(shown("Mass", 1.0, "lb", "g"), "453.59237");
        assert_eq!(shown("Volume", 1.0, "gal", "L"), "3.785411784");
        assert_eq!(shown("Area", 1.0, "ha", "m²"), "10000");
        assert_eq!(shown("Speed", 36.0, "km/h", "m/s"), "10");
        assert_eq!(shown("Time", 1.0, "d", "min"), "1440");
        assert_eq!(shown("Data", 1.0, "GiB", "MB"), "1073.741824");
    }

    #[test]
    fn temperatures_have_their_own_zero() {
        assert_eq!(shown("Temperature", 100.0, "°C", "°F"), "212");
        assert_eq!(shown("Temperature", -40.0, "°F", "°C"), "-40");
        assert_eq!(shown("Temperature", 0.0, "°C", "K"), "273.15");
    }

    #[test]
    fn there_and_back_in_every_category() {
        assert_eq!(CATEGORIES.len(), 8);
        for category in CATEGORIES {
            for from in category.units {
                for to in category.units {
                    let back = convert(convert(12.5, from, to), to, from);
                    assert!((back - 12.5).abs() < 1e-6, "{} {}", from.name, to.name);
                }
                let same = category.units.iter().filter(|u| u.symbol == from.symbol);
                assert_eq!(same.count(), 1, "{} is listed twice", from.symbol);
            }
        }
    }
}
