//! The find and replace bar.

use std::rc::Rc;

use ndl::gtk;
use nodalia_gtk as ndl;
use sourceview5 as sv;
use sv::prelude::*;

use crate::i18n::tr;

pub struct Search {
    pub bar: gtk::SearchBar,
    entry: gtk::SearchEntry,
    replace_row: gtk::Box,
    replace_entry: gtk::Entry,
    count: gtk::Label,
    context: sv::SearchContext,
    settings: sv::SearchSettings,
    buffer: sv::Buffer,
    view: sv::View,
}

impl Search {
    pub fn new(buffer: &sv::Buffer, view: &sv::View) -> Rc<Self> {
        let settings = sv::SearchSettings::new();
        settings.set_wrap_around(true);
        let context = sv::SearchContext::new(buffer, Some(&settings));
        context.set_highlight(true);

        let entry = gtk::SearchEntry::new();
        entry.set_hexpand(true);
        entry.set_width_chars(28);
        let count = gtk::Label::new(None);
        count.add_css_class("editor-count");
        let previous = gtk::Button::from_icon_name("go-up-symbolic");
        previous.set_tooltip_text(Some(tr("Previous match")));
        let next = gtk::Button::from_icon_name("go-down-symbolic");
        next.set_tooltip_text(Some(tr("Next match")));
        let case = gtk::ToggleButton::with_label("Aa");
        case.set_tooltip_text(Some(tr("Match case")));
        let arrows = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        arrows.add_css_class("linked");
        arrows.append(&previous);
        arrows.append(&next);

        let find_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        find_row.append(&entry);
        find_row.append(&count);
        find_row.append(&case);
        find_row.append(&arrows);

        let replace_entry = gtk::Entry::new();
        replace_entry.set_hexpand(true);
        replace_entry.set_placeholder_text(Some(tr("Replace with")));
        let replace = gtk::Button::with_label(tr("Replace"));
        let replace_all = gtk::Button::with_label(tr("Replace all"));
        let replace_row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        replace_row.append(&replace_entry);
        replace_row.append(&replace);
        replace_row.append(&replace_all);
        replace_row.set_visible(false);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 6);
        column.add_css_class("editor-search");
        column.append(&find_row);
        column.append(&replace_row);
        let bar = gtk::SearchBar::new();
        bar.set_child(Some(&column));
        bar.connect_entry(&entry);
        bar.set_show_close_button(false);

        let this = Rc::new(Self {
            bar,
            entry,
            replace_row,
            replace_entry,
            count,
            context,
            settings,
            buffer: buffer.clone(),
            view: view.clone(),
        });

        let weak = Rc::downgrade(&this);
        this.entry.connect_search_changed({
            let weak = weak.clone();
            move |entry| {
                let Some(this) = weak.upgrade() else { return };
                let text = entry.text();
                this.settings
                    .set_search_text(if text.is_empty() { None } else { Some(&text) });
                this.update_count();
                // Show the first match from where the cursor is, as typing narrows it down.
                this.step(true, true);
            }
        });
        this.entry.connect_activate({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step(true, false);
                }
            }
        });
        this.entry.connect_stop_search({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.close();
                }
            }
        });
        // Escape in the replace field closes the bar too (the search field does it itself).
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed({
            let weak = weak.clone();
            move |_, key, _, _| match weak.upgrade() {
                Some(this) if key == gtk::gdk::Key::Escape => {
                    this.close();
                    gtk::glib::Propagation::Stop
                }
                _ => gtk::glib::Propagation::Proceed,
            }
        });
        this.replace_entry.add_controller(keys);
        this.replace_entry.connect_activate({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.replace_one();
                }
            }
        });
        previous.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step(false, false);
                }
            }
        });
        next.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.step(true, false);
                }
            }
        });
        case.connect_toggled({
            let weak = weak.clone();
            move |button| {
                if let Some(this) = weak.upgrade() {
                    this.settings.set_case_sensitive(button.is_active());
                    this.update_count();
                }
            }
        });
        replace.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.replace_one();
                }
            }
        });
        replace_all.connect_clicked({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.replace_everywhere();
                }
            }
        });
        this.context.connect_occurrences_count_notify({
            let weak = weak.clone();
            move |_| {
                if let Some(this) = weak.upgrade() {
                    this.update_count();
                }
            }
        });
        this
    }

    /// Opens the bar, with the selected text (a word or less) as the thing to find.
    pub fn show(&self, with_replace: bool) {
        self.replace_row.set_visible(with_replace);
        if let Some((start, end)) = self.buffer.selection_bounds() {
            let text = self.buffer.text(&start, &end, false);
            if !text.is_empty() && !text.contains('\n') && text.chars().count() <= 100 {
                self.entry.set_text(&text);
            }
        }
        self.bar.set_search_mode(true);
        if with_replace && !self.entry.text().is_empty() {
            self.replace_entry.grab_focus();
        } else {
            self.entry.grab_focus();
            self.entry.select_region(0, -1);
        }
    }

    pub fn close(&self) {
        self.bar.set_search_mode(false);
        self.view.grab_focus();
    }

    pub fn is_open(&self) -> bool {
        self.bar.is_search_mode()
    }

    fn update_count(&self) {
        let text = if self.settings.search_text().is_none() {
            String::new()
        } else {
            match self.context.occurrences_count() {
                0 => tr("No matches").to_string(),
                // Still counting.
                n if n < 0 => String::new(),
                1 => format!("1 {}", tr("match")),
                n => format!("{n} {}", tr("matches")),
            }
        };
        self.count.set_text(&text);
        self.entry.set_css_classes(if text == tr("No matches") {
            &["error"]
        } else {
            &[]
        });
    }

    /// Selects the next (or previous) match. `from_start` begins at the start of the selection
    /// instead of after it, so that typing more of a word keeps the same match.
    pub fn step(&self, forward: bool, from_start: bool) {
        if self.settings.search_text().is_none() {
            return;
        }
        let found = match self.buffer.selection_bounds() {
            Some((start, end)) => {
                if forward {
                    self.context.forward(if from_start { &start } else { &end })
                } else {
                    self.context.backward(&start)
                }
            }
            None => {
                let at = self.buffer.iter_at_mark(&self.buffer.get_insert());
                if forward {
                    self.context.forward(&at)
                } else {
                    self.context.backward(&at)
                }
            }
        };
        if let Some((start, end, _wrapped)) = found {
            self.buffer.select_range(&start, &end);
            self.view
                .scroll_to_mark(&self.buffer.get_insert(), 0.1, false, 0.0, 0.0);
        }
    }

    fn replace_one(&self) {
        let Some((mut start, mut end)) = self.buffer.selection_bounds() else {
            self.step(true, true);
            return;
        };
        // Only a selection that is a match is replaced; anything else just moves to the next.
        let is_match = self
            .context
            .forward(&start)
            .is_some_and(|(s, e, _)| s == start && e == end);
        if is_match {
            let text = self.replace_entry.text();
            let _ = self.context.replace(&mut start, &mut end, &text);
        }
        self.step(true, false);
    }

    fn replace_everywhere(&self) {
        let text = self.replace_entry.text();
        let _ = self.context.replace_all(&text);
    }
}
