//! What a one-window app is made of, so that each app writes only what is its own: the
//! application, its menu and actions, work off the main thread, and the small widgets several of
//! them share.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

/// A window `run` can manage.
pub trait AppWindow: 'static {
    fn window(&self) -> &ndl::ApplicationWindow;

    /// What was named on the command line (files, links).
    fn open(self: Rc<Self>, _arguments: &[String]) {}
}

/// Runs an app with a single window: a second launch brings it forward and hands it what it was
/// started with.
/// The two keys people bring from other systems: Ctrl+W closes the window and Ctrl+Q quits.
/// Quitting closes every window in turn, so each still asks about what is not saved. Not for the
/// Terminal, where both belong to the shell.
pub fn closing_keys(app: &gtk::Application) {
    let quit = gio::SimpleAction::new("quit", None);
    let weak = app.downgrade();
    quit.connect_activate(move |_, _| {
        if let Some(app) = weak.upgrade() {
            for window in app.windows() {
                window.close();
            }
        }
    });
    app.add_action(&quit);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
}

pub fn run<W: AppWindow>(
    id: &str,
    css: &'static str,
    accels: &'static [(&'static str, &'static [&'static str])],
    new: fn(&gtk::Application) -> Rc<W>,
) -> glib::ExitCode {
    let app = gtk::Application::builder()
        .application_id(id)
        .flags(gio::ApplicationFlags::HANDLES_COMMAND_LINE)
        .build();
    app.connect_startup(move |app| {
        crate::init(css);
        closing_keys(app);
        for (action, keys) in accels {
            app.set_accels_for_action(action, keys);
        }
    });
    let slot: Rc<RefCell<Option<Rc<W>>>> = Rc::default();
    app.connect_command_line(move |app, line| {
        let shown = slot.borrow().clone();
        let window = shown.unwrap_or_else(|| {
            let window = new(app);
            let held = slot.clone();
            window.window().connect_close_request(move |_| {
                held.borrow_mut().take();
                glib::Propagation::Proceed
            });
            *slot.borrow_mut() = Some(window.clone());
            window
        });
        window.window().present();
        let cwd = line.cwd();
        let arguments: Vec<String> = line
            .arguments()
            .iter()
            .skip(1)
            .map(|a| a.to_string_lossy().into_owned())
            .map(|a| match &cwd {
                // A file named relative to where the command was typed.
                Some(cwd) if !a.contains("://") && cwd.join(&a).exists() => {
                    cwd.join(&a).to_string_lossy().into_owned()
                }
                _ => a,
            })
            .collect();
        if !arguments.is_empty() {
            window.open(&arguments);
        }
        0.into()
    });
    app.run()
}

/// Adds the action `name` to the window, calling `run` on its owner while it lives.
pub fn action<T: 'static>(
    map: &impl IsA<gio::ActionMap>,
    owner: &Rc<T>,
    name: &str,
    run: impl Fn(&Rc<T>) + 'static,
) {
    let action = gio::SimpleAction::new(name, None);
    let weak = Rc::downgrade(owner);
    action.connect_activate(move |_, _| {
        if let Some(owner) = weak.upgrade() {
            run(&owner);
        }
    });
    map.add_action(&action);
}

/// One line of a menu: label, action and icon.
pub type MenuLine<'a> = (&'a str, &'a str, &'a str);

/// The header's menu button, one block per section.
pub fn menu_button(sections: &[&[MenuLine]]) -> gtk::MenuButton {
    let menu = gio::Menu::new();
    for lines in sections {
        let section = gio::Menu::new();
        for (label, action, icon) in *lines {
            section.append_item(&ndl::menu_item(label, action, icon));
        }
        menu.append_section(None, &section);
    }
    let popover = gtk::PopoverMenu::from_model(Some(&menu));
    ndl::menu_rows(&popover);
    let button = gtk::MenuButton::new();
    button.set_icon_name("open-menu-symbolic");
    button.set_popover(Some(&popover));
    button
}

