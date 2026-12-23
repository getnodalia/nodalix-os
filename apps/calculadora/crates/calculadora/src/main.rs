//! Nodalix Calculator.

mod converter;
mod i18n;

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use calculadora_core::{evaluate, format_number, Angle, Error};
use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::converter::Converter;
use crate::i18n::tr;

const APP_ID: &str = "os.nodalix.Calculator";
const STYLE: &str = include_str!("style.css");
/// The app's own icon (`os.nodalix.Calculator`) comes with the icon theme; until it does, the
/// theme's generic calculator icon stands in.
const ICON: &str = "os.nodalix.Calculator";
/// The history keeps this many lines.
const HISTORY: usize = 200;
/// Width of the history panel, in pixels.
const HISTORY_WIDTH: i32 = 240;

fn main() -> glib::ExitCode {
    let app = gtk::Application::builder().application_id(APP_ID).build();
    app.connect_startup(|app| {
        nodalix_ui::init(STYLE);
        nodalix_ui::closing_keys(app);
        app.set_accels_for_action("win.history", &["<Control>h"]);
        app.set_accels_for_action("win.scientific", &["<Control>s"]);
        app.set_accels_for_action("win.converter", &["<Control>u"]);
        app.set_accels_for_action("win.copy-result", &["<Control><Shift>c"]);
        app.set_accels_for_action("win.clear", &["Escape"]);
    });
    // The calculator lives as long as its window: the buttons only hold weak references to it.
    let slot: Rc<RefCell<Option<Rc<Calculator>>>> = Rc::new(RefCell::new(None));
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        let calculator = Calculator::new(app);
        let held = Rc::downgrade(&slot);
        calculator.window.connect_close_request(move |_| {
            if let Some(held) = held.upgrade() {
                held.borrow_mut().take();
            }
            glib::Propagation::Proceed
        });
        calculator.window.present();
        *slot.borrow_mut() = Some(calculator);
    });
    app.run()
}

/// What an action does, given the calculator.
type Run = Box<dyn Fn(&Rc<Calculator>)>;

struct Calculator {
    window: ndl::ApplicationWindow,
    entry: gtk::Entry,
    result: gtk::Label,
    history_list: gtk::ListBox,
    history_revealer: gtk::Revealer,
    scientific_revealer: gtk::Revealer,
    converter: Converter,
    toasts: ndl::ToastOverlay,
    angle: Cell<Angle>,
    ans: Cell<f64>,
    /// `(expression, shown result)` of each calculation, newest first.
    history: RefCell<Vec<(String, String)>>,
    comma: bool,
}

