//! A Terminal window: the strip of tabs in the header, the terminals, search and the menus.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use terminal_core::panes::Direction;
use terminal_core::{shell, zoom_step, Settings};
use vte4::TerminalExt;

use crate::colors::{Palette, Swatches};
use crate::i18n::tr;
use crate::pane::{self, Pane, Start};
use crate::prefs;
use crate::tab::Tab;

/// The command palette's list: `(name, action)`.
pub const COMMANDS: &[(&str, &str)] = &[
    ("New tab", "win.new-tab"),
    ("New window", "app.new-window"),
    ("Split right", "win.split-right"),
    ("Split down", "win.split-down"),
    ("Enlarge split", "win.zoom-pane"),
    ("Close split or tab", "win.close-pane"),
    ("Fullscreen", "win.fullscreen"),
    ("Copy", "win.copy"),
    ("Paste", "win.paste"),
    ("Select all", "win.select-all"),
    ("Find", "win.find"),
    ("Next match", "win.find-next"),
    ("Previous match", "win.find-previous"),
    ("Zoom in", "win.zoom-in"),
    ("Zoom out", "win.zoom-out"),
    ("Reset zoom", "win.zoom-reset"),
    ("Next tab", "win.next-tab"),
    ("Previous tab", "win.previous-tab"),
    ("Preferences", "win.preferences"),
    ("Keyboard shortcuts", "win.shortcuts"),
    ("About", "win.about"),
];

pub struct TermWindow {
    pub window: ndl::ApplicationWindow,
    stack: gtk::Stack,
    strip: gtk::Box,
    tabs: RefCell<Vec<Rc<Tab>>>,
    settings: Rc<RefCell<Settings>>,
    scale: Cell<f64>,
    swatches: Swatches,
    search_bar: gtk::SearchBar,
    search_entry: gtk::SearchEntry,
    /// The link under the last right click, for the menu's "Open link".
    context_link: RefCell<Option<String>>,
    /// Set once the user has confirmed closing, so the close request goes through.
    closing: Cell<bool>,
}

impl TermWindow {
    pub fn new(app: &gtk::Application, settings: Rc<RefCell<Settings>>, first: &Start) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Terminal")));
        window.set_default_size(900, 560);
        window.set_size_request(360, 200);
        window.set_icon_name(Some(crate::ICON));

        let stack = gtk::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.add_css_class("terminal-tabs");
        strip.set_halign(gtk::Align::Start);
        let swatches = Swatches::new();

        let search_entry = gtk::SearchEntry::new();
        search_entry.set_placeholder_text(Some(tr("Find in the terminal")));
        search_entry.set_hexpand(true);
        let search_bar = gtk::SearchBar::new();
        search_bar.add_css_class("terminal-search");

