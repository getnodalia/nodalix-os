//! The unit converter: what is typed is in one unit and the line under it shows it in another.

use calculadora_core::{convert, Category, Unit, CATEGORIES};

/// The units each category starts with, in the order of [`CATEGORIES`]: from, to.
const START: [(usize, usize); 8] = [
    (3, 7),
    (2, 5),
    (0, 1),
    (1, 4),
    (1, 7),
    (1, 2),
    (3, 2),
    (3, 7),
];

/// What is converted into what.
#[derive(Clone, Copy, Debug)]
pub struct Converter {
    pub on: bool,
    pub category: usize,
    pub from: usize,
    pub to: usize,
}

impl Default for Converter {
    fn default() -> Self {
        let (from, to) = START[0];
        Self {
            on: false,
            category: 0,
            from,
            to,
        }
    }
}

impl Converter {
    pub fn category(&self) -> &'static Category {
        &CATEGORIES[self.category.min(CATEGORIES.len() - 1)]
    }

    pub fn unit(&self, at: usize) -> &'static Unit {
        let units = self.category().units;
        &units[at.min(units.len() - 1)]
    }

    /// Changes what is measured, at the pair of units it starts with.
    pub fn choose(&mut self, category: usize) {
        if category != self.category && category < CATEGORIES.len() {
            self.category = category;
            (self.from, self.to) = START[category];
        }
    }

    pub fn swap(&mut self) {
        std::mem::swap(&mut self.from, &mut self.to);
    }

    /// `value` converted, when the converter is on.
    pub fn convert(&self, value: f64) -> Option<f64> {
        self.on
            .then(|| convert(value, self.unit(self.from), self.unit(self.to)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_starts_with_two_of_its_units() {
        assert_eq!(START.len(), CATEGORIES.len());
        for (category, (from, to)) in CATEGORIES.iter().zip(START) {
            assert!(from != to, "{}", category.name);
            assert!(from < category.units.len(), "{}", category.name);
            assert!(to < category.units.len(), "{}", category.name);
        }
    }

    #[test]
    fn every_category_and_unit_is_translated() {
        let names = CATEGORIES
            .iter()
            .flat_map(|c| std::iter::once(c.name).chain(c.units.iter().map(|u| u.name)));
        let missing = nodalix_base::lacking(names, crate::i18n::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
