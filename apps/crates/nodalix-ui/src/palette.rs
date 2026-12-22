//! The command palette: every action of a window, found by typing part of its name.

use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::dialogs::Tr;

/// What Ctrl+Shift+P shows: a name, and the action of the window that does it.
pub struct Command {
    pub label: String,
    pub action: String,
}

impl Command {
    pub fn new(label: impl Into<String>, action: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            action: action.into(),
        }
    }
}

/// Shows the palette over `parent`: type to narrow the list, Enter to run the marked command.
pub fn palette(parent: &impl IsA<gtk::Widget>, tr: Tr, commands: Vec<Command>) {
    let parent = parent.as_ref().clone();
    let application = parent
        .root()
        .and_downcast::<gtk::Window>()
        .and_then(|w| w.application());

    let entry = gtk::SearchEntry::new();
    entry.set_placeholder_text(Some(tr("Search actions…")));
    let list = gtk::ListBox::new();
    list.add_css_class("nodalix-palette-list");
    list.set_selection_mode(gtk::SelectionMode::Browse);
    for command in &commands {
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 16);
        let label = gtk::Label::new(Some(&command.label));
        label.set_xalign(0.0);
        label.set_hexpand(true);
        label.set_ellipsize(gtk::pango::EllipsizeMode::End);
        line.append(&label);
        let accel = application
            .as_ref()
            .and_then(|a| a.accels_for_action(&command.action).into_iter().next());
        if let Some((key, mods)) = accel.and_then(|a| gtk::accelerator_parse(a.as_str())) {
            let keys = gtk::Label::new(Some(&gtk::accelerator_get_label(key, mods)));
            keys.add_css_class("dim-label");
            line.append(&keys);
        }
        list.append(&line);
    }
    let empty = gtk::Label::new(Some(tr("No actions found")));
    empty.add_css_class("dim-label");
    empty.set_margin_top(18);
    list.set_placeholder(Some(&empty));

    let scroller = gtk::ScrolledWindow::new();
    scroller.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroller.set_vexpand(true);
    scroller.set_child(Some(&list));
    let content = gtk::Box::new(gtk::Orientation::Vertical, 8);
    content.add_css_class("nodalix-palette");
    content.append(&entry);
    content.append(&scroller);

    let dialog = ndl::Dialog::new();
    dialog.set_title(tr("Command palette"));
    dialog.set_content_width(480);
    dialog.set_content_height(380);
    dialog.set_child(Some(&content));

    // The labels, in the order of the rows; a row's place is its command.
    let labels: std::rc::Rc<Vec<String>> =
        std::rc::Rc::new(commands.iter().map(|c| c.label.clone()).collect());
    let ranked = std::rc::Rc::new(std::cell::RefCell::new(Vec::<usize>::new()));
    let narrow = {
        let (labels, ranked) = (labels.clone(), ranked.clone());
        let list = list.downgrade();
        move |query: &str| {
            let Some(list) = list.upgrade() else {
                return;
            };
            let names: Vec<&str> = labels.iter().map(String::as_str).collect();
            *ranked.borrow_mut() = rank(query, &names);
            list.invalidate_filter();
            list.invalidate_sort();
            let best = ranked.borrow().first().copied();
            let row = best.and_then(|at| row_of(&list, at));
            list.select_row(row.as_ref());
        }
    };
    // Rows are sorted in place, so a row remembers which command it is.
    for at in 0..commands.len() {
        if let Some(row) = i32::try_from(at).ok().and_then(|i| list.row_at_index(i)) {
            row.set_widget_name(&at.to_string());
        }
    }
    {
        let ranked = ranked.clone();
        list.set_filter_func(move |row| {
            let ranked = ranked.borrow();
            ranked.is_empty() && labels.is_empty() || ranked.contains(&number(row))
        });
    }
    {
        let ranked = ranked.clone();
        list.set_sort_func(move |a, b| {
            let ranked = ranked.borrow();
            let place = |row: &gtk::ListBoxRow| ranked.iter().position(|&n| n == number(row));
            place(a).cmp(&place(b)).into()
        });
    }
    narrow("");
    entry.connect_search_changed(move |entry| narrow(&entry.text()));

    let actions: std::rc::Rc<Vec<String>> =
        std::rc::Rc::new(commands.into_iter().map(|c| c.action).collect());
    let run = {
        let dialog = dialog.downgrade();
        let parent = parent.downgrade();
        move |row: &gtk::ListBoxRow| {
            let (Some(dialog), Some(action)) = (dialog.upgrade(), actions.get(number(row))) else {
                return;
            };
            let (action, parent) = (action.clone(), parent.clone());
            dialog.close();
            // Once the palette is gone and the focus is back where it was.
            glib::idle_add_local_once(move || {
                if let Some(parent) = parent.upgrade() {
                    // A command that cannot run now does nothing, like its greyed menu item.
                    let _ = parent.activate_action(&action, None);
                }
            });
        }
    };
    list.connect_row_activated({
        let run = run.clone();
        move |_, row| run(row)
    });
    entry.connect_activate({
        let list = list.downgrade();
        move |_| {
            if let Some(row) = list.upgrade().and_then(|l| l.selected_row()) {
                run(&row);
            }
        }
    });
    entry.connect_stop_search({
        let dialog = dialog.downgrade();
        move |_| {
            if let Some(dialog) = dialog.upgrade() {
                dialog.close();
            }
        }
    });
    // Up and down move the mark while the typing stays in the entry.
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    keys.connect_key_pressed({
        let list = list.downgrade();
        move |_, key, _, _| {
            let by = match key {
                gdk::Key::Down => 1,
                gdk::Key::Up => -1,
                _ => return glib::Propagation::Proceed,
            };
            if let Some(list) = list.upgrade() {
                step(&list, &ranked.borrow(), by);
            }
            glib::Propagation::Stop
        }
    });
    content.add_controller(keys);

    // NDL takes the focus off the window while a dialog is up and does not give it back: what
    // is typed next would go to whatever button gets it.
    let before = parent
        .root()
        .and_then(|root| root.focus())
        .map(|widget| widget.downgrade());
    dialog.connect_closed(move |_| {
        if let Some(widget) = before.as_ref().and_then(glib::WeakRef::upgrade) {
            widget.grab_focus();
        }
    });
    dialog.present(Some(&parent));
    entry.grab_focus();
}