/// A button that only shows a picture, named for those who cannot see it.
pub fn icon_button(icon: &str, name: &str) -> gtk::Button {
    let button = gtk::Button::from_icon_name(icon);
    button.set_tooltip_text(Some(name));
    button.update_property(&[gtk::accessible::Property::Label(name)]);
    button
}

/// Does `work` off the main thread and hands the result to `done` on it.
pub fn background<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(T) + 'static,
) {
    glib::spawn_future_local(async move {
        // The only error is a panic in the work, which has already been reported.
        if let Ok(result) = gio::spawn_blocking(work).await {
            done(result);
        }
    });
}

/// Runs something once after calls to it stop for a moment, so that a burst of changes is one
/// reload.
#[derive(Clone, Default)]
pub struct Debounce(Rc<Cell<u64>>);

impl Debounce {
    pub fn call(&self, after_ms: u64, run: impl FnOnce() + 'static) {
        let turn = self.0.get() + 1;
        self.0.set(turn);
        let latest = self.0.clone();
        glib::timeout_add_local_once(std::time::Duration::from_millis(after_ms), move || {
            if latest.get() == turn {
                run();
            }
        });
    }
}

/// `#rrggbb` as fractions of red, green and blue.
pub fn rgb(color: &str) -> (f64, f64, f64) {
    let part = |at: usize| {
        color
            .get(at..at + 2)
            .and_then(|h| u8::from_str_radix(h, 16).ok())
            .map_or(0.5, |v| f64::from(v) / 255.0)
    };
    (part(1), part(3), part(5))
}

/// A round dot of a calendar's or a list's colour.
pub fn color_dot(color: &str, size: i32) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::new();
    area.set_content_width(size);
    area.set_content_height(size);
    area.set_valign(gtk::Align::Center);
    let (r, g, b) = rgb(color);
    area.set_draw_func(move |_, cr, w, h| {
        cr.set_source_rgb(r, g, b);
        let radius = f64::from(w.min(h)) / 2.0;
        cr.arc(
            f64::from(w) / 2.0,
            f64::from(h) / 2.0,
            radius,
            0.0,
            std::f64::consts::TAU,
        );
        // A dot that cannot be drawn is just not there.
        let _ = cr.fill();
    });
    area
}

/// The colours offered for a new calendar or list.
pub const COLORS: &[&str] = &[
    "#3584e4", "#33d17a", "#f6d32d", "#ff7800", "#e01b24", "#9141ac", "#986a44", "#5e5c64",
];

/// A row of colour choices; what it returns reads the chosen one.
pub fn color_picker(initial: &str) -> (gtk::Box, Rc<RefCell<String>>) {
    let chosen = Rc::new(RefCell::new(initial.to_string()));
    let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
    row.set_halign(gtk::Align::Center);
    let mut group: Option<gtk::ToggleButton> = None;
    for color in COLORS {
        let button = gtk::ToggleButton::new();
        button.set_child(Some(&color_dot(color, 18)));
        button.add_css_class("flat");
        button.add_css_class("circular");
        button.set_tooltip_text(Some(color));
        button.set_group(group.as_ref());
        button.set_active(*color == initial);
        let chosen = chosen.clone();
        button.connect_toggled(move |b| {
            if b.is_active() {
                *chosen.borrow_mut() = (*color).to_string();
            }
        });
        row.append(&button);
        group.get_or_insert(button);
    }
    (row, chosen)
}

/// A question answered with a line of text. `done` gets it, trimmed, unless it is empty or the
/// person cancels.
pub fn ask_text(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    initial: &str,
    cancel: &str,
    accept: &str,
    extra: Option<&gtk::Widget>,
    done: impl Fn(String) + 'static,
) {
    let entry = gtk::Entry::new();
    entry.set_text(initial);
    ask_entry(parent, heading, &entry, cancel, accept, extra, done);
}

