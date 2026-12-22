//! A dialog to edit one thing: a title, the fields, and Delete, Cancel and Save.

use std::cell::Cell;
use std::rc::Rc;

use ndl::gtk::{self, prelude::*};
use nodalia_gtk as ndl;

pub struct Form {
    pub dialog: ndl::Dialog,
    /// Where the fields go.
    pub body: gtk::Box,
    pub save: gtk::Button,
    pub delete: gtk::Button,
}

/// The words on the buttons, in the app's language.
pub struct Words<'a> {
    pub delete: &'a str,
    pub cancel: &'a str,
    pub save: &'a str,
}

pub fn form(title: &str, width: i32, words: &Words) -> Form {
    let body = gtk::Box::new(gtk::Orientation::Vertical, 10);
    body.add_css_class("nodalix-form");
    let save = gtk::Button::with_label(words.save);
    save.add_css_class("suggested-action");
    let delete = gtk::Button::with_label(words.delete);
    delete.add_css_class("destructive-action");
    delete.set_visible(false);
    let cancel = gtk::Button::with_label(words.cancel);

    let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    buttons.add_css_class("nodalix-form-buttons");
    buttons.append(&delete);
    let space = gtk::Box::new(gtk::Orientation::Horizontal, 0);
    space.set_hexpand(true);
    buttons.append(&space);
    buttons.append(&cancel);
    buttons.append(&save);

    let scroll = gtk::ScrolledWindow::new();
    scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
    scroll.set_propagate_natural_height(true);
    scroll.set_max_content_height(560);
    scroll.set_child(Some(&body));

    let header = ndl::HeaderBar::new();
    header.set_title_widget(Some(&ndl::WindowTitle::new(title, "")));
    let view = ndl::ToolbarView::new();
    view.add_top_bar(&header);
    view.add_bottom_bar(&buttons);
    view.set_content(Some(&scroll));

    let dialog = ndl::Dialog::builder()
        .title(title)
        .content_width(width)
        .child(&view)
        .build();
    let weak = dialog.downgrade();
    cancel.connect_clicked(move |_| {
        if let Some(dialog) = weak.upgrade() {
            dialog.close();
        }
    });
    Form {
        dialog,
        body,
        save,
        delete,
    }
}

impl Form {
    /// A line with a label on the left and a control on the right.
    pub fn row(
        &self,
        label: &str,
        control: &(impl IsA<gtk::Widget> + IsA<gtk::Accessible>),
    ) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        let name = gtk::Label::new(Some(label));
        name.set_xalign(0.0);
        name.set_hexpand(true);
        row.append(&name);
        control.set_valign(gtk::Align::Center);
        control.update_property(&[gtk::accessible::Property::Label(label)]);
        row.append(control);
        self.body.append(&row);
        row
    }

    pub fn entry(&self, placeholder: &str, text: &str) -> gtk::Entry {
        let entry = gtk::Entry::new();
        entry.set_placeholder_text(Some(placeholder));
        entry.set_text(text);
        entry.set_activates_default(false);
        let save = self.save.downgrade();
        entry.connect_activate(move |_| {
            if let Some(save) = save.upgrade() {
                save.emit_clicked();
            }
        });
        self.body.append(&entry);
        entry
    }

    /// A few lines of free text; returns what reads it.
    pub fn notes(&self, label: &str, text: &str) -> impl Fn() -> String {
        let view = gtk::TextView::new();
        view.set_wrap_mode(gtk::WrapMode::WordChar);
        view.set_accepts_tab(false);
        view.set_top_margin(8);
        view.set_bottom_margin(8);
        view.set_left_margin(10);
        view.set_right_margin(10);
        view.buffer().set_text(text);
        view.update_property(&[gtk::accessible::Property::Label(label)]);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_min_content_height(80);
        scroll.set_child(Some(&view));
        scroll.add_css_class("nodalix-notes");
        let heading = gtk::Label::new(Some(label));
        heading.set_xalign(0.0);
        heading.add_css_class("dim-label");
        self.body.append(&heading);
        self.body.append(&scroll);
        move || {
            let buffer = view.buffer();
            buffer
                .text(&buffer.start_iter(), &buffer.end_iter(), false)
                .to_string()
        }
    }

    /// Shows the dialog. `keep` holds what its callbacks need, and lets go of it on closing.
    pub fn present(&self, parent: &impl IsA<gtk::Widget>) {
        // The dialog's widgets only hold weak references to it in places: keep it until closed.
        let keep = Rc::new(Cell::new(Some(self.dialog.clone())));
        self.dialog.connect_closed(move |_| {
            keep.take();
        });
        self.dialog.present(Some(parent));
    }
}
