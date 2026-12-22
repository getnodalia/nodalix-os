// SPDX-License-Identifier: GPL-3.0-or-later
//! One tab: its button in the strip, and one terminal or several that split its space.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use ndl::gtk::{self, pango, prelude::*};
use nodalia_gtk as ndl;
use terminal_core::panes::{neighbour, Direction, Rect};

use crate::i18n::tr;
use crate::pane::Pane;

pub struct Tab {
    /// What the stack shows: a pane, or the split that holds them.
    pub page: gtk::Box,
    /// The tab in the strip.
    pub chip: gtk::Box,
    pub close: gtk::Button,
    label: gtk::Label,
    fixed_title: Option<String>,
    panes: RefCell<Vec<Rc<Pane>>>,
    /// The pane that has, or last had, the keyboard.
    active: RefCell<Rc<Pane>>,
    /// Only the active pane is shown.
    zoomed: Cell<bool>,
}

impl Tab {
    pub fn new(first: Rc<Pane>, fixed_title: Option<String>) -> Rc<Self> {
        let page = gtk::Box::new(gtk::Orientation::Vertical, 0);
        page.append(&first.page);

        let label = gtk::Label::new(None);
        label.set_ellipsize(pango::EllipsizeMode::End);
        label.set_max_width_chars(24);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.add_css_class("circular");
        close.set_tooltip_text(Some(tr("Close tab")));
        close.set_valign(gtk::Align::Center);
        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        chip.add_css_class("terminal-tab");
        chip.append(&label);
        chip.append(&close);

        let tab = Rc::new(Self {
            page,
            chip,
            close,
            label,
            fixed_title,
            panes: RefCell::new(vec![first.clone()]),
            active: RefCell::new(first),
            zoomed: Cell::new(false),
        });
        tab.refresh_title();
        tab
    }

    pub fn panes(&self) -> Vec<Rc<Pane>> {
        self.panes.borrow().clone()
    }

    pub fn active(&self) -> Rc<Pane> {
        self.active.borrow().clone()
    }

    pub fn set_active(&self, pane: &Rc<Pane>) {
        *self.active.borrow_mut() = pane.clone();
        // With the space split, the panes without the keyboard are dimmed.
        for other in self.panes.borrow().iter() {
            if Rc::ptr_eq(other, pane) {
                other.page.remove_css_class("unfocused");
            } else {
                other.page.add_css_class("unfocused");
            }
        }
        self.refresh_title();
    }

    /// The title given on the command line, else the active pane's.
    pub fn title(&self) -> String {
        match &self.fixed_title {
            Some(title) => title.clone(),
            None => self.active().title(),
        }
    }

    pub fn refresh_title(&self) {
        let title = self.title();
        self.label.set_text(&title);
        self.chip.set_tooltip_text(Some(&title));
    }

    pub fn is_busy(&self) -> bool {
        self.panes.borrow().iter().any(|p| p.is_busy())
    }