impl Calculator {
    fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Calculator")));
        window.set_icon_name(Some(ICON));
        window.set_default_size(380, 620);
        window.set_size_request(320, 480);
        let this = Rc::new(Self {
            window,
            entry: gtk::Entry::new(),
            result: gtk::Label::new(None),
            history_list: gtk::ListBox::new(),
            history_revealer: gtk::Revealer::new(),
            scientific_revealer: gtk::Revealer::new(),
            converter: Converter::new(),
            toasts: ndl::ToastOverlay::new(),
            angle: Cell::new(Angle::Degrees),
            ans: Cell::new(0.0),
            history: RefCell::new(Vec::new()),
            comma: nodalix_ui::spanish(),
        });
        this.build();
        this
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        let history_toggle = gtk::ToggleButton::new();
        history_toggle.set_icon_name("document-open-recent-symbolic");
        history_toggle.set_tooltip_text(Some(tr("Show or hide the history")));
        header.pack_start(&history_toggle);
        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let menu = gio::Menu::new();
        let modes = gio::Menu::new();
        modes.append(Some(tr("Scientific")), Some("win.scientific"));
        modes.append(Some(tr("Radians")), Some("win.radians"));
        modes.append(Some(tr("Convert units")), Some("win.converter"));
        menu.append_section(None, &modes);
        let more = gio::Menu::new();
        more.append_item(&ndl::menu_item(
            tr("Copy result"),
            "win.copy-result",
            "edit-copy-symbolic",
        ));
        more.append_item(&ndl::menu_item(
            tr("Clear history"),
            "win.clear-history",
            "edit-delete-symbolic",
        ));
        more.append_item(&ndl::menu_item(
            tr("About"),
            "win.about",
            "help-about-symbolic",
        ));
        menu.append_section(None, &more);
        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);

        // The display.
        self.entry.add_css_class("calc-expression");
        gtk::prelude::EditableExt::set_alignment(&self.entry, 1.0);
        self.entry.set_has_frame(false);
        self.entry.set_hexpand(true);
        self.entry.set_placeholder_text(Some("0"));
        self.entry.set_input_purpose(gtk::InputPurpose::FreeForm);
        self.result.add_css_class("calc-result");
        self.result.set_xalign(1.0);
        self.result.set_selectable(false);
        let display = gtk::Box::new(gtk::Orientation::Vertical, 4);
        display.add_css_class("calc-display");
        self.result.set_hexpand(true);
        display.append(self.converter.header());
        display.append(&self.converter.line(&self.entry, self.converter.from()));
        display.append(&self.converter.line(&self.result, self.converter.to()));

        // The keys.
        let keys = gtk::Grid::new();
        keys.add_css_class("calc-keys");
        keys.set_row_spacing(6);
        keys.set_column_spacing(6);
        keys.set_row_homogeneous(true);
        keys.set_column_homogeneous(true);
        keys.set_vexpand(true);
        let decimal = if self.comma { "," } else { "." };
        let layout: [[(&str, &str); 4]; 6] = [
            [("C", "clear"), ("⌫", "back"), ("(", "("), (")", ")")],
            [("7", "7"), ("8", "8"), ("9", "9"), ("÷", "÷")],
            [("4", "4"), ("5", "5"), ("6", "6"), ("×", "×")],
            [("1", "1"), ("2", "2"), ("3", "3"), ("−", "−")],
            [("0", "0"), (decimal, decimal), ("%", "%"), ("+", "+")],
            [("π", "π"), ("√", "√("), ("xʸ", "^"), ("=", "equals")],
        ];
        for (row, line) in layout.iter().enumerate() {
            for (col, (label, action)) in line.iter().enumerate() {
                let button = self.key(label, action);
                if matches!(*action, "÷" | "×" | "−" | "+") {
                    button.add_css_class("operator");
                }
                if *action == "equals" {
                    button.add_css_class("equals");
                }
                keys.attach(&button, col as i32, row as i32, 1, 1);
            }
        }

        // The scientific keys, hidden until asked for.
        let science = gtk::Grid::new();
        science.add_css_class("calc-keys");
        science.set_row_spacing(6);
        science.set_column_spacing(6);
        science.set_row_homogeneous(true);
        science.set_column_homogeneous(true);
        let functions: [[(&str, &str); 4]; 2] = [
            [
                ("sin", "sin("),
                ("cos", "cos("),
                ("tan", "tan("),
                ("n!", "!"),
            ],
            [
                ("ln", "ln("),
                ("log", "log("),
                ("eˣ", "exp("),
                ("Ans", "ans"),
            ],
        ];
        for (row, line) in functions.iter().enumerate() {
            for (col, (label, text)) in line.iter().enumerate() {
                let button = self.key(label, text);
                button.add_css_class("function");
                science.attach(&button, col as i32, row as i32, 1, 1);
            }
        }
        self.scientific_revealer.set_child(Some(&science));
        self.scientific_revealer
            .set_transition_type(gtk::RevealerTransitionType::SlideUp);

        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.set_hexpand(true);
        column.append(&display);
        column.append(&self.scientific_revealer);
        column.append(&keys);

        // The history.
        // The window grows by the width of the history when it opens and gives it back when it
        // closes, so the keys keep their size.
        {
            let weak = Rc::downgrade(self);
            history_toggle.connect_toggled(move |toggle| {
                let Some(this) = weak.upgrade() else { return };
                let (width, height) = (this.window.width(), this.window.height());
                if width <= 0 || this.window.is_maximized() || this.window.is_fullscreen() {
                    return;
                }
                let width = if toggle.is_active() {
                    width + HISTORY_WIDTH
                } else {
                    (width - HISTORY_WIDTH).max(320)
                };
                this.window.set_default_size(width, height);
            });
        }
        self.history_list.add_css_class("calc-history");
        self.history_list
            .set_selection_mode(gtk::SelectionMode::None);
        self.history_list.set_activate_on_single_click(true);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_child(Some(&self.history_list));
        scroll.set_size_request(HISTORY_WIDTH, -1);
        scroll.set_vexpand(true);
        scroll.set_hscrollbar_policy(gtk::PolicyType::Never);
        self.history_revealer.set_child(Some(&scroll));
        self.history_revealer
            .set_transition_type(gtk::RevealerTransitionType::SlideRight);
        history_toggle
            .bind_property("active", &self.history_revealer, "reveal-child")
            .sync_create()
            .build();
        {
            let weak = Rc::downgrade(self);
            self.history_list.connect_row_activated(move |_, row| {
                let Some(this) = weak.upgrade() else { return };
                let at = row.index() as usize;
                let value = this.history.borrow().get(at).map(|(_, v)| v.clone());
                if let Some(value) = value {
                    this.insert(&value);
                }
            });
        }

        let body = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        body.append(&self.history_revealer);
        body.append(&column);
        self.toasts.set_child(Some(&body));
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&self.toasts));
        self.window.set_content(Some(&toolbar));
        self.show_empty_history();

        self.entry_signals();
        let weak = Rc::downgrade(self);
        self.converter.connect_changed(move || {
            if let Some(this) = weak.upgrade() {
                this.preview();
                this.entry.grab_focus_without_selecting();
            }
        });
        self.actions(&history_toggle);
        self.entry.grab_focus();
    }

    /// A key. `action` is text to insert, or the name of what it does.
    fn key(self: &Rc<Self>, label: &str, action: &str) -> gtk::Button {
        let button = gtk::Button::with_label(label);
        button.set_focus_on_click(false);
        let (weak, action) = (Rc::downgrade(self), action.to_string());
        button.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            match action.as_str() {
                "clear" => this.clear(),
                "back" => this.backspace(),
                "equals" => this.calculate(),
                text => this.insert(text),
            }
            this.entry.grab_focus_without_selecting();
        });
        button
    }

    fn entry_signals(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        self.entry.connect_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.preview();
            }
        });
        let weak = Rc::downgrade(self);
        self.entry.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.calculate();
            }
        });
    }

    fn actions(self: &Rc<Self>, history_toggle: &gtk::ToggleButton) {
        let add = |name: &str, run: Run| {
            let action = gio::SimpleAction::new(name, None);
            let weak = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(this) = weak.upgrade() {
                    run(&this);
                }
            });
            self.window.add_action(&action);
        };
        {
            let toggle = history_toggle.clone();
            add(
                "history",
                Box::new(move |_| toggle.set_active(!toggle.is_active())),
            );
        }
        add("clear", Box::new(|t| t.clear()));
        add("copy-result", Box::new(|t| t.copy_result()));
        add("clear-history", Box::new(|t| t.clear_history()));
        add(
            "about",
            Box::new(|t| {
                nodalix_ui::about(
                    &t.window,
                    ICON,
                    tr("Calculator"),
                    tr("A calculator for Nodalix."),
                    env!("CARGO_PKG_VERSION"),
                );
            }),
        );

        let scientific = gio::SimpleAction::new_stateful("scientific", None, &false.to_variant());
        let revealer = self.scientific_revealer.clone();
        scientific.connect_activate(move |action, _| {
            let on = !action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            action.set_state(&on.to_variant());
            revealer.set_reveal_child(on);
        });
        self.window.add_action(&scientific);

        let converter = gio::SimpleAction::new_stateful("converter", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        converter.connect_activate(move |action, _| {
            let on = !action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            action.set_state(&on.to_variant());
            if let Some(this) = weak.upgrade() {
                this.converter.show(on);
                this.preview();
                this.entry.grab_focus_without_selecting();
            }
        });
        self.window.add_action(&converter);

        let radians = gio::SimpleAction::new_stateful("radians", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        radians.connect_activate(move |action, _| {
            let on = !action
                .state()
                .and_then(|s| s.get::<bool>())
                .unwrap_or(false);
            action.set_state(&on.to_variant());
            if let Some(this) = weak.upgrade() {
                this.angle
                    .set(if on { Angle::Radians } else { Angle::Degrees });
                this.preview();
            }
        });
        self.window.add_action(&radians);
    }

    // ----- the expression ------------------------------------------------------------------

    fn insert(&self, text: &str) {
        let mut position = self.entry.position();
        self.entry.insert_text(text, &mut position);
        self.entry.set_position(position);
    }

    fn clear(&self) {
        self.entry.set_text("");
        self.result.set_text("");
        self.result.remove_css_class("error");
    }

    fn backspace(&self) {
        let position = self.entry.position();
        if position > 0 {
            self.entry.delete_text(position - 1, position);
        }
    }

    fn text(&self) -> String {
        self.entry.text().to_string()
    }

    fn eval(&self, text: &str) -> Result<f64, Error> {
        evaluate(text, self.angle.get(), self.ans.get())
    }

    /// The answer so far, shown under the expression while it is being typed.
    fn preview(&self) {
        let text = self.text();
        self.result.remove_css_class("error");
        if text.trim().is_empty() {
            self.result.set_text("");
            return;
        }
        match self.eval(&text) {
            Ok(value) => {
                let converted = self.converter.convert(value);
                let shown = format_number(converted.unwrap_or(value), self.comma);
                // What is typed already is the answer: say nothing. A conversion always says it.
                let said = converted.is_none() && shown == text.trim();
                self.result.set_text(if said { "" } else { &shown });
            }
            // An unfinished expression is not worth an error yet.
            Err(Error::Syntax) => self.result.set_text(""),
            Err(error) => {
                self.result.set_text(error_text(error));
                self.result.add_css_class("error");
            }
        }
    }

    fn calculate(&self) {
        let text = self.text();
        if text.trim().is_empty() {
            return;
        }
        match self.eval(&text) {
            Ok(value) => {
                let shown = format_number(value, self.comma);
                self.ans.set(value);
                self.remember(&text, &shown);
                self.entry.set_text(&shown);
                self.entry.set_position(-1);
                if self.converter.on() {
                    self.preview();
                } else {
                    self.result.set_text("");
                }
            }
            Err(error) => {
                self.result.set_text(error_text(error));
                self.result.add_css_class("error");
            }
        }
    }

    fn copy_result(&self) {
        let shown = self.result.text();
        let text = if shown.is_empty() || self.result.has_css_class("error") {
            self.text()
        } else {
            shown.to_string()
        };
        if !text.is_empty() {
            self.window.clipboard().set_text(&text);
            self.toasts.add_toast(ndl::Toast::new(tr("Copied")));
        }
    }

    // ----- history -------------------------------------------------------------------------

    fn remember(&self, expression: &str, shown: &str) {
        {
            let mut history = self.history.borrow_mut();
            history.insert(0, (expression.trim().to_string(), shown.to_string()));
            history.truncate(HISTORY);
        }
        self.rebuild_history();
    }

    fn clear_history(&self) {
        self.history.borrow_mut().clear();
        self.rebuild_history();
    }

    fn show_empty_history(&self) {
        let label = gtk::Label::new(Some(tr("No calculations yet")));
        label.add_css_class("dim-label");
        label.set_margin_top(24);
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&label));
        self.history_list.append(&row);
    }

    fn rebuild_history(&self) {
        while let Some(row) = self.history_list.first_child() {
            self.history_list.remove(&row);
        }
        let history = self.history.borrow();
        if history.is_empty() {
            drop(history);
            self.show_empty_history();
            return;
        }
        for (expression, value) in history.iter() {
            let line = gtk::Box::new(gtk::Orientation::Vertical, 0);
            let top = gtk::Label::new(Some(expression));
            top.add_css_class("expression");
            top.set_xalign(1.0);
            top.set_ellipsize(gtk::pango::EllipsizeMode::Start);
            let bottom = gtk::Label::new(Some(value));
            bottom.add_css_class("value");
            bottom.set_xalign(1.0);
            line.append(&top);
            line.append(&bottom);
            self.history_list.append(&line);
        }
    }
}

fn error_text(error: Error) -> &'static str {
    match error {
        Error::Syntax => tr("Not a valid expression"),
        Error::DivisionByZero => tr("Cannot divide by zero"),
        Error::Domain => tr("Not defined for this value"),
        Error::Overflow => tr("The result is too large"),
        Error::TooLong => tr("The expression is too long"),
        Error::TooDeep => tr("Too many nested parentheses"),
    }
}
