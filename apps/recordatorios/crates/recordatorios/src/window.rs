//! The window: the smart lists and the person's own on the left, the reminders on the right.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Eds, Error, Kind, Snapshot, Source};
use nodalix_pim::task::{self, Task};
use nodalix_pim::when;
use nodalix_ui::{action, background, Debounce};
use recordatorios_core::{quick, View};

use crate::dialog::{self, Answer};
use crate::i18n::tr;
use crate::ICON;

/// The smart lists, each with its label and icon.
const CARDS: &[(View, &str, &str)] = &[
    (View::Today, "Today", "x-office-calendar-symbolic"),
    (View::Scheduled, "Scheduled", "alarm-symbolic"),
    (View::All, "All", "view-list-symbolic"),
    (View::Flagged, "Flagged", "starred-symbolic"),
    (View::Completed, "Completed", "object-select-symbolic"),
];

struct Card {
    view: View,
    button: gtk::ToggleButton,
    count: gtk::Label,
}

pub struct Window {
    window: ndl::ApplicationWindow,
    eds: RefCell<Option<Arc<Eds>>>,
    watching: RefCell<Vec<gio::SignalSubscription>>,
    lists: RefCell<Snapshot>,
    tasks: RefCell<Vec<Task>>,
    view: RefCell<View>,
    show_done: Cell<bool>,
    cards: RefCell<Vec<Card>>,
    sidebar: gtk::ListBox,
    heading: gtk::Label,
    rows: gtk::ListBox,
    /// The reminders behind the rows, in the same order.
    shown: RefCell<Vec<Task>>,
    empty: ndl::StatusPage,
    add: gtk::Entry,
    reload: Debounce,
    /// Set while the sidebar is being rebuilt, so that it does not answer its own selection.
    building: Cell<bool>,
}

impl nodalix_ui::AppWindow for Window {
    fn window(&self) -> &ndl::ApplicationWindow {
        &self.window
    }
}

fn local() -> glib::TimeZone {
    glib::TimeZone::local()
}