    /// Puts `new` next to the active pane, to its right or below it, and gives it the keyboard.
    pub fn split(&self, new: Rc<Pane>, orientation: gtk::Orientation) {
        self.unzoom();
        let old = self.active();
        let half = match orientation {
            gtk::Orientation::Horizontal => old.page.width() / 2,
            _ => old.page.height() / 2,
        };
        let paned = gtk::Paned::new(orientation);
        paned.add_css_class("terminal-split");
        paned.set_hexpand(true);
        paned.set_vexpand(true);
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);
        replace(old.page.upcast_ref(), paned.upcast_ref());
        paned.set_start_child(Some(&old.page));
        paned.set_end_child(Some(&new.page));
        if half > 0 {
            paned.set_position(half);
        }
        self.panes.borrow_mut().push(new.clone());
        self.set_active(&new);
        new.terminal.grab_focus();
    }

    /// Takes a pane out and gives its space to its neighbour. Returns false, and does nothing,
    /// when it is the only one: the tab has to go instead.
    pub fn remove(&self, pane: &Rc<Pane>) -> bool {
        if self.panes.borrow().len() < 2 {
            return false;
        }
        self.unzoom();
        let Some(paned) = pane.page.parent().and_downcast::<gtk::Paned>() else {
            return false;
        };
        let was_first = paned.start_child().as_ref() == Some(pane.page.upcast_ref());
        let sibling = if was_first {
            paned.end_child()
        } else {
            paned.start_child()
        };
        let Some(sibling) = sibling else { return false };
        // GTK warns when a split loses the widget that has the keyboard: let go of it first.
        if pane.terminal.has_focus() {
            if let Some(root) = self.page.root() {
                root.set_focus(gtk::Widget::NONE);
            }
        }
        paned.set_start_child(gtk::Widget::NONE);
        paned.set_end_child(gtk::Widget::NONE);
        replace(paned.upcast_ref(), &sibling);
        pane.dispose();
        self.panes.borrow_mut().retain(|p| !Rc::ptr_eq(p, pane));
        if Rc::ptr_eq(&self.active(), pane) {
            let next = self
                .panes
                .borrow()
                .iter()
                .find(|p| {
                    p.page.is_ancestor(&sibling) || p.page.upcast_ref::<gtk::Widget>() == &sibling
                })
                .cloned();
            if let Some(next) = next {
                self.set_active(&next);
                next.terminal.grab_focus();
            }
        }
        true
    }

    pub fn move_focus(&self, direction: Direction) {
        self.unzoom();
        let panes = self.panes();
        let rects: Vec<Rect> = panes
            .iter()
            .map(|p| {
                p.page
                    .compute_bounds(&self.page)
                    .map(|b| Rect {
                        x: f64::from(b.x()),
                        y: f64::from(b.y()),
                        w: f64::from(b.width()),
                        h: f64::from(b.height()),
                    })
                    .unwrap_or(Rect {
                        x: 0.0,
                        y: 0.0,
                        w: 0.0,
                        h: 0.0,
                    })
            })
            .collect();
        let active = self.active();
        let Some(from) = panes.iter().position(|p| Rc::ptr_eq(p, &active)) else {
            return;
        };
        if let Some(to) = neighbour(&rects, from, direction) {
            self.set_active(&panes[to]);
            panes[to].terminal.grab_focus();
        }
    }

    /// Gives the whole tab to the active pane, or brings the others back.
    pub fn toggle_zoom(&self) {
        if self.zoomed.get() {
            self.unzoom();
            return;
        }
        if self.panes.borrow().len() < 2 {
            return;
        }
        let mut child: gtk::Widget = self.active().page.clone().upcast();
        while let Some(paned) = child.parent().and_downcast::<gtk::Paned>() {
            for side in [paned.start_child(), paned.end_child()]
                .into_iter()
                .flatten()
            {
                side.set_visible(side == child);
            }
            child = paned.upcast();
        }
        self.zoomed.set(true);
    }

    fn unzoom(&self) {
        if !self.zoomed.replace(false) {
            return;
        }
        for pane in self.panes.borrow().iter() {
            let mut child: gtk::Widget = pane.page.clone().upcast();
            while let Some(paned) = child.parent().and_downcast::<gtk::Paned>() {
                child.set_visible(true);
                child = paned.upcast();
            }
        }
    }
}

/// Puts `new` where `old` is, in the tab's box or in one side of a split.
fn replace(old: &gtk::Widget, new: &gtk::Widget) {
    let Some(parent) = old.parent() else { return };
    if let Some(paned) = parent.downcast_ref::<gtk::Paned>() {
        if paned.start_child().as_ref() == Some(old) {
            paned.set_start_child(Some(new));
        } else {
            paned.set_end_child(Some(new));
        }
    } else if let Some(holder) = parent.downcast_ref::<gtk::Box>() {
        holder.remove(old);
        holder.append(new);
    }
}