        let this = Rc::new(Self {
            window,
            stack,
            strip,
            tabs: RefCell::new(Vec::new()),
            settings,
            scale: Cell::new(1.0),
            swatches,
            search_bar,
            search_entry,
            context_link: RefCell::new(None),
            closing: Cell::new(false),
        });
        this.build(first);
        this
    }

    fn weak(self: &Rc<Self>) -> Weak<Self> {
        Rc::downgrade(self)
    }

    fn build(self: &Rc<Self>, first: &Start) {
        let header = ndl::HeaderBar::new();
        let add = gtk::Button::from_icon_name("list-add-symbolic");
        add.set_tooltip_text(Some(tr("New tab")));
        add.set_action_name(Some("win.new-tab"));
        header.pack_start(&add);

        let scroller = gtk::ScrolledWindow::new();
        scroller.set_policy(gtk::PolicyType::External, gtk::PolicyType::Never);
        scroller.set_hexpand(true);
        scroller.set_child(Some(&self.strip));
        // Scrolling over the strip moves it sideways.
        let wheel = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        {
            let scroller = scroller.clone();
            wheel.connect_scroll(move |_, _, dy| {
                let adjustment = scroller.hadjustment();
                adjustment.set_value(adjustment.value() + dy * 60.0);
                glib::Propagation::Stop
            });
        }
        scroller.add_controller(wheel);
        header.set_title_widget(Some(&scroller));

        let menu_button = gtk::MenuButton::new();
        menu_button.set_icon_name("open-menu-symbolic");
        let popover = gtk::PopoverMenu::from_model(Some(&self.main_menu()));
        ndl::menu_rows(&popover);
        menu_button.set_popover(Some(&popover));
        header.pack_end(&menu_button);

        // Search.
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        let previous = gtk::Button::from_icon_name("go-up-symbolic");
        previous.set_tooltip_text(Some(tr("Previous match")));
        previous.set_action_name(Some("win.find-previous"));
        let next = gtk::Button::from_icon_name("go-down-symbolic");
        next.set_tooltip_text(Some(tr("Next match")));
        next.set_action_name(Some("win.find-next"));
        row.append(&self.search_entry);
        row.append(&previous);
        row.append(&next);
        self.search_bar.set_child(Some(&row));
        self.search_bar.connect_entry(&self.search_entry);
        {
            let weak = self.weak();
            self.search_entry.connect_search_changed(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.update_search();
                }
            });
            let weak = self.weak();
            self.search_entry.connect_activate(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.find(true);
                }
            });
            let weak = self.weak();
            self.search_entry.connect_stop_search(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.search_bar.set_search_mode(false);
                    this.focus_terminal();
                }
            });
        }

        let content = gtk::Box::new(gtk::Orientation::Vertical, 0);
        content.append(&self.search_bar);
        content.append(&self.stack);
        // The colour labels sit over the terminals, not under them: they are never seen, and as
        // one more row of the box their lines of text took a band at the bottom of the window.
        let overlay = gtk::Overlay::new();
        overlay.set_child(Some(&content));
        let swatches = self.swatches.widget();
        swatches.set_halign(gtk::Align::Start);
        swatches.set_valign(gtk::Align::Start);
        overlay.add_overlay(swatches);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&overlay));
        self.window.set_content(Some(&toolbar));

        self.actions();

        // A new theme means new colours.
        let weak = self.weak();
        ndl::StyleManager::default().connect_dark_notify(move |_| {
            // The sheets are replaced after the signal; read the colours once they are in.
            let weak = weak.clone();
            glib::idle_add_local_once(move || {
                if let Some(this) = weak.upgrade() {
                    this.recolor();
                }
            });
        });

        let weak = self.weak();
        self.window.connect_close_request(move |_| {
            let Some(this) = weak.upgrade() else {
                return glib::Propagation::Proceed;
            };
            if this.closing.get() || !this.tabs.borrow().iter().any(|t| t.is_busy()) {
                return glib::Propagation::Proceed;
            }
            this.confirm(
                tr("Close this window?"),
                tr("A program is still running in a tab. Closing ends it."),
                {
                    let weak = weak.clone();
                    move || {
                        if let Some(this) = weak.upgrade() {
                            this.closing.set(true);
                            this.window.close();
                        }
                    }
                },
            );
            glib::Propagation::Stop
        });

        self.add_tab(first);
    }

    fn main_menu(&self) -> gio::Menu {
        let menu = gio::Menu::new();
        let tabs = gio::Menu::new();
        tabs.append_item(&ndl::menu_item(
            tr("New tab"),
            "win.new-tab",
            "list-add-symbolic",
        ));
        tabs.append_item(&ndl::menu_item(
            tr("New window"),
            "app.new-window",
            "window-new-symbolic",
        ));
        menu.append_section(None, &tabs);
        let split = gio::Menu::new();
        split.append_item(&ndl::menu_item(
            tr("Split right"),
            "win.split-right",
            "view-dual-symbolic",
        ));
        split.append_item(&ndl::menu_item(
            tr("Split down"),
            "win.split-down",
            "view-paged-symbolic",
        ));
        split.append_item(&ndl::menu_item(
            tr("Fullscreen"),
            "win.fullscreen",
            "view-fullscreen-symbolic",
        ));
        menu.append_section(None, &split);
        let edit = gio::Menu::new();
        edit.append_item(&ndl::menu_item(
            tr("Find"),
            "win.find",
            "edit-find-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Zoom in"),
            "win.zoom-in",
            "zoom-in-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Zoom out"),
            "win.zoom-out",
            "zoom-out-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Reset zoom"),
            "win.zoom-reset",
            "zoom-original-symbolic",
        ));
        menu.append_section(None, &edit);
        let app = gio::Menu::new();
        app.append_item(&ndl::menu_item(
            tr("Command palette"),
            "win.palette",
            "system-search-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("Preferences"),
            "win.preferences",
            "preferences-system-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("Keyboard shortcuts"),
            "win.shortcuts",
            "input-keyboard-symbolic",
        ));
        app.append_item(&ndl::menu_item(
            tr("About"),
            "win.about",
            "help-about-symbolic",
        ));
        menu.append_section(None, &app);
        menu
    }

    fn action(self: &Rc<Self>, name: &str, run: impl Fn(&Rc<Self>) + 'static) {
        let action = gio::SimpleAction::new(name, None);
        let weak = self.weak();
        action.connect_activate(move |_, _| {
            if let Some(this) = weak.upgrade() {
                run(&this);
            }
        });
        self.window.add_action(&action);
    }

    fn actions(self: &Rc<Self>) {
        self.action("palette", |t| {
            nodalix_ui::palette(&t.window, tr, t.commands());
        });
        self.action("new-tab", |t| t.new_tab());
        self.action("close-tab", |t| t.close_current());
        self.action("close-pane", |t| t.close_pane());
        self.action("split-right", |t| t.split(gtk::Orientation::Horizontal));
        self.action("split-down", |t| t.split(gtk::Orientation::Vertical));
        for (name, direction) in [
            ("focus-left", Direction::Left),
            ("focus-right", Direction::Right),
            ("focus-up", Direction::Up),
            ("focus-down", Direction::Down),
        ] {
            self.action(name, move |t| {
                if let Some(tab) = t.current() {
                    tab.move_focus(direction);
                }
            });
        }
        self.action("zoom-pane", |t| {
            if let Some(tab) = t.current() {
                tab.toggle_zoom();
                tab.active().terminal.grab_focus();
            }
        });
        self.action("fullscreen", |t| {
            t.window.set_fullscreened(!t.window.is_fullscreen());
        });
        self.action("copy", |t| {
            if let Some(pane) = t.current_pane() {
                pane.copy();
            }
        });
        self.action("paste", |t| {
            if let Some(pane) = t.current_pane() {
                pane.paste();
            }
        });
        self.action("select-all", |t| {
            if let Some(pane) = t.current_pane() {
                pane.terminal.select_all();
            }
        });
        self.action("find", |t| {
            t.search_bar.set_search_mode(true);
            t.search_entry.grab_focus();
        });
        self.action("find-next", |t| t.find(true));
        self.action("find-previous", |t| t.find(false));
        self.action("zoom-in", |t| t.zoom(1));
        self.action("zoom-out", |t| t.zoom(-1));
        self.action("zoom-reset", |t| t.set_zoom(1.0));
        self.action("next-tab", |t| t.step_tab(1));
        self.action("previous-tab", |t| t.step_tab(-1));
        for n in 1..=9usize {
            self.action(&format!("tab-{n}"), move |t| {
                let tab = t.tabs.borrow().get(n - 1).cloned();
                if let Some(tab) = tab {
                    t.select(&tab);
                }
            });
        }
        self.action("open-link", |t| {
            if let Some(url) = t.context_link.borrow().as_deref() {
                pane::open_link(url);
            }
        });
        self.action("copy-link", |t| {
            if let Some(url) = t.context_link.borrow().as_deref() {
                t.window.clipboard().set_text(url);
            }
        });
        self.action("preferences", |t| {
            prefs::show(&t.window, t.settings.clone(), {
                let weak = Rc::downgrade(t);
                move || {
                    if let Some(t) = weak.upgrade() {
                        t.settings_changed();
                    }
                }
            });
        });
        self.action("shortcuts", |t| prefs::shortcuts(&t.window));
        self.action("about", |t| prefs::about(&t.window));
    }

    /// What the command palette offers, with the open tabs to jump to.
    fn commands(&self) -> Vec<nodalix_ui::Command> {
        let mut commands: Vec<_> = COMMANDS
            .iter()
            .map(|(label, action)| nodalix_ui::Command::new(tr(label), *action))
            .collect();
        for (at, tab) in self.tabs.borrow().iter().take(9).enumerate() {
            commands.push(nodalix_ui::Command::new(
                format!("{}: {}", tr("Go to tab"), tab.title()),
                format!("win.tab-{}", at + 1),
            ));
        }
        commands
    }

    // ----- tabs ----------------------------------------------------------------------------

    pub fn current(&self) -> Option<Rc<Tab>> {
        let visible = self.stack.visible_child()?;
        self.tabs
            .borrow()
            .iter()
            .find(|t| t.page.upcast_ref::<gtk::Widget>() == &visible)
            .cloned()
    }

    fn current_pane(&self) -> Option<Rc<Pane>> {
        self.current().map(|t| t.active())
    }

    fn panes(&self) -> Vec<Rc<Pane>> {
        self.tabs.borrow().iter().flat_map(|t| t.panes()).collect()
    }

    pub fn new_tab(self: &Rc<Self>) {
        let dir = self.current_pane().and_then(|p| p.current_dir());
        self.add_tab(&default_start(dir.as_deref()));
    }

    fn new_pane(&self, start: &Start) -> Rc<Pane> {
        Pane::new(
            start,
            &self.settings.borrow(),
            &self.swatches.read(),
            self.scale.get(),
        )
    }

    pub fn add_tab(self: &Rc<Self>, start: &Start) {
        let pane = self.new_pane(start);
        let tab = Tab::new(pane.clone(), start.title.clone());
        self.stack.add_child(&tab.page);
        self.strip.append(&tab.chip);

        // Clicking a tab shows it; a middle click closes it.
        let click = gtk::GestureClick::new();
        click.set_button(0);
        {
            let (weak, tab) = (self.weak(), Rc::downgrade(&tab));
            click.connect_pressed(move |gesture, _, _, _| {
                let (Some(this), Some(tab)) = (weak.upgrade(), tab.upgrade()) else {
                    return;
                };
                match gesture.current_button() {
                    gdk::BUTTON_PRIMARY => this.select(&tab),
                    gdk::BUTTON_MIDDLE => this.request_close(&tab),
                    _ => {}
                }
            });
        }
        tab.chip.add_controller(click);
        {
            let (weak, tab_weak) = (self.weak(), Rc::downgrade(&tab));
            tab.close.connect_clicked(move |_| {
                if let (Some(this), Some(tab)) = (weak.upgrade(), tab_weak.upgrade()) {
                    this.request_close(&tab);
                }
            });
        }
        self.wire_pane(&tab, &pane);

        self.tabs.borrow_mut().push(tab.clone());
        self.select(&tab);
    }

    fn wire_pane(self: &Rc<Self>, tab: &Rc<Tab>, pane: &Rc<Pane>) {
        let refs = || (self.weak(), Rc::downgrade(tab), Rc::downgrade(pane));
        let (weak, tab_weak, pane_weak) = refs();
        pane.connect_exit(move || {
            if let (Some(this), Some(tab), Some(pane)) =
                (weak.upgrade(), tab_weak.upgrade(), pane_weak.upgrade())
            {
                this.drop_pane(&tab, &pane);
            }
        });
        let (weak, tab_weak, _) = refs();
        pane.connect_title(move || {
            if let (Some(this), Some(tab)) = (weak.upgrade(), tab_weak.upgrade()) {
                tab.refresh_title();
                if this.is_current(&tab) {
                    this.window.set_title(Some(&tab.title()));
                }
            }
        });
        let (weak, tab_weak, pane_weak) = refs();
        pane.connect_focus(move || {
            if let (Some(this), Some(tab), Some(pane)) =
                (weak.upgrade(), tab_weak.upgrade(), pane_weak.upgrade())
            {
                tab.set_active(&pane);
                if this.is_current(&tab) {
                    this.window.set_title(Some(&tab.title()));
                    this.update_search();
                }
            }
        });
        self.context_menu(pane);
    }

    fn split(self: &Rc<Self>, orientation: gtk::Orientation) {
        let Some(tab) = self.current() else { return };
        let dir = tab.active().current_dir();
        let pane = self.new_pane(&default_start(dir.as_deref()));
        self.wire_pane(&tab, &pane);
        tab.split(pane, orientation);
    }

    fn context_menu(self: &Rc<Self>, pane: &Rc<Pane>) {
        let menu = gio::Menu::new();
        let link = gio::Menu::new();
        link.append_item(&ndl::menu_item(
            tr("Open link"),
            "win.open-link",
            "external-link-symbolic",
        ));
        link.append_item(&ndl::menu_item(
            tr("Copy link"),
            "win.copy-link",
            "edit-copy-symbolic",
        ));
        let edit = gio::Menu::new();
        edit.append_item(&ndl::menu_item(
            tr("Copy"),
            "win.copy",
            "edit-copy-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Paste"),
            "win.paste",
            "edit-paste-symbolic",
        ));
        edit.append_item(&ndl::menu_item(
            tr("Select all"),
            "win.select-all",
            "edit-select-all-symbolic",
        ));
        menu.append_section(None, &edit);
        let split = gio::Menu::new();
        split.append_item(&ndl::menu_item(
            tr("Split right"),
            "win.split-right",
            "view-dual-symbolic",
        ));
        split.append_item(&ndl::menu_item(
            tr("Split down"),
            "win.split-down",
            "view-paged-symbolic",
        ));
        menu.append_section(None, &split);
        let tabs = gio::Menu::new();
        tabs.append_item(&ndl::menu_item(
            tr("New tab"),
            "win.new-tab",
            "list-add-symbolic",
        ));
        tabs.append_item(&ndl::menu_item(
            tr("Close tab"),
            "win.close-tab",
            "window-close-symbolic",
        ));
        menu.append_section(None, &tabs);

        let with_link = gio::Menu::new();
        with_link.append_section(None, &link);
        with_link.append_section(None, &menu);

        let popover = gtk::PopoverMenu::from_model(Some(&menu));
        let popover_link = gtk::PopoverMenu::from_model(Some(&with_link));
        for p in [&popover, &popover_link] {
            ndl::menu_rows(p);
            p.set_has_arrow(false);
            p.set_halign(gtk::Align::Start);
            pane.add_menu(p);
        }
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        click.set_propagation_phase(gtk::PropagationPhase::Capture);
        let (weak, terminal) = (self.weak(), pane.terminal.clone());
        click.connect_pressed(move |gesture, _, x, y| {
            let Some(this) = weak.upgrade() else { return };
            gesture.set_state(gtk::EventSequenceState::Claimed);
            // The menu acts on the pane under the pointer.
            terminal.grab_focus();
            let link = pane::link_at(&terminal, x, y);
            let popover = if link.is_some() {
                &popover_link
            } else {
                &popover
            };
            *this.context_link.borrow_mut() = link;
            popover.set_pointing_to(Some(&gdk::Rectangle::new(x as i32, y as i32, 1, 1)));
            popover.popup();
        });
        pane.terminal.add_controller(click);
    }

    fn is_current(&self, tab: &Rc<Tab>) -> bool {
        self.current().is_some_and(|c| Rc::ptr_eq(&c, tab))
    }

    pub fn select(&self, tab: &Rc<Tab>) {
        self.stack.set_visible_child(&tab.page);
        for t in self.tabs.borrow().iter() {
            if Rc::ptr_eq(t, tab) {
                t.chip.add_css_class("active");
            } else {
                t.chip.remove_css_class("active");
            }
        }
        self.window.set_title(Some(&tab.title()));
        tab.active().terminal.grab_focus();
        self.update_search();
    }

    fn step_tab(&self, by: isize) {
        let tabs = self.tabs.borrow().clone();
        let Some(current) = self.current() else {
            return;
        };
        let Some(at) = tabs.iter().position(|t| Rc::ptr_eq(t, &current)) else {
            return;
        };
        let len = tabs.len() as isize;
        let next = (at as isize + by).rem_euclid(len) as usize;
        self.select(&tabs[next]);
    }

    fn close_current(self: &Rc<Self>) {
        if let Some(tab) = self.current() {
            self.request_close(&tab);
        }
    }

    /// Closes the active pane of a split tab, or the tab when it has only one.
    fn close_pane(self: &Rc<Self>) {
        let Some(tab) = self.current() else { return };
        if tab.panes().len() < 2 {
            self.request_close(&tab);
            return;
        }
        let pane = tab.active();
        if !pane.is_busy() {
            self.drop_pane(&tab, &pane);
            return;
        }
        let weak = self.weak();
        self.confirm(
            tr("Close this split?"),
            tr("A program is still running in it. Closing ends it."),
            move || {
                if let Some(this) = weak.upgrade() {
                    this.drop_pane(&tab, &pane);
                }
            },
        );
    }

    /// Takes a pane out; the tab goes with its last pane.
    fn drop_pane(self: &Rc<Self>, tab: &Rc<Tab>, pane: &Rc<Pane>) {
        if !tab.remove(pane) {
            self.remove(tab);
        }
    }

    /// Closes a tab, asking first when a program is running in it.
    fn request_close(self: &Rc<Self>, tab: &Rc<Tab>) {
        if !tab.is_busy() {
            self.remove(tab);
            return;
        }
        let (weak, tab) = (self.weak(), tab.clone());
        self.confirm(
            tr("Close this tab?"),
            tr("A program is still running in it. Closing ends it."),
            move || {
                if let Some(this) = weak.upgrade() {
                    this.remove(&tab);
                }
            },
        );
    }

    /// Takes a tab out; the window goes with its last tab.
    fn remove(self: &Rc<Self>, tab: &Rc<Tab>) {
        let at = {
            let mut tabs = self.tabs.borrow_mut();
            let Some(at) = tabs.iter().position(|t| Rc::ptr_eq(t, tab)) else {
                return;
            };
            tabs.remove(at);
            at
        };
        let was_current = self.stack.visible_child().as_ref() == Some(tab.page.upcast_ref());
        self.strip.remove(&tab.chip);
        self.stack.remove(&tab.page);
        for pane in tab.panes() {
            pane.dispose();
        }
        let next = {
            let tabs = self.tabs.borrow();
            tabs.get(at.min(tabs.len().saturating_sub(1))).cloned()
        };
        match next {
            Some(next) if was_current => self.select(&next),
            Some(_) => {}
            None => {
                self.closing.set(true);
                self.window.close();
            }
        }
    }

    fn confirm(
        self: &Rc<Self>,
        heading: &'static str,
        body: &'static str,
        accept: impl Fn() + 'static,
    ) {
        let dialog = ndl::AlertDialog::new(Some(heading), Some(body));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("accept", tr("Close"));
        dialog.set_response_appearance("accept", ndl::ResponseAppearance::Destructive);
        dialog.set_close_response("cancel");
        dialog.set_default_response(Some("cancel"));
        // The alert's buttons only hold weak references to it: keep it until it is answered.
        let keep = Rc::new(RefCell::new(Some(dialog.clone())));
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            if id == "accept" {
                accept();
            }
        });
        dialog.present(Some(&self.window));
    }

    // ----- search, zoom, colours -----------------------------------------------------------

    fn update_search(&self) {
        let Some(pane) = self.current_pane() else {
            return;
        };
        let text = self.search_entry.text();
        if text.is_empty() || !self.search_bar.is_search_mode() {
            pane.terminal.search_set_regex(None, 0);
            return;
        }
        let pattern = glib::Regex::escape_string(&text);
        match vte4::Regex::for_search(&pattern, 0x0000_0008 | 0x0000_0400) {
            Ok(regex) => {
                pane.terminal.search_set_regex(Some(&regex), 0);
                pane.terminal.search_set_wrap_around(true);
                pane.terminal.search_find_previous();
            }
            Err(_) => pane.terminal.search_set_regex(None, 0),
        }
    }

    fn find(&self, forward: bool) {
        if let Some(pane) = self.current_pane() {
            if forward {
                pane.terminal.search_find_next();
            } else {
                pane.terminal.search_find_previous();
            }
        }
    }

    fn focus_terminal(&self) {
        if let Some(pane) = self.current_pane() {
            pane.terminal.grab_focus();
        }
    }

    fn zoom(&self, steps: i32) {
        self.set_zoom(zoom_step(self.scale.get(), steps));
    }

    fn set_zoom(&self, scale: f64) {
        self.scale.set(scale);
        for pane in self.panes() {
            pane.set_scale(scale);
        }
    }

    fn recolor(&self) {
        let palette: Palette = self.swatches.read();
        for pane in self.panes() {
            palette.apply(&pane.terminal);
        }
    }

    fn settings_changed(&self) {
        let settings = *self.settings.borrow();
        for pane in self.panes() {
            pane.apply_settings(&settings, self.scale.get());
        }
    }
}

/// The start of a plain shell in `dir`, or in the home folder.
pub fn default_start(dir: Option<&std::path::Path>) -> Start {
    let shell = shell::login_shell(std::env::var("SHELL").ok().as_deref());
    Start {
        dir: pane::existing_dir(dir),
        argv: vec![shell.to_string_lossy().into_owned()],
        title: None,
        explicit_command: false,
    }
}