fn today() -> Date {
    when::today(&local())
}

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Reminders")));
        window.set_default_size(880, 640);
        window.set_size_request(560, 360);
        window.set_icon_name(Some(ICON));
        let this = Rc::new(Self {
            window,
            eds: RefCell::new(None),
            watching: RefCell::new(Vec::new()),
            lists: RefCell::new(Snapshot::default()),
            tasks: RefCell::new(Vec::new()),
            view: RefCell::new(View::Today),
            show_done: Cell::new(false),
            cards: RefCell::new(Vec::new()),
            sidebar: gtk::ListBox::new(),
            heading: gtk::Label::new(None),
            rows: gtk::ListBox::new(),
            shown: RefCell::new(Vec::new()),
            empty: ndl::StatusPage::builder()
                .icon_name("view-list-bullet-symbolic")
                .description(tr("Loading…"))
                .build(),
            add: gtk::Entry::new(),
            reload: Debounce::default(),
            building: Cell::new(false),
        });
        this.build();
        this.load();
        // "Today" and "overdue" move on with the clock.
        let weak = Rc::downgrade(&this);
        glib::timeout_add_seconds_local(60, move || match weak.upgrade() {
            Some(this) => {
                this.show();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        this
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        header.set_title_widget(Some(&ndl::WindowTitle::new(tr("Reminders"), "")));
        let new = nodalix_ui::icon_button("list-add-symbolic", tr("New reminder"));
        new.set_action_name(Some("win.new"));
        header.pack_start(&new);
        let menu = nodalix_ui::menu_button(&[
            &[
                (tr("New list"), "win.new-list", "list-add-symbolic"),
                (tr("Edit list"), "win.edit-list", "document-edit-symbolic"),
                (tr("Delete list"), "win.delete-list", "user-trash-symbolic"),
            ],
            &[
                (
                    tr("Show completed"),
                    "win.show-done",
                    "object-select-symbolic",
                ),
                (tr("Refresh"), "win.refresh", "view-refresh-symbolic"),
            ],
            &[
                (
                    tr("Keyboard shortcuts"),
                    "win.shortcuts",
                    "input-keyboard-symbolic",
                ),
                (tr("About"), "win.about", "help-about-symbolic"),
            ],
        ]);
        header.pack_end(&menu);

        // Left: the smart lists as cards, then the person's lists.
        let cards = gtk::Grid::new();
        cards.add_css_class("reminders-cards");
        cards.set_row_spacing(8);
        cards.set_column_spacing(8);
        cards.set_column_homogeneous(true);
        for (index, (view, label, icon)) in CARDS.iter().enumerate() {
            let count = gtk::Label::new(Some("0"));
            count.add_css_class("title-3");
            count.set_hexpand(true);
            count.set_xalign(1.0);
            let top = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            top.append(&gtk::Image::from_icon_name(icon));
            top.append(&count);
            let name = gtk::Label::new(Some(tr(label)));
            name.set_xalign(0.0);
            name.add_css_class("caption-heading");
            let inside = gtk::Box::new(gtk::Orientation::Vertical, 4);
            inside.append(&top);
            inside.append(&name);
            let button = gtk::ToggleButton::new();
            button.set_child(Some(&inside));
            button.add_css_class("reminders-card");
            button.set_active(*view == View::Today);
            let wide = index == CARDS.len() - 1 && index % 2 == 0;
            cards.attach(
                &button,
                (index % 2) as i32,
                (index / 2) as i32,
                if wide { 2 } else { 1 },
                1,
            );
            let weak = Rc::downgrade(self);
            let chosen = view.clone();
            button.connect_clicked(move |_| {
                if let Some(this) = weak.upgrade() {
                    this.go(chosen.clone());
                }
            });
            self.cards.borrow_mut().push(Card {
                view: view.clone(),
                button,
                count,
            });
        }
        self.sidebar.add_css_class("navigation-sidebar");
        self.sidebar.set_selection_mode(gtk::SelectionMode::Single);
        let weak = Rc::downgrade(self);
        self.sidebar.connect_row_selected(move |_, row| {
            let (Some(this), Some(row)) = (weak.upgrade(), row) else {
                return;
            };
            if !this.building.get() {
                this.go(View::List(row.widget_name().to_string()));
            }
        });
        let title = gtk::Label::new(Some(tr("My lists")));
        title.set_xalign(0.0);
        title.add_css_class("caption-heading");
        title.add_css_class("dim-label");
        title.set_margin_start(14);
        let left = gtk::Box::new(gtk::Orientation::Vertical, 4);
        left.append(&cards);
        left.append(&title);
        left.append(&self.sidebar);
        let side = gtk::ScrolledWindow::new();
        side.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        side.set_child(Some(&left));
        side.set_size_request(250, -1);
        side.set_hexpand(false);
        side.add_css_class("reminders-sidebar");

        // Right: the reminders.
        self.heading.set_xalign(0.0);
        self.heading.add_css_class("title-1");
        self.heading.add_css_class("reminders-title");
        self.rows.add_css_class("reminders-list");
        self.rows.set_selection_mode(gtk::SelectionMode::None);
        let weak = Rc::downgrade(self);
        self.rows.connect_row_activated(move |_, row| {
            let Some(this) = weak.upgrade() else { return };
            let task = usize::try_from(row.index())
                .ok()
                .and_then(|i| this.shown.borrow().get(i).cloned());
            if let Some(task) = task {
                this.edit(task);
            }
        });
        self.empty.set_margin_top(48);
        let listing = gtk::Box::new(gtk::Orientation::Vertical, 0);
        listing.append(&self.rows);
        listing.append(&self.empty);
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_vexpand(true);
        scroll.set_child(Some(&listing));
        self.add
            .set_placeholder_text(Some(tr("New reminder. Try “Call Ana friday at 18:00”")));
        self.add.add_css_class("reminders-add");
        self.add.set_primary_icon_name(Some("list-add-symbolic"));
        let weak = Rc::downgrade(self);
        self.add.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.add_typed();
            }
        });
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.set_hexpand(true);
        right.append(&self.heading);
        right.append(&scroll);
        right.append(&self.add);

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&side);
        content.append(&right);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));
        self.actions();
        self.add.grab_focus();
    }

    fn actions(self: &Rc<Self>) {
        action(&self.window, self, "new", |t| {
            t.add.grab_focus();
        });
        action(&self.window, self, "new-list", |t| t.new_list());
        action(&self.window, self, "edit-list", |t| t.edit_list());
        action(&self.window, self, "delete-list", |t| t.delete_list());
        action(&self.window, self, "refresh", |t| t.load());
        action(&self.window, self, "shortcuts", |t| {
            crate::i18n::shortcuts(&t.window)
        });
        action(&self.window, self, "about", |t| {
            crate::i18n::about(&t.window)
        });
        let show = gio::SimpleAction::new_stateful("show-done", None, &false.to_variant());
        let weak = Rc::downgrade(self);
        show.connect_activate(move |action, _| {
            let Some(this) = weak.upgrade() else { return };
            let on = !this.show_done.get();
            this.show_done.set(on);
            action.set_state(&on.to_variant());
            this.show();
        });
        self.window.add_action(&show);
        self.list_actions();
    }

    /// The list being shown, when it is one of the person's and not a smart one.
    fn current(&self) -> Option<Source> {
        match &*self.view.borrow() {
            View::List(uid) => self.lists.borrow().source(uid).cloned(),
            _ => None,
        }
    }

    fn list_actions(&self) {
        let current = self.current();
        let set = |name: &str, on: bool| {
            if let Some(action) = self
                .window
                .lookup_action(name)
                .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
            {
                action.set_enabled(on);
            }
        };
        set("edit-list", current.is_some());
        set("delete-list", current.is_some_and(|s| s.removable));
    }

    fn go(&self, view: View) {
        *self.view.borrow_mut() = view;
        self.show();
    }

    // ----- reading --------------------------------------------------------------------------

    fn load(self: &Rc<Self>) {
        let eds = self.eds.borrow().clone();
        let weak = Rc::downgrade(self);
        background(
            move || -> Result<(Arc<Eds>, Snapshot), Error> {
                let eds = match eds {
                    Some(eds) => eds,
                    None => Arc::new(Eds::connect()?),
                };
                let snapshot = eds.snapshot(Kind::Tasks)?;
                Ok((eds, snapshot))
            },
            move |result| {
                let Some(this) = weak.upgrade() else { return };
                match result {
                    Ok((eds, snapshot)) => this.loaded(eds, snapshot),
                    Err(error) => {
                        this.empty.set_description(Some(&format!(
                            "{}\n{error}",
                            tr("Can't read your reminders")
                        )));
                        this.empty.set_visible(true);
                    }
                }
            },
        );
    }

    fn loaded(self: &Rc<Self>, eds: Arc<Eds>, snapshot: Snapshot) {
        if self.watching.borrow().is_empty() {
            let weak = Rc::downgrade(self);
            let reload = self.reload.clone();
            *self.watching.borrow_mut() = eds.watch(move || {
                let weak = weak.clone();
                reload.call(300, move || {
                    if let Some(this) = weak.upgrade() {
                        this.load();
                    }
                });
            });
        }
        *self.eds.borrow_mut() = Some(eds);
        let tasks = snapshot
            .objects
            .iter()
            .flat_map(|(uid, objects)| task::read(uid, objects))
            .collect();
        *self.tasks.borrow_mut() = tasks;
        *self.lists.borrow_mut() = snapshot;
        self.show();
    }

    // ----- showing --------------------------------------------------------------------------

    fn show(&self) {
        let today = today();
        let zone = local();
        let view = self.view.borrow().clone();
        // A list that was deleted elsewhere is not there to show.
        let gone = matches!(&view, View::List(uid)
            if !self.lists.borrow().sources.is_empty() && self.lists.borrow().source(uid).is_none());
        if gone {
            self.go(View::All);
            return;
        }
        let tasks = self.tasks.borrow();
        for card in self.cards.borrow().iter() {
            card.count
                .set_text(&card.view.count(&tasks, today, &zone).to_string());
            card.button.set_active(card.view == view);
        }
        self.show_sidebar(&view, &tasks, today, &zone);

        let lists = self.lists.borrow();
        let title = match &view {
            View::List(uid) => lists
                .source(uid)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            other => CARDS
                .iter()
                .find(|(v, _, _)| v == other)
                .map_or_else(String::new, |(_, label, _)| tr(label).to_string()),
        };
        self.heading.set_text(&title);

        let mut shown: Vec<Task> = tasks
            .iter()
            .filter(|t| view.holds(t, today, &zone, self.show_done.get()))
            .cloned()
            .collect();
        task::sort(&mut shown, &zone);
        while let Some(row) = self.rows.row_at_index(0) {
            self.rows.remove(&row);
        }
        for task in &shown {
            self.rows.append(&self.row(task, &view, today, &zone));
        }
        self.rows.set_visible(!shown.is_empty());
        self.empty.set_visible(shown.is_empty());
        if !lists.errors.is_empty() {
            self.empty.set_description(Some(&lists.errors.join("\n")));
            self.empty.set_visible(true);
        } else {
            self.empty.set_description(Some(tr("Nothing here.")));
        }
        *self.shown.borrow_mut() = shown;
        drop(lists);
        self.list_actions();
    }

    fn show_sidebar(&self, view: &View, tasks: &[Task], today: Date, zone: &glib::TimeZone) {
        self.building.set(true);
        while let Some(row) = self.sidebar.row_at_index(0) {
            self.sidebar.remove(&row);
        }
        let mut selected = None;
        for source in &self.lists.borrow().sources {
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 10);
            line.append(&nodalix_ui::color_dot(&source.color, 12));
            let name = gtk::Label::new(Some(&source.name));
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            if !source.account.is_empty() {
                name.set_tooltip_text(Some(&source.account));
            }
            line.append(&name);
            let count = View::List(source.uid.clone()).count(tasks, today, zone);
            let count = gtk::Label::new(Some(&count.to_string()));
            count.add_css_class("dim-label");
            line.append(&count);
            let row = gtk::ListBoxRow::new();
            row.set_widget_name(&source.uid);
            row.set_child(Some(&line));
            self.sidebar.append(&row);
            if *view == View::List(source.uid.clone()) {
                selected = Some(row);
            }
        }
        self.sidebar.select_row(selected.as_ref());
        self.building.set(false);
    }

    fn row(&self, task: &Task, view: &View, today: Date, zone: &glib::TimeZone) -> gtk::ListBoxRow {
        let check = gtk::CheckButton::new();
        check.set_active(task.done());
        check.set_valign(gtk::Align::Center);
        check.update_property(&[gtk::accessible::Property::Label(tr("Completed"))]);
        let lists = self.lists.borrow();
        check.set_sensitive(lists.writable.contains(&task.list));
        let title = gtk::Label::new(Some(&task.title()));
        title.set_xalign(0.0);
        title.set_wrap(true);
        title.set_wrap_mode(gtk::pango::WrapMode::WordChar);
        if task.done() {
            title.add_css_class("reminders-done");
        }
        let text = gtk::Box::new(gtk::Orientation::Vertical, 2);
        text.set_hexpand(true);
        text.set_valign(gtk::Align::Center);
        text.append(&title);

        let mut meta = Vec::new();
        if let Some((day, minute)) = task.due(zone) {
            let mut due = if day == today {
                tr("Today").to_string()
            } else if day == today.plus_days(1) {
                tr("Tomorrow").to_string()
            } else {
                nodalix_ui::dates::short_date((day.year, i32::from(day.month), i32::from(day.day)))
            };
            if let Some(minute) = minute {
                due = format!("{due}, {}", nodalix_ui::format_time(minute));
            }
            meta.push(due);
        }
        if task.component.get("RRULE").is_some() {
            meta.push(tr("Repeats").to_string());
        }
        // Outside its own list, say which one it is from.
        if !matches!(view, View::List(_)) {
            if let Some(list) = lists.source(&task.list) {
                meta.push(list.name.clone());
            }
        }
        let notes = task.component.text("DESCRIPTION");
        if let Some(first) = notes.lines().find(|l| !l.trim().is_empty()) {
            meta.push(first.to_string());
        }
        if !meta.is_empty() {
            let label = gtk::Label::new(Some(&meta.join(" · ")));
            label.set_xalign(0.0);
            label.set_ellipsize(gtk::pango::EllipsizeMode::End);
            label.add_css_class("reminders-meta");
            if task.overdue(now(), zone) {
                label.add_css_class("overdue");
            }
            text.append(&label);
        }

        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&check);
        line.append(&text);
        if task.flagged() {
            let flag = gtk::Image::from_icon_name("starred-symbolic");
            flag.add_css_class("reminders-flag");
            flag.update_property(&[gtk::accessible::Property::Label(tr("Flagged"))]);
            line.append(&flag);
        }
        let row = gtk::ListBoxRow::new();
        row.set_child(Some(&line));

        let weak = self.eds.borrow().clone();
        let task = task.clone();
        let window = self.window.clone();
        check.connect_toggled(move |check| {
            let Some(eds) = weak.clone() else { return };
            let ticked = task.ticked(check.is_active(), now(), &local()).serialize();
            let list = task.list.clone();
            // The server's signal reloads the list once it is written.
            write(&window, eds, move |eds| {
                eds.modify(Kind::Tasks, &list, &ticked, false)
            });
        });
        row
    }

    // ----- writing --------------------------------------------------------------------------

    fn write(&self, work: impl FnOnce(&Eds) -> Result<(), Error> + Send + 'static) {
        if let Some(eds) = self.eds.borrow().clone() {
            write(&self.window, eds, work);
        }
    }

    /// Where a reminder goes when the view does not say.
    fn home_list(&self) -> Option<String> {
        let lists = self.lists.borrow();
        if let View::List(uid) = &*self.view.borrow() {
            return lists.writable.contains(uid).then(|| uid.clone());
        }
        lists.writable.get("system-task-list").cloned().or_else(|| {
            lists
                .sources
                .iter()
                .find(|s| lists.writable.contains(&s.uid))
                .map(|s| s.uid.clone())
        })
    }

    fn add_typed(&self) {
        let text = self.add.text().to_string();
        if text.trim().is_empty() {
            return;
        }
        let Some(list) = self.home_list() else {
            nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't add a reminder"),
                tr("There is no list here that can be written to."),
            );
            return;
        };
        let draft = self.view.borrow().draft(quick(&text, today()), today());
        let component = task::create(&draft, &local()).serialize();
        self.add.set_text("");
        self.write(move |eds| eds.create(Kind::Tasks, &list, &component));
    }

    fn edit(self: &Rc<Self>, task: Task) {
        let lists = self.lists.borrow();
        if !lists.writable.contains(&task.list) {
            return;
        }
        let writable: Vec<Source> = lists
            .sources
            .iter()
            .filter(|s| lists.writable.contains(&s.uid))
            .cloned()
            .collect();
        drop(lists);
        let draft = task.draft(&local());
        let list = task.list.clone();
        let weak = Rc::downgrade(self);
        dialog::edit(
            &self.window,
            &draft,
            &list,
            &writable,
            today(),
            move |answer| {
                let Some(this) = weak.upgrade() else { return };
                let task = task.clone();
                match answer {
                    Answer::Delete => {
                        this.write(move |eds| eds.remove(Kind::Tasks, &task.list, &task.uid(), ""));
                    }
                    Answer::Save(draft, list) => {
                        let component = task.edited(&draft, &local()).serialize();
                        this.write(move |eds| {
                            if list == task.list {
                                return eds.modify(Kind::Tasks, &list, &component, false);
                            }
                            // Moving is adding it there and only then taking it from here.
                            eds.create(Kind::Tasks, &list, &component)?;
                            eds.remove(Kind::Tasks, &task.list, &task.uid(), "")
                        });
                    }
                }
            },
        );
    }

    // ----- lists ----------------------------------------------------------------------------

    fn new_list(self: &Rc<Self>) {
        let (colors, color) = nodalix_ui::color_picker(nodalix_ui::COLORS[0]);
        let weak = Rc::downgrade(self);
        nodalix_ui::ask_text(
            &self.window,
            tr("New list"),
            "",
            tr("Cancel"),
            tr("Create"),
            Some(colors.upcast_ref()),
            move |name| {
                if let Some(this) = weak.upgrade() {
                    let color = color.borrow().clone();
                    this.write(move |eds| {
                        eds.create_source(Kind::Tasks, &name, &color).map(|_| ())
                    });
                }
            },
        );
    }

    fn edit_list(self: &Rc<Self>) {
        let Some(list) = self.current() else { return };
        let (colors, color) = nodalix_ui::color_picker(&list.color);
        let name = list.name.clone();
        let weak = Rc::downgrade(self);
        nodalix_ui::ask_text(
            &self.window,
            tr("Edit list"),
            &name,
            tr("Cancel"),
            tr("Save"),
            Some(colors.upcast_ref()),
            move |name| {
                if let Some(this) = weak.upgrade() {
                    let (list, color) = (list.clone(), color.borrow().clone());
                    this.write(move |eds| {
                        eds.set_name_and_color(Kind::Tasks, &list, &name, &color)
                    });
                }
            },
        );
    }

    fn delete_list(self: &Rc<Self>) {
        let Some(list) = self.current() else { return };
        let weak = Rc::downgrade(self);
        nodalix_ui::confirm(
            &self.window,
            &format!("{} “{}”?", tr("Delete list"), list.name),
            tr("The list and its reminders are deleted."),
            tr("Cancel"),
            tr("Delete"),
            move || {
                if let Some(this) = weak.upgrade() {
                    let list = list.clone();
                    this.go(View::All);
                    this.write(move |eds| eds.remove_source(&list));
                }
            },
        );
    }
}

/// Writes in the background and says so if it fails.
fn write(
    window: &ndl::ApplicationWindow,
    eds: Arc<Eds>,
    work: impl FnOnce(&Eds) -> Result<(), Error> + Send + 'static,
) {
    let window = window.clone();
    background(
        move || work(&eds),
        move |result| {
            if let Err(error) = result {
                nodalix_ui::notice(&window, tr, tr("Can't save the change"), &error.0);
            }
        },
    );
}
