//! A window: its tabs, and in each one a folder, or two side by side, next to the places.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use archivador_core::settings::Settings;
use archivador_core::tabs;
use ndl::gtk::{self, gdk, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use crate::browser::Browser;
use crate::i18n::tr;
use crate::items::SPRING;

thread_local! {
    /// The open windows. Their widgets only hold weak references, so this is what keeps one alive
    /// until it closes.
    static OPEN: RefCell<Vec<Rc<Window>>> = const { RefCell::new(Vec::new()) };
}

struct Tab {
    /// The sidebar of the first pane, and the panes.
    page: ndl::OverlaySplitView,
    paned: gtk::Paned,
    /// One folder, or two when the view is split.
    panes: RefCell<Vec<Rc<Browser>>>,
    /// The pane that the keyboard, the menus and the sidebar act on.
    active: Cell<usize>,
    chip: gtk::Box,
    label: gtk::Label,
    close: gtk::Button,
}

impl Tab {
    fn panes(&self) -> Vec<Rc<Browser>> {
        self.panes.borrow().clone()
    }

    fn active_pane(&self) -> Option<Rc<Browser>> {
        self.panes.borrow().get(self.active.get()).cloned()
    }

    fn index_of(&self, pane: &Browser) -> Option<usize> {
        self.panes
            .borrow()
            .iter()
            .position(|p| std::ptr::eq(Rc::as_ptr(p), pane))
    }
}

/// Whether the keyboard is in a text box.
fn typing(window: &gtk::Window) -> bool {
    gtk::prelude::GtkWindowExt::focus(window)
        .is_some_and(|w| w.is::<gtk::Text>() || w.is::<gtk::TextView>())
}

/// The shortcuts of the files (Delete, Ctrl+A, Ctrl+V, Backspace…) come before the widget that
/// has the keyboard. While that is a text box, the `win.` actions are taken off the window, so the
/// keys edit the text and nothing happens to the files. `actions` gives them back afterwards.
pub fn keep_keys_for_text(
    window: &impl IsA<gtk::Window>,
    actions: impl Fn() -> Option<gio::SimpleActionGroup> + 'static,
) {
    window.upcast_ref::<gtk::Window>().connect_notify_local(
        Some("focus-widget"),
        move |window, _| {
            let actions = actions().filter(|_| !typing(window));
            window.insert_action_group("win", actions.as_ref());
        },
    );
}

pub struct Window {
    window: ndl::ApplicationWindow,
    /// The strip of tabs, shown from the second tab on, or with two panes.
    header: ndl::HeaderBar,
    strip: gtk::Box,
    stack: gtk::Stack,
    tabs: RefCell<Vec<Rc<Tab>>>,
    split_action: gio::SimpleAction,
}

impl Window {
    pub fn new(app: &gtk::Application, start: PathBuf) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Files")));
        window.set_default_size(1100, 720);
        window.set_size_request(560, 360);
        window.set_icon_name(Some("os.nodalix.Archivador"));

        let header = ndl::HeaderBar::new();
        let strip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        strip.add_css_class("archivador-tabs");
        header.set_title_widget(Some(&strip));
        let add = gtk::Button::from_icon_name("list-add-symbolic");
        add.set_tooltip_text(Some(tr("New tab")));
        add.set_action_name(Some("tabs.new"));
        header.pack_start(&add);
        header.set_visible(false);

        let stack = gtk::Stack::new();
        stack.set_hexpand(true);
        stack.set_vexpand(true);
        let view = ndl::ToolbarView::new();
        view.add_top_bar(&header);
        view.set_content(Some(&stack));
        window.set_content(Some(&view));

        let this = Rc::new(Self {
            window,
            header,
            strip,
            stack,
            tabs: RefCell::new(Vec::new()),
            split_action: gio::SimpleAction::new_stateful("split", None, &false.to_variant()),
        });
        this.build_actions();
        let weak = Rc::downgrade(&this);
        keep_keys_for_text(&this.window, move || {
            let pane = weak.upgrade()?.active_pane()?;
            Some(pane.actions().clone())
        });
        this.add_tab(start);
        OPEN.with(|open| open.borrow_mut().push(this.clone()));
        let weak = Rc::downgrade(&this);
        this.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                OPEN.with(|open| open.borrow_mut().retain(|w| !Rc::ptr_eq(w, &this)));
            }
            glib::Propagation::Proceed
        });
        this
    }

    fn build_actions(self: &Rc<Self>) {
        let group = gio::SimpleActionGroup::new();
        let add = |name: &str, run: fn(&Rc<Self>)| {
            let action = gio::SimpleAction::new(name, None);
            let this = Rc::downgrade(self);
            action.connect_activate(move |_, _| {
                if let Some(this) = this.upgrade() {
                    run(&this);
                }
            });
            group.add_action(&action);
        };
        add("new", |this| {
            if let Some(pane) = this.active_pane() {
                this.add_tab(pane.current_dir());
            }
        });
        add("next", |this| this.step(true));
        add("previous", |this| this.step(false));
        let this = Rc::downgrade(self);
        self.split_action.connect_activate(move |_, _| {
            if let Some(this) = this.upgrade() {
                this.toggle_split();
            }
        });
        group.add_action(&self.split_action);
        self.window.insert_action_group("tabs", Some(&group));
    }

    pub fn present(&self) {
        self.window.present();
    }

    /// The token of the launch that asked for this window, so the desktop gives it the focus.
    pub fn set_startup_id(&self, id: &str) {
        if !id.is_empty() {
            self.window.set_startup_id(id);
        }
    }

    /// Selects `paths` once the folder has been read.
    pub fn select_after_load(&self, paths: Vec<PathBuf>) {
        if let Some(pane) = self.active_pane() {
            pane.select_after_load(paths);
        }
    }

    /// Opens the properties of these files or folders over the window.
    pub fn show_properties(&self, paths: &[PathBuf]) {
        if let Some(pane) = self.active_pane() {
            pane.show_properties(paths);
        }
    }

    // ----- what is where -------------------------------------------------------------------

    fn tabs(&self) -> Vec<Rc<Tab>> {
        self.tabs.borrow().clone()
    }

    fn panes(&self) -> Vec<Rc<Browser>> {
        self.tabs().iter().flat_map(|t| t.panes()).collect()
    }

    fn current(&self) -> Option<Rc<Tab>> {
        let visible = self.stack.visible_child()?;
        self.tabs()
            .into_iter()
            .find(|t| t.page.upcast_ref::<gtk::Widget>() == &visible)
    }

    fn active_pane(&self) -> Option<Rc<Browser>> {
        self.current()?.active_pane()
    }

    /// The tab a pane is in, and where in it.
    fn find(&self, pane: &Browser) -> Option<(Rc<Tab>, usize)> {
        self.tabs()
            .into_iter()
            .find_map(|t| t.index_of(pane).map(|i| (t, i)))
    }

    fn is_current(&self, tab: &Rc<Tab>) -> bool {
        self.current().is_some_and(|c| Rc::ptr_eq(&c, tab))
    }

    /// The pane that the sidebar beside `pane` acts on: the active one of the same tab.
    pub fn target(&self, pane: &Browser) -> Option<Rc<Browser>> {
        self.find(pane)?.0.active_pane()
    }

    // ----- what the panes report -----------------------------------------------------------

    /// The pointer or the keyboard went into `pane`.
    pub fn activate(&self, pane: &Browser) {
        let Some((tab, index)) = self.find(pane) else {
            return;
        };
        if tab.active.replace(index) != index && self.is_current(&tab) {
            self.show_active(&tab);
        }
    }

    /// `pane` shows another folder, or what is in it changed.
    pub fn changed(&self, pane: &Browser) {
        let Some((tab, index)) = self.find(pane) else {
            return;
        };
        if tab.active.get() == index {
            self.show_names(&tab);
        }
    }

    /// Favourites, drives, servers or accounts changed: every sidebar lists them again.
    pub fn places_changed(&self) {
        for pane in self.panes() {
            pane.rebuild_sidebar();
            pane.sync_sidebar();
        }
    }

    /// A place is going away (a drive or an account): no pane stays in it.
    pub fn leave(&self, place: &Path) {
        for pane in self.panes() {
            if pane.current_dir().starts_with(place) {
                pane.navigate(crate::home());
            }
        }
    }

    /// A preference that holds for the whole app.
    pub fn share_settings(&self, apply: impl Fn(&mut Settings)) {
        for pane in self.panes() {
            pane.adopt(&apply);
        }
    }

    // ----- tabs and split view -------------------------------------------------------------

    pub fn add_tab(self: &Rc<Self>, start: PathBuf) {
        let pane = Browser::new(&self.window, Rc::downgrade(self), start);
        let paned = gtk::Paned::new(gtk::Orientation::Horizontal);
        paned.set_start_child(Some(pane.root()));
        paned.set_resize_start_child(true);
        paned.set_resize_end_child(true);
        paned.set_shrink_start_child(false);
        paned.set_shrink_end_child(false);
        let page = ndl::OverlaySplitView::new();
        page.set_sidebar(Some(pane.sidebar()));
        page.set_content(Some(&paned));

        let chip = gtk::Box::new(gtk::Orientation::Horizontal, 4);
        chip.add_css_class("archivador-tab");
        let label = gtk::Label::new(None);
        label.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
        label.set_width_chars(8);
        label.set_max_width_chars(22);
        chip.append(&label);
        let close = gtk::Button::from_icon_name("window-close-symbolic");
        close.add_css_class("flat");
        close.set_tooltip_text(Some(tr("Close tab")));
        close.set_valign(gtk::Align::Center);
        chip.append(&close);

        let tab = Rc::new(Tab {
            page,
            paned,
            panes: RefCell::new(vec![pane]),
            active: Cell::new(0),
            chip,
            label,
            close,
        });
        self.connect_chip(&tab);
        self.stack.add_child(&tab.page);
        self.strip.append(&tab.chip);
        self.tabs.borrow_mut().push(tab.clone());
        self.arrange();
        self.select(&tab);
    }

    fn connect_chip(self: &Rc<Self>, tab: &Rc<Tab>) {
        // A click shows the tab, a middle click closes it.
        let click = gtk::GestureClick::builder().button(0).build();
        let (this, weak) = (Rc::downgrade(self), Rc::downgrade(tab));
        click.connect_released(move |gesture, _, _, _| {
            let (Some(this), Some(tab)) = (this.upgrade(), weak.upgrade()) else {
                return;
            };
            match gesture.current_button() {
                gdk::BUTTON_PRIMARY => this.select(&tab),
                gdk::BUTTON_MIDDLE => this.close_tab(&tab),
                _ => {}
            }
        });
        tab.chip.add_controller(click);

        let (this, weak) = (Rc::downgrade(self), Rc::downgrade(tab));
        tab.close.connect_clicked(move |_| {
            if let (Some(this), Some(tab)) = (this.upgrade(), weak.upgrade()) {
                this.close_tab(&tab);
            }
        });

        // Files dragged over a tab open it, to be dropped in its folder.
        let hover = gtk::DropControllerMotion::new();
        let waiting: Rc<RefCell<Option<glib::SourceId>>> = Rc::default();
        let (this, weak, pending) = (Rc::downgrade(self), Rc::downgrade(tab), Rc::clone(&waiting));
        hover.connect_enter(move |_, _, _| {
            let (this, weak, done) = (this.clone(), weak.clone(), pending.clone());
            let id = glib::timeout_add_local_once(SPRING, move || {
                done.borrow_mut().take();
                if let (Some(this), Some(tab)) = (this.upgrade(), weak.upgrade()) {
                    this.select(&tab);
                }
            });
            if let Some(old) = pending.borrow_mut().replace(id) {
                old.remove();
            }
        });
        hover.connect_leave(move |_| {
            if let Some(id) = waiting.borrow_mut().take() {
                id.remove();
            }
        });
        tab.chip.add_controller(hover);
    }

    fn select(&self, tab: &Rc<Tab>) {
        self.stack.set_visible_child(&tab.page);
        self.arrange();
        for other in self.tabs() {
            if Rc::ptr_eq(&other, tab) {
                other.chip.add_css_class("active");
            } else {
                other.chip.remove_css_class("active");
            }
        }
        self.show_active(tab);
        if let Some(pane) = tab.active_pane() {
            pane.focus_files();
        }
    }

    /// Points the menus and shortcuts, the title and the sidebar at the active pane of `tab`.
    fn show_active(&self, tab: &Rc<Tab>) {
        let Some(active) = tab.active_pane() else {
            return;
        };
        // The panes have their own actions; these are for when the keyboard is outside them, on
        // the sidebar or the tabs.
        if !typing(self.window.upcast_ref()) {
            self.window
                .insert_action_group("win", Some(active.actions()));
        }
        let panes = tab.panes();
        for pane in &panes {
            pane.set_inactive(panes.len() > 1 && !Rc::ptr_eq(pane, &active));
        }
        self.split_action.set_state(&(panes.len() > 1).to_variant());
        self.show_names(tab);
    }

    fn show_names(&self, tab: &Rc<Tab>) {
        let Some(active) = tab.active_pane() else {
            return;
        };
        let title = active.title();
        tab.label.set_label(&title);
        tab.chip.set_tooltip_text(Some(&title));
        if self.is_current(tab) {
            self.window.set_title(Some(&title));
        }
        if let Some(first) = tab.panes().first() {
            first.sync_sidebar();
        }
    }

    fn step(&self, forward: bool) {
        let all = self.tabs();
        let Some(current) = self.current() else {
            return;
        };
        let Some(at) = all.iter().position(|t| Rc::ptr_eq(t, &current)) else {
            return;
        };
        self.select(&all[tabs::cycle(all.len(), at, forward)]);
    }

    /// Ctrl+W: closes the tab in front, or the window when it is the only one.
    pub fn close_current(&self) {
        if let Some(tab) = self.current() {
            self.close_tab(&tab);
        }
    }

    fn close_tab(&self, tab: &Rc<Tab>) {
        let all = self.tabs();
        if all.len() < 2 {
            self.window.close();
            return;
        }
        let Some(closed) = all.iter().position(|t| Rc::ptr_eq(t, tab)) else {
            return;
        };
        let front = self
            .current()
            .and_then(|c| all.iter().position(|t| Rc::ptr_eq(t, &c)))
            .unwrap_or(closed);
        self.tabs.borrow_mut().remove(closed);
        self.strip.remove(&tab.chip);
        self.stack.remove(&tab.page);
        let next = self
            .tabs()
            .get(tabs::after_close(all.len(), closed, front))
            .cloned();
        self.arrange();
        if let Some(next) = next {
            self.select(&next);
        }
    }

    /// Two folders side by side, or back to the one that is in use.
    fn toggle_split(self: &Rc<Self>) {
        let Some(tab) = self.current() else {
            return;
        };
        let panes = tab.panes();
        if panes.len() == 1 {
            let pane = Browser::new(&self.window, Rc::downgrade(self), panes[0].current_dir());
            let half = tab.paned.width() / 2;
            tab.paned.set_end_child(Some(pane.root()));
            if half > 0 {
                tab.paned.set_position(half);
            }
            tab.panes.borrow_mut().push(pane.clone());
            tab.active.set(1);
            self.arrange();
            self.show_active(&tab);
            pane.focus_files();
            return;
        }
        let Some(kept) = tab.active_pane() else {
            return;
        };
        tab.paned.set_start_child(None::<&gtk::Widget>);
        tab.paned.set_end_child(None::<&gtk::Widget>);
        tab.paned.set_start_child(Some(kept.root()));
        tab.page.set_sidebar(Some(kept.sidebar()));
        tab.panes.replace(vec![kept.clone()]);
        tab.active.set(0);
        self.arrange();
        self.show_active(&tab);
        kept.focus_files();
    }

    /// The window buttons go on the strip of tabs when it is shown, which is with two tabs or with
    /// two panes (whose headers have no room for them), and otherwise on the header of the files.
    fn arrange(&self) {
        let tabs = self.tabs();
        let many = tabs.len() > 1;
        for tab in &tabs {
            let panes = tab.panes();
            let stripped = many || panes.len() > 1;
            for pane in &panes {
                pane.set_window_buttons(!stripped);
            }
        }
        self.header.set_visible(
            many || self
                .current()
                .is_some_and(|tab| tab.panes.borrow().len() > 1),
        );
    }
}