/// [`ask_text`] with an entry the caller has set up, for a placeholder or a kind of input.
pub fn ask_entry(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    entry: &gtk::Entry,
    cancel: &str,
    accept: &str,
    extra: Option<&gtk::Widget>,
    done: impl Fn(String) + 'static,
) {
    let dialog = ndl::AlertDialog::new(Some(heading), None);
    let body = gtk::Box::new(gtk::Orientation::Vertical, 12);
    body.append(entry);
    if let Some(extra) = extra {
        body.append(extra);
    }
    dialog.set_extra_child(Some(&body));
    dialog.add_response("cancel", cancel);
    dialog.add_response("accept", accept);
    dialog.set_response_appearance("accept", ndl::ResponseAppearance::Suggested);
    dialog.set_default_response(Some("accept"));
    dialog.set_close_response("cancel");
    // The alert's buttons only hold weak references to it: keep it until it is answered.
    let keep = Rc::new(RefCell::new(Some(dialog.clone())));
    entry.connect_activate({
        let keep = keep.clone();
        move |_| {
            // Let go of the slot first: answering empties it.
            let dialog = keep.borrow().clone();
            if let Some(dialog) = dialog {
                dialog.activate_default();
            }
        }
    });
    let typed = entry.clone();
    dialog.connect_response(None, move |_, id| {
        keep.borrow_mut().take();
        let text = typed.text().trim().to_string();
        if id == "accept" && !text.is_empty() {
            done(text);
        }
    });
    dialog.present(Some(parent));
    entry.grab_focus();
}

/// A yes-or-no question before something is lost. `done` runs on yes.
pub fn confirm(
    parent: &impl IsA<gtk::Widget>,
    heading: &str,
    body: &str,
    cancel: &str,
    accept: &str,
    done: impl Fn() + 'static,
) {
    let dialog = ndl::AlertDialog::new(Some(heading), Some(body));
    dialog.add_response("cancel", cancel);
    dialog.add_response("accept", accept);
    dialog.set_response_appearance("accept", ndl::ResponseAppearance::Destructive);
    dialog.set_close_response("cancel");
    let keep = RefCell::new(Some(dialog.clone()));
    dialog.connect_response(None, move |_, id| {
        keep.borrow_mut().take();
        if id == "accept" {
            done();
        }
    });
    dialog.present(Some(parent));
}

/// A button showing a date that opens a month to choose another. The date is `(year, month,
/// day)`; `show` writes it for the button.
pub fn date_button(
    initial: (i32, i32, i32),
    show: fn((i32, i32, i32)) -> String,
    changed: impl Fn((i32, i32, i32)) + 'static,
) -> gtk::MenuButton {
    let calendar = gtk::Calendar::new();
    let button = gtk::MenuButton::new();
    let popover = gtk::Popover::new();
    popover.set_child(Some(&calendar));
    button.set_popover(Some(&popover));
    button.set_label(&show(initial));
    select_day(&calendar, initial);
    let shown = button.clone();
    calendar.connect_day_selected(move |c| {
        let date = c.date();
        let date = (date.year(), date.month(), date.day_of_month());
        shown.set_label(&show(date));
        changed(date);
    });
    button
}

fn select_day(calendar: &gtk::Calendar, (year, month, day): (i32, i32, i32)) {
    // Noon UTC is the same day whatever the zone the calendar reads it in.
    if let Ok(date) = glib::DateTime::from_utc(year, month, day, 12, 0, 0.0) {
        calendar.set_date(&date);
    }
}

/// `HH:MM` as minutes after midnight.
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

/// An entry for a time of day. An unreadable text is marked and leaves the last good value.
pub fn time_entry(initial: u16, changed: impl Fn(u16) + 'static) -> gtk::Entry {
    let entry = gtk::Entry::new();
    entry.set_text(&format_time(initial));
    entry.set_width_chars(5);
    entry.set_max_width_chars(5);
    entry.connect_changed(move |e| match parse_time(&e.text()) {
        Some(minutes) => {
            e.remove_css_class("error");
            changed(minutes);
        }
        None => e.add_css_class("error"),
    });
    entry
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

    #[test]
    fn colors_become_fractions() {
        assert_eq!(rgb("#ff0000"), (1.0, 0.0, 0.0));
        assert_eq!(rgb("nonsense").0, 0.5);
    }
}