fn number(row: &gtk::ListBoxRow) -> usize {
    row.widget_name().parse().unwrap_or(usize::MAX)
}

fn row_of(list: &gtk::ListBox, at: usize) -> Option<gtk::ListBoxRow> {
    let mut child = list.first_child();
    while let Some(widget) = child {
        child = widget.next_sibling();
        if let Ok(row) = widget.downcast::<gtk::ListBoxRow>() {
            if number(&row) == at {
                return Some(row);
            }
        }
    }
    None
}

/// Marks the command `by` places from the marked one, and scrolls to it.
fn step(list: &gtk::ListBox, ranked: &[usize], by: isize) {
    let now = list
        .selected_row()
        .and_then(|r| ranked.iter().position(|&n| n == number(&r)));
    let Some(last) = ranked.len().checked_sub(1) else {
        return;
    };
    let next = now.map_or(0, |now| now.saturating_add_signed(by).min(last));
    let Some(row) = row_of(list, ranked[next]) else {
        return;
    };
    list.select_row(Some(&row));
    let adjustment = list
        .ancestor(gtk::ScrolledWindow::static_type())
        .and_downcast::<gtk::ScrolledWindow>()
        .map(|s| s.vadjustment());
    if let (Some(adjustment), Some(bounds)) = (adjustment, row.compute_bounds(list)) {
        let (top, height) = (f64::from(bounds.y()), f64::from(bounds.height()));
        adjustment.clamp_page(top, top + height);
    }
}

/// The commands that match `query`, best first: their places in `labels`.
pub fn rank(query: &str, labels: &[&str]) -> Vec<usize> {
    let query = plain(query);
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(u8, usize)> = labels
        .iter()
        .enumerate()
        .filter_map(|(at, label)| {
            let label = plain(label);
            // A command is as good as its worst word.
            words
                .iter()
                .try_fold(0, |worst, word| Some(worst.max(how_well(word, &label)?)))
                .map(|score| (score, at))
        })
        .collect();
    found.sort_unstable();
    found.into_iter().map(|(_, at)| at).collect()
}

/// Lower case and without accents, so that "tamano" finds "Tamaño".
fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' => 'a',
            'é' | 'è' | 'ë' => 'e',
            'í' | 'ì' | 'ï' => 'i',
            'ó' | 'ò' | 'ö' => 'o',
            'ú' | 'ù' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// How `word` is in `label`, the lower the better: at its start, at the start of a word, as the
/// first letters of its words, or inside it.
fn how_well(word: &str, label: &str) -> Option<u8> {
    if label.starts_with(word) {
        return Some(0);
    }
    if label.split_whitespace().any(|w| w.starts_with(word)) {
        return Some(1);
    }
    let initials: String = label
        .split_whitespace()
        .filter_map(|w| w.chars().next())
        .collect();
    if initials.starts_with(word) {
        return Some(2);
    }
    label.contains(word).then_some(3)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LABELS: [&str; 5] = [
        "New tab",
        "New window",
        "Split right",
        "Tamaño real",
        "Siguiente pestaña",
    ];

    #[test]
    fn nothing_typed_lists_everything_as_given() {
        assert_eq!(rank("", &LABELS), [0, 1, 2, 3, 4]);
        assert_eq!(rank("  ", &LABELS), [0, 1, 2, 3, 4]);
    }

    #[test]
    fn a_start_beats_a_word_start_beats_the_middle() {
        let labels = ["Show tabs", "Stab", "Table"];
        assert_eq!(rank("tab", &labels), [2, 0, 1]);
    }

    #[test]
    fn case_and_accents_do_not_matter() {
        assert_eq!(rank("TAMANO", &LABELS), [3]);
        assert_eq!(rank("pestana", &LABELS), [4]);
    }

    #[test]
    fn every_typed_word_has_to_be_there() {
        assert_eq!(rank("new win", &LABELS), [1]);
        assert_eq!(rank("win new", &LABELS), [1]);
        assert!(rank("new split", &LABELS).is_empty());
    }

    #[test]
    fn initials_count_for_more_than_the_middle_of_a_word() {
        // "nt" is New Tab before it is the middle of "Siguiente".
        assert_eq!(rank("nt", &LABELS), [0, 4]);
        assert_eq!(rank("sr", &LABELS), [2]);
        assert!(rank("zz", &LABELS).is_empty());
    }
}
