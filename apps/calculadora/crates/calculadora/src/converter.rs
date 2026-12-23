//! The unit converter: what is typed is in one unit and the line under it shows it in another.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use calculadora_core::{convert, Category, Unit, CATEGORIES};
use ndl::gtk::{self, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::i18n::tr;

/// The units each category starts with, in the order of [`CATEGORIES`]: from, to.
const START: [(u32, u32); 8] = [
    (3, 7),
    (2, 5),
    (0, 1),
    (1, 4),
    (1, 7),
    (1, 2),
    (3, 2),
    (3, 7),
];

type Changed = Rc<RefCell<Option<Box<dyn Fn()>>>>;

pub struct Converter {
    header: gtk::Revealer,
    category: gtk::DropDown,
    swap: gtk::Button,
    from: gtk::DropDown,
    to: gtk::DropDown,
    on: Cell<bool>,
    /// Called when what it converts between changes.
    changed: Changed,
}

impl Converter {
    pub fn new() -> Self {
        let names: Vec<&str> = CATEGORIES.iter().map(|c| tr(c.name)).collect();
        let category = gtk::DropDown::from_strings(&names);
        category.set_halign(gtk::Align::Start);
        category.set_hexpand(true);
        let swap = gtk::Button::from_icon_name("object-flip-vertical-symbolic");
        swap.set_tooltip_text(Some(tr("Swap units")));
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&category);
        row.append(&swap);
        let header = gtk::Revealer::new();
        header.set_child(Some(&row));
        header.set_transition_type(gtk::RevealerTransitionType::SlideDown);

        let this = Self {
            header,
            category,
            swap,
            from: unit_picker(),
            to: unit_picker(),
            on: Cell::new(false),
            changed: Rc::default(),
        };
        this.fill(0);
        this.wire();
        this
    }

    fn wire(&self) {
        let changed = self.changed.clone();
        let tell: Rc<dyn Fn()> = Rc::new(move || {
            if let Some(changed) = changed.borrow().as_ref() {
                changed();
            }
        });
        for picker in [&self.from, &self.to] {
            let tell = tell.clone();
            picker.connect_selected_notify(move |_| tell());
        }
        let (from, to) = (self.from.downgrade(), self.to.downgrade());
        self.category.connect_selected_notify(move |category| {
            if let (Some(from), Some(to)) = (from.upgrade(), to.upgrade()) {
                fill(&from, &to, category.selected() as usize);
                tell();
            }
        });
        let (from, to) = (self.from.downgrade(), self.to.downgrade());
        self.swap.connect_clicked(move |_| {
            if let (Some(from), Some(to)) = (from.upgrade(), to.upgrade()) {
                let (a, b) = (from.selected(), to.selected());
                from.set_selected(b);
                to.set_selected(a);
            }
        });
    }

    fn fill(&self, category: usize) {
        fill(&self.from, &self.to, category);
    }

    /// The row with the category, to put above the display.
    pub fn header(&self) -> &gtk::Revealer {
        &self.header
    }

    pub fn from(&self) -> &gtk::DropDown {
        &self.from
    }

    pub fn to(&self) -> &gtk::DropDown {
        &self.to
    }

    /// A line of the display with its unit at the end.
    pub fn line(&self, value: &impl IsA<gtk::Widget>, unit: &gtk::DropDown) -> gtk::Box {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        line.append(value);
        line.append(unit);
        line
    }

    pub fn connect_changed(&self, changed: impl Fn() + 'static) {
        *self.changed.borrow_mut() = Some(Box::new(changed));
    }

    pub fn show(&self, on: bool) {
        self.on.set(on);
        self.header.set_reveal_child(on);
        self.from.set_visible(on);
        self.to.set_visible(on);
    }

    pub fn on(&self) -> bool {
        self.on.get()
    }

    /// `value` converted, when the converter is on.
    pub fn convert(&self, value: f64) -> Option<f64> {
        if !self.on() {
            return None;
        }
        let category = category(self.category.selected() as usize)?;
        let from = category.units.get(self.from.selected() as usize)?;
        let to = category.units.get(self.to.selected() as usize)?;
        Some(convert(value, from, to))
    }
}

fn category(at: usize) -> Option<&'static Category> {
    CATEGORIES.get(at)
}

fn unit_by_symbol(symbol: &str) -> Option<&'static Unit> {
    CATEGORIES
        .iter()
        .flat_map(|c| c.units)
        .find(|u| u.symbol == symbol)
}

/// Puts a category's units in both pickers, at the pair it starts with.
fn fill(from: &gtk::DropDown, to: &gtk::DropDown, at: usize) {
    let Some(category) = category(at) else {
        return;
    };
    let symbols: Vec<&str> = category.units.iter().map(|u| u.symbol).collect();
    let (a, b) = START.get(at).copied().unwrap_or((0, 1));
    for (picker, selected) in [(from, a), (to, b)] {
        picker.set_model(Some(&gtk::StringList::new(&symbols)));
        picker.set_selected(selected);
    }
}

/// A list of units: the symbol when closed, the name with it when open.
fn unit_picker() -> gtk::DropDown {
    let picker = gtk::DropDown::from_strings(&[]);
    let button = gtk::SignalListItemFactory::new();
    let names = gtk::SignalListItemFactory::new();
    for (factory, named) in [(&button, false), (&names, true)] {
        factory.connect_setup(|_, item| {
            if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
                let label = gtk::Label::new(None);
                label.set_xalign(0.0);
                item.set_child(Some(&label));
            }
        });
        factory.connect_bind(move |_, item| {
            let Some(item) = item.downcast_ref::<gtk::ListItem>() else {
                return;
            };
            let (Some(symbol), Some(label)) = (
                item.item().and_downcast::<gtk::StringObject>(),
                item.child().and_downcast::<gtk::Label>(),
            ) else {
                return;
            };
            let symbol: glib::GString = symbol.string();
            match unit_by_symbol(&symbol).filter(|_| named) {
                Some(unit) => label.set_text(&format!("{} ({symbol})", tr(unit.name))),
                None => label.set_text(&symbol),
            }
        });
    }
    picker.set_factory(Some(&button));
    picker.set_list_factory(Some(&names));
    picker.set_valign(gtk::Align::Center);
    picker.set_visible(false);
    picker.add_css_class("calc-unit");
    picker
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_category_starts_with_two_of_its_units() {
        assert_eq!(START.len(), CATEGORIES.len());
        for (category, (from, to)) in CATEGORIES.iter().zip(START) {
            assert!(from != to, "{}", category.name);
            assert!((from as usize) < category.units.len(), "{}", category.name);
            assert!((to as usize) < category.units.len(), "{}", category.name);
        }
    }

    #[test]
    fn every_category_and_unit_is_translated() {
        let names = CATEGORIES
            .iter()
            .flat_map(|c| std::iter::once(c.name).chain(c.units.iter().map(|u| u.name)));
        let missing = nodalix_ui::lacking(names, crate::i18n::ES);
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
    }
}
