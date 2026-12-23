//! The window: a small month and the calendars on the left, the chosen view on the right.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::Arc;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;

use calendario_core::occurrences;
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Eds, Error, Kind, Snapshot, Source};
use nodalix_pim::event::{self, Draft, Event, Occurrence};
use nodalix_pim::ical;
use nodalix_pim::when;
use nodalix_ui::{action, background, Debounce, Settings};

use crate::editor::{self, Answer};
use crate::i18n::tr;
use crate::mini;
use crate::month::{self, chip, Shown};
use crate::week;
use crate::ICON;

/// A file to import larger than this is not a calendar file anyone made by hand or exported.
const IMPORT_LIMIT: u64 = 4 * 1024 * 1024;

/// What a view asks the window to do.
pub enum Ask {
    Open(Box<Occurrence>),
    /// A new event on a day, at a time or for the whole day.
    New(Date, Option<u16>),
    /// A click on a day of the month.
    Select(Date),
    /// A click on a day column: only remember it.
    Point(Date),
    ShowDay(Date),
}

pub type Act = Rc<dyn Fn(Ask)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Day,
    Week,
    Month,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    fn from_name(name: &str) -> Self {
        match name {
            "day" => Self::Day,
            "week" => Self::Week,
            _ => Self::Month,
        }
    }
}

pub struct Window {
    window: ndl::ApplicationWindow,
    settings: Settings,
    eds: RefCell<Option<Arc<Eds>>>,
    watching: RefCell<Vec<gio::SignalSubscription>>,
    calendars: RefCell<Snapshot>,
    events: RefCell<Vec<Event>>,
    /// The day the views are around.
    date: Cell<Date>,
    mode: Cell<Mode>,
    first_weekday: Cell<u8>,
    title: ndl::WindowTitle,
    mini: gtk::Box,
    list: gtk::ListBox,
    sidebar: gtk::ScrolledWindow,
    holder: gtk::Box,
    /// Where an event is typed in one line.
    add: gtk::Entry,
    search_bar: gtk::SearchBar,
    search: gtk::SearchEntry,
    /// The hours' scroll position, kept between redraws.
    scrolled: Cell<Option<f64>>,
    scroll: RefCell<Option<gtk::ScrolledWindow>>,
    lines: RefCell<Vec<gtk::DrawingArea>>,
    colors: gtk::CssProvider,
    reload: Debounce,
    shown_today: Cell<Date>,
    /// Files named before the calendars had been read.
    waiting: RefCell<Vec<String>>,
}

impl nodalix_ui::AppWindow for Window {
    fn window(&self) -> &ndl::ApplicationWindow {
        &self.window
    }

    fn open(self: Rc<Self>, arguments: &[String]) {
        self.waiting.borrow_mut().extend_from_slice(arguments);
        if self.eds.borrow().is_some() {
            self.import_waiting();
        }
    }
}

fn local() -> glib::TimeZone {
    glib::TimeZone::local()
}

fn today() -> Date {
    when::today(&local())
}

/// The colour class of a calendar colour (`#rrggbb`).
fn class_of(color: &str) -> String {
    format!("cal-{}", color.trim_start_matches('#').to_ascii_lowercase())
}

/// The style rules for the calendars' colours. Only checked `#rrggbb` values get here.
fn color_rules(sources: &[Source]) -> String {
    sources
        .iter()
        .map(|s| {
            let (class, color) = (class_of(&s.color), &s.color);
            format!(
                "button.calendar-chip.{class}, button.calendar-block.{class} \
                 {{ background-color: alpha({color}, 0.24); box-shadow: inset 3px 0 {color}; \
                 padding-left: 7px; }}\n\
                 .{class}-bar {{ background-color: {color}; border-radius: 2px; }}\n"
            )
        })
        .collect()
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Calendar")));
        window.set_default_size(1100, 720);
        window.set_size_request(720, 520);
        window.set_icon_name(Some(ICON));
        let settings = Settings::open("calendar");
        let mode = Mode::from_name(&settings.text("view").unwrap_or_default());
        // Monday unless chosen otherwise; in the United States weeks start on Sunday.
        let american = std::env::var("LC_TIME")
            .or_else(|_| std::env::var("LANG"))
            .is_ok_and(|l| l.starts_with("en_US"));
        let monday = settings.flag("monday", !american);
        let colors = gtk::CssProvider::new();
        if let Some(display) = gtk::gdk::Display::default() {
            gtk::style_context_add_provider_for_display(
                &display,
                &colors,
                gtk::STYLE_PROVIDER_PRIORITY_APPLICATION + 60,
            );
        }
        let this = Rc::new(Self {
            window,
            settings,
            eds: RefCell::new(None),
            watching: RefCell::new(Vec::new()),
            calendars: RefCell::new(Snapshot::default()),
            events: RefCell::new(Vec::new()),
            date: Cell::new(today()),
            mode: Cell::new(mode),
            first_weekday: Cell::new(if monday { 0 } else { 6 }),
            title: ndl::WindowTitle::new(tr("Calendar"), ""),
            mini: gtk::Box::new(gtk::Orientation::Vertical, 0),
            list: gtk::ListBox::new(),
            sidebar: gtk::ScrolledWindow::new(),
            holder: gtk::Box::new(gtk::Orientation::Vertical, 0),
            search_bar: gtk::SearchBar::new(),
            search: gtk::SearchEntry::new(),
            add: gtk::Entry::new(),
            scrolled: Cell::new(None),
            scroll: RefCell::new(None),
            lines: RefCell::new(Vec::new()),
            colors,
            reload: Debounce::default(),
            shown_today: Cell::new(today()),
            waiting: RefCell::new(Vec::new()),
        });
        this.build();
        this.render();
        this.load();
        let weak = Rc::downgrade(&this);
        glib::timeout_add_seconds_local(60, move || match weak.upgrade() {
            Some(this) => {
                this.tick();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        this
    }

    /// The line of "now" moves; at midnight the day changes.
    fn tick(self: &Rc<Self>) {
        if today() != self.shown_today.get() {
            self.render();
        } else {
            for area in self.lines.borrow().iter() {
                area.queue_draw();
            }
        }
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        let side = nodalix_ui::icon_button("sidebar-show-symbolic", tr("Sidebar"));
        side.set_action_name(Some("win.sidebar"));
        header.pack_start(&side);
        let today_button = gtk::Button::with_label(tr("Today"));
        today_button.set_action_name(Some("win.today"));
        header.pack_start(&today_button);
        let previous = nodalix_ui::icon_button("go-previous-symbolic", tr("Previous"));
        previous.set_action_name(Some("win.previous"));
        header.pack_start(&previous);
        let next = nodalix_ui::icon_button("go-next-symbolic", tr("Next"));
        next.set_action_name(Some("win.next"));
        header.pack_start(&next);
        header.set_title_widget(Some(&self.title));

        let menu = nodalix_ui::menu_button(&[
            &[
                (tr("New calendar"), "win.new-calendar", "list-add-symbolic"),
                (
                    tr("Week starts on Monday"),
                    "win.monday",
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
        let new = nodalix_ui::icon_button("list-add-symbolic", tr("New event"));
        new.set_action_name(Some("win.new"));
        header.pack_end(&new);
        let find = nodalix_ui::icon_button("edit-find-symbolic", tr("Search"));
        find.set_action_name(Some("win.find"));
        header.pack_end(&find);
        let views = gtk::Box::new(gtk::Orientation::Horizontal, 2);
        views.add_css_class("linked");
        for (label, name) in [("Day", "day"), ("Week", "week"), ("Month", "month")] {
            let button = gtk::ToggleButton::with_label(tr(label));
            button.set_action_name(Some("win.view"));
            button.set_action_target_value(Some(&name.to_variant()));
            views.append(&button);
        }
        header.pack_end(&views);

        // The sidebar.
        let left = gtk::Box::new(gtk::Orientation::Vertical, 8);
        left.add_css_class("calendar-sidebar");
        left.append(&self.mini);
        let heading = gtk::Label::new(Some(tr("Calendars")));
        heading.set_xalign(0.0);
        heading.add_css_class("caption-heading");
        heading.add_css_class("dim-label");
        left.append(&heading);
        self.list.set_selection_mode(gtk::SelectionMode::None);
        left.append(&self.list);
        self.sidebar
            .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        self.sidebar.set_child(Some(&left));
        self.sidebar.set_hexpand(false);
        self.sidebar
            .set_visible(self.settings.flag("sidebar", true));

        // The view, under the search bar.
        self.search.set_placeholder_text(Some(tr("Search events")));
        self.search.set_hexpand(true);
        self.search_bar.set_child(Some(&self.search));
        self.search_bar.connect_entry(&self.search);
        let weak = Rc::downgrade(self);
        self.search.connect_search_changed(move |_| {
            if let Some(this) = weak.upgrade() {
                this.render();
            }
        });
        let weak = Rc::downgrade(self);
        self.search_bar
            .connect_search_mode_enabled_notify(move |bar| {
                if let Some(this) = weak.upgrade() {
                    if !bar.is_search_mode() {
                        this.search.set_text("");
                        this.render();
                    }
                }
            });
        self.holder.set_vexpand(true);
        self.holder.set_hexpand(true);
        let right = gtk::Box::new(gtk::Orientation::Vertical, 0);
        right.append(&self.search_bar);
        right.append(&self.holder);
        self.add
            .set_placeholder_text(Some(tr("New event. Try “Lunch with Ana friday at 14:00”")));
        self.add.set_primary_icon_name(Some("list-add-symbolic"));
        self.add.add_css_class("calendar-add");
        let weak = Rc::downgrade(self);
        self.add.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.add_typed();
            }
        });
        right.append(&self.add);

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&self.sidebar);
        content.append(&right);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));
        self.actions();
    }

    fn actions(self: &Rc<Self>) {
        action(&self.window, self, "new", |t| {
            let day = t.date.get();
            t.new_event(day, None);
        });
        action(&self.window, self, "quick", |t| {
            t.add.grab_focus();
        });
        action(&self.window, self, "today", |t| t.go(today()));
        action(&self.window, self, "previous", |t| t.step(-1));
        action(&self.window, self, "next", |t| t.step(1));
        action(&self.window, self, "find", |t| {
            t.search_bar.set_search_mode(true);
            t.search.grab_focus();
        });
        action(&self.window, self, "refresh", |t| t.load());
        action(&self.window, self, "new-calendar", |t| t.new_calendar());
        action(&self.window, self, "sidebar", |t| {
            let show = !t.sidebar.is_visible();
            t.sidebar.set_visible(show);
            t.settings.set_flag("sidebar", show);
        });
        action(&self.window, self, "shortcuts", |t| {
            crate::i18n::shortcuts(&t.window)
        });
        action(&self.window, self, "about", |t| {
            crate::i18n::about(&t.window)
        });

        let view = gio::SimpleAction::new_stateful(
            "view",
            Some(glib::VariantTy::STRING),
            &self.mode.get().name().to_variant(),
        );
        let weak = Rc::downgrade(self);
        view.connect_activate(move |action, target| {
            let (Some(this), Some(name)) = (weak.upgrade(), target.and_then(|t| t.str())) else {
                return;
            };
            action.set_state(&name.to_variant());
            this.set_mode(Mode::from_name(name));
        });
        self.window.add_action(&view);

        let monday = gio::SimpleAction::new_stateful(
            "monday",
            None,
            &(self.first_weekday.get() == 0).to_variant(),
        );
        let weak = Rc::downgrade(self);
        monday.connect_activate(move |action, _| {
            let Some(this) = weak.upgrade() else { return };
            let on = this.first_weekday.get() != 0;
            this.first_weekday.set(if on { 0 } else { 6 });
            this.settings.set_flag("monday", on);
            action.set_state(&on.to_variant());
            this.render();
        });
        self.window.add_action(&monday);
    }

    // ----- moving around --------------------------------------------------------------------

    fn set_mode(self: &Rc<Self>, mode: Mode) {
        self.mode.set(mode);
        self.settings.set_text("view", mode.name());
        self.search_bar.set_search_mode(false);
        self.render();
    }

    fn go(self: &Rc<Self>, date: Date) {
        self.date.set(date);
        self.render();
    }

    fn step(self: &Rc<Self>, by: i32) {
        let date = self.date.get();
        self.go(match self.mode.get() {
            Mode::Day => date.plus_days(i64::from(by)),
            Mode::Week => date.plus_days(i64::from(by) * 7),
            Mode::Month => date.plus_months(by),
        });
    }

    /// The days the current view shows.
    fn range(&self) -> (Date, Date) {
        let date = self.date.get();
        match self.mode.get() {
            Mode::Day => (date, date),
            Mode::Week => {
                let first = date.week_start(self.first_weekday.get());
                (first, first.plus_days(6))
            }
            Mode::Month => {
                let grid = calendario_core::month_grid(date, self.first_weekday.get());
                (grid[0], grid[41])
            }
        }
    }

    fn heading(&self) -> (String, String) {
        let date = self.date.get();
        let month = |d: Date| nodalix_ui::dates::month_name(d.month);
        match self.mode.get() {
            Mode::Day => (
                nodalix_ui::dates::long_date(date.month, date.day, date.weekday()),
                date.year.to_string(),
            ),
            Mode::Week => {
                let (first, last) = self.range();
                let title = if first.month == last.month {
                    format!("{} {}", month(first), first.year)
                } else {
                    format!("{} – {} {}", month(first), month(last), last.year)
                };
                (title, format!("{}–{}", first.day, last.day))
            }
            Mode::Month => (format!("{} {}", month(date), date.year), String::new()),
        }
    }

    // ----- drawing --------------------------------------------------------------------------

    fn render(self: &Rc<Self>) {
        let today = today();
        self.shown_today.set(today);
        let date = self.date.get();
        while let Some(child) = self.mini.first_child() {
            self.mini.remove(&child);
        }
        let weak = Rc::downgrade(self);
        self.mini.append(&mini::build(
            date,
            today,
            self.first_weekday.get(),
            Rc::new(move |day| {
                if let Some(this) = weak.upgrade() {
                    this.go(day);
                }
            }),
        ));
        let (title, subtitle) = self.heading();
        self.title.set_title(&title);
        self.title.set_subtitle(&subtitle);

        // Where the hours were scrolled to.
        if let Some(scroll) = self.scroll.borrow_mut().take() {
            let hours = scroll.vadjustment();
            // Not if it was never laid out: it would read as the top.
            if hours.upper() > hours.page_size() {
                self.scrolled.set(Some(hours.value()));
            }
        }
        self.lines.borrow_mut().clear();
        while let Some(child) = self.holder.first_child() {
            self.holder.remove(&child);
        }

        let zone = local();
        let calendars = self.calendars.borrow();
        let events = self.events.borrow();
        let class = |o: &Occurrence| {
            class_of(
                calendars
                    .source(&o.calendar)
                    .map_or("#62a0ea", |s| s.color.as_str()),
            )
        };
        let weak = Rc::downgrade(self);
        let act: Act = Rc::new(move |ask| {
            if let Some(this) = weak.upgrade() {
                this.answer(ask);
            }
        });
        let query = self.search.text().trim().to_lowercase();
        if !query.is_empty() {
            let found: Vec<Occurrence> =
                occurrences(&events, today.plus_days(-365), today.plus_days(730), &zone)
                    .into_iter()
                    .filter(|o| {
                        o.summary.to_lowercase().contains(&query)
                            || o.location.to_lowercase().contains(&query)
                    })
                    .collect();
            let shown = Shown {
                occurrences: &found,
                today,
                selected: date,
                class: &class,
                act,
            };
            self.holder.append(&results(found.clone(), &shown));
            return;
        }
        let (from, to) = self.range();
        let found = occurrences(&events, from, to, &zone);
        let shown = Shown {
            occurrences: &found,
            today,
            selected: date,
            class: &class,
            act,
        };
        match self.mode.get() {
            Mode::Month => {
                self.holder
                    .append(&month::build(date, self.first_weekday.get(), &shown));
            }
            mode => {
                let count = if mode == Mode::Day { 1 } else { 7 };
                let days: Vec<Date> = (0..count).map(|n| from.plus_days(n)).collect();
                let built = week::build(&days, &shown);
                self.holder.append(&built.widget);
                let to = self.scrolled.get().unwrap_or_else(|| f64::from(7 * 48 - 6));
                // There is nowhere to scroll to until the view has been laid out.
                built.scroll.add_tick_callback(move |scroll, _| {
                    let hours = scroll.vadjustment();
                    if hours.upper() <= hours.page_size() {
                        return glib::ControlFlow::Continue;
                    }
                    hours.set_value(to);
                    glib::ControlFlow::Break
                });
                *self.scroll.borrow_mut() = Some(built.scroll);
                *self.lines.borrow_mut() = built.lines;
            }
        }
    }

    fn answer(self: &Rc<Self>, ask: Ask) {
        match ask {
            Ask::Open(occurrence) => self.open_event(&occurrence),
            Ask::New(day, minute) => {
                self.date.set(day);
                self.new_event(day, minute);
            }
            Ask::Select(day) => {
                // Redrawing replaces the cell, which would lose the second click of a double one.
                if day != self.date.get() {
                    let weak = Rc::downgrade(self);
                    let wait = gtk::Settings::default().map_or(400, |s| s.gtk_double_click_time());
                    self.date.set(day);
                    let wait = std::time::Duration::from_millis(wait.max(0) as u64);
                    glib::timeout_add_local_once(wait, move || {
                        if let Some(this) = weak.upgrade() {
                            if this.window.visible_dialog().is_none() {
                                this.render();
                            }
                        }
                    });
                }
            }
            Ask::Point(day) => self.date.set(day),
            Ask::ShowDay(day) => {
                self.date.set(day);
                if let Some(action) = self.window.lookup_action("view") {
                    action
                        .downcast_ref::<gio::SimpleAction>()
                        .into_iter()
                        .for_each(|a| a.set_state(&"day".to_variant()));
                }
                self.set_mode(Mode::Day);
            }
        }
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
                let snapshot = eds.snapshot(Kind::Events)?;
                Ok((eds, snapshot))
            },
            move |result| {
                let Some(this) = weak.upgrade() else { return };
                match result {
                    Ok((eds, snapshot)) => this.loaded(eds, snapshot),
                    Err(error) => nodalix_ui::notice(
                        &this.window,
                        tr,
                        tr("Can't read your calendars"),
                        &error.0,
                    ),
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
        let events = snapshot
            .objects
            .iter()
            .flat_map(|(uid, objects)| event::group(uid, objects))
            .collect();
        *self.events.borrow_mut() = events;
        self.colors
            .load_from_string(&color_rules(&snapshot.sources));
        if !snapshot.errors.is_empty() {
            self.title
                .set_tooltip_text(Some(&snapshot.errors.join("\n")));
        }
        *self.calendars.borrow_mut() = snapshot;
        self.show_calendars();
        self.render();
        self.import_waiting();
    }

    fn show_calendars(self: &Rc<Self>) {
        while let Some(row) = self.list.row_at_index(0) {
            self.list.remove(&row);
        }
        for source in &self.calendars.borrow().sources {
            let check = gtk::CheckButton::new();
            check.set_active(source.shown);
            let name = gtk::Label::new(Some(&source.name));
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            name.set_width_chars(8);
            let line = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            line.append(&nodalix_ui::color_dot(&source.color, 12));
            line.append(&name);
            if !source.account.is_empty() {
                line.set_tooltip_text(Some(&source.account));
            }
            check.set_child(Some(&line));
            check.set_hexpand(true);
            let weak = Rc::downgrade(self);
            let changed = source.clone();
            check.connect_toggled(move |check| {
                let Some(this) = weak.upgrade() else { return };
                let (source, shown) = (changed.clone(), check.is_active());
                this.write(move |eds| eds.set_shown(Kind::Events, &source, shown));
            });
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 4);
            row.append(&check);
            if source.removable {
                let edit = nodalix_ui::icon_button("document-edit-symbolic", tr("Edit calendar"));
                edit.add_css_class("flat");
                let weak = Rc::downgrade(self);
                let source = source.clone();
                edit.connect_clicked(move |_| {
                    if let Some(this) = weak.upgrade() {
                        this.edit_calendar(&source);
                    }
                });
                row.append(&edit);
            }
            let holder = gtk::ListBoxRow::new();
            holder.set_activatable(false);
            holder.set_child(Some(&row));
            self.list.append(&holder);
        }
    }

    // ----- writing --------------------------------------------------------------------------

    fn write(&self, work: impl FnOnce(&Eds) -> Result<(), Error> + Send + 'static) {
        let Some(eds) = self.eds.borrow().clone() else {
            return;
        };
        let window = self.window.clone();
        background(
            move || work(&eds),
            move |result| {
                if let Err(error) = result {
                    nodalix_ui::notice(&window, tr, tr("Can't save the change"), &error.0);
                }
            },
        );
    }

    fn writable(&self) -> Vec<Source> {
        let calendars = self.calendars.borrow();
        calendars
            .sources
            .iter()
            .filter(|s| calendars.writable.contains(&s.uid))
            .cloned()
            .collect()
    }

    /// Where new events go: where the last one went, else the calendar that syncs with iCloud,
    /// else the personal one, else any.
    fn home_calendar(&self) -> Option<String> {
        let writable = self.writable();
        let last = self.settings.text("calendar").unwrap_or_default();
        let preferred = [last.as_str(), "nodalix-calendar", "system-calendar"];
        let found = preferred
            .into_iter()
            .find_map(|uid| writable.iter().find(|s| s.uid == uid))
            .or_else(|| writable.first())
            .map(|s| s.uid.clone());
        found
    }

    fn new_event(self: &Rc<Self>, day: Date, minute: Option<u16>) {
        let Some(home) = self.home_calendar() else {
            nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't add an event"),
                tr("There is no calendar here that can be written to."),
            );
            return;
        };
        // An event made without clicking a time starts at nine.
        let draft = Draft::new(day, Some(minute.unwrap_or(9 * 60)));
        let weak = Rc::downgrade(self);
        editor::edit(
            &self.window,
            &draft,
            &home,
            &self.writable(),
            false,
            move |answer| {
                let (Some(this), Answer::Save(draft, calendar)) = (weak.upgrade(), answer) else {
                    return;
                };
                this.settings.set_text("calendar", &calendar);
                this.date.set(draft.start);
                let component = event::create(&draft, &local()).serialize();
                this.write(move |eds| eds.create(Kind::Events, &calendar, &component));
            },
        );
    }

    /// Adds the event the typed line stands for, and shows its day.
    fn add_typed(self: &Rc<Self>) {
        let text = self.add.text().trim().to_string();
        if text.is_empty() {
            return;
        }
        let Some(home) = self.home_calendar() else {
            nodalix_ui::notice(
                &self.window,
                tr,
                tr("Can't add an event"),
                tr("There is no calendar here that can be written to."),
            );
            return;
        };
        let draft = Draft::quick(&text, today(), self.date.get());
        let component = event::create(&draft, &local()).serialize();
        self.add.set_text("");
        self.go(draft.start);
        self.write(move |eds| eds.create(Kind::Events, &home, &component));
    }

    fn open_event(self: &Rc<Self>, occurrence: &Occurrence) {
        let found = self
            .events
            .borrow()
            .iter()
            .find(|e| e.calendar == occurrence.calendar && e.uid == occurrence.uid)
            .cloned();
        let Some(event) = found else { return };
        let Some(draft) = event.draft(occurrence) else {
            return;
        };
        if !self.calendars.borrow().writable.contains(&event.calendar) {
            let mut text = vec![nodalix_ui::dates::short_date((
                occurrence.first.year,
                i32::from(occurrence.first.month),
                i32::from(occurrence.first.day),
            ))];
            text.extend(
                [draft.location, draft.notes]
                    .into_iter()
                    .filter(|s| !s.is_empty()),
            );
            text.push(tr("This calendar can only be read.").to_string());
            nodalix_ui::notice(&self.window, tr, &draft.summary, &text.join("\n"));
            return;
        }
        let weak = Rc::downgrade(self);
        let calendar = event.calendar.clone();
        let occurrence = occurrence.clone();
        editor::edit(
            &self.window,
            &draft,
            &calendar,
            &self.writable(),
            true,
            move |answer| {
                if let Some(this) = weak.upgrade() {
                    this.change(event.clone(), occurrence.clone(), answer);
                }
            },
        );
    }

    /// Carries out what the editor answered, asking first which occurrences of a series.
    fn change(self: &Rc<Self>, event: Event, occurrence: Occurrence, answer: Answer) {
        if !occurrence.recurring {
            self.apply(&event, &occurrence, answer, false);
            return;
        }
        // A change of how it repeats can only be meant for all of them.
        if let Answer::Save(draft, _) = &answer {
            if event
                .draft(&occurrence)
                .is_some_and(|before| before.repeat != draft.repeat)
            {
                self.apply(&event, &occurrence, answer, false);
                return;
            }
        }
        let body = if matches!(answer, Answer::Delete) {
            tr("Delete only this one, or every one?")
        } else {
            tr("Change only this one, or every one?")
        };
        let dialog = ndl::AlertDialog::new(Some(tr("This event repeats")), Some(body));
        dialog.add_response("cancel", tr("Cancel"));
        dialog.add_response("all", tr("All events"));
        dialog.add_response("one", tr("Only this one"));
        dialog.set_response_appearance("one", ndl::ResponseAppearance::Suggested);
        dialog.set_close_response("cancel");
        let keep = RefCell::new(Some(dialog.clone()));
        let answer = RefCell::new(Some(answer));
        let weak = Rc::downgrade(self);
        dialog.connect_response(None, move |_, id| {
            keep.borrow_mut().take();
            let (Some(this), Some(answer)) = (weak.upgrade(), answer.borrow_mut().take()) else {
                return;
            };
            if id != "cancel" {
                this.apply(&event, &occurrence, answer, id == "one");
            }
        });
        dialog.present(Some(&self.window));
    }

    fn apply(&self, event: &Event, occurrence: &Occurrence, answer: Answer, one: bool) {
        let from = event.calendar.clone();
        let uid = event.uid.clone();
        let zone = local();
        match answer {
            Answer::Delete => {
                let rid = if one {
                    occurrence.rid.clone()
                } else {
                    String::new()
                };
                self.write(move |eds| eds.remove(Kind::Events, &from, &uid, &rid));
            }
            Answer::Save(draft, to) => {
                if one {
                    if let Some(changed) = event::edit_one(event, occurrence, &draft, &zone) {
                        let changed = changed.serialize();
                        self.write(move |eds| eds.modify(Kind::Events, &from, &changed, true));
                    }
                    return;
                }
                let Some(master) = event::edit_all(event, occurrence, &draft, &zone) else {
                    return;
                };
                let master = master.serialize();
                // Changed occurrences are tied to the old times: a new schedule drops them.
                let before = event.draft(occurrence);
                let rescheduled = before.is_some_and(|b| {
                    (b.start, b.start_minute, b.all_day, b.repeat)
                        != (draft.start, draft.start_minute, draft.all_day, draft.repeat)
                });
                let overrides: Vec<(String, String)> = event
                    .overrides
                    .iter()
                    .filter_map(|c| Some((c.get("RECURRENCE-ID")?.value.clone(), c.serialize())))
                    .collect();
                if to != from {
                    self.settings.set_text("calendar", &to);
                    self.write(move |eds| {
                        // Added there before it is taken from here, so that a failure loses nothing.
                        eds.create(Kind::Events, &to, &master)?;
                        if !rescheduled {
                            for (_, changed) in &overrides {
                                eds.modify(Kind::Events, &to, changed, true)?;
                            }
                        }
                        eds.remove(Kind::Events, &from, &uid, "")
                    });
                    return;
                }
                self.write(move |eds| {
                    if rescheduled {
                        for (rid, _) in &overrides {
                            eds.remove(Kind::Events, &from, &uid, rid)?;
                        }
                    }
                    eds.modify(Kind::Events, &from, &master, false)
                });
            }
        }
    }

    // ----- calendars ------------------------------------------------------------------------

    fn new_calendar(self: &Rc<Self>) {
        let (colors, color) = nodalix_ui::color_picker(nodalix_ui::COLORS[0]);
        let weak = Rc::downgrade(self);
        nodalix_ui::ask_text(
            &self.window,
            tr("New calendar"),
            "",
            tr("Cancel"),
            tr("Create"),
            Some(colors.upcast_ref()),
            move |name| {
                if let Some(this) = weak.upgrade() {
                    let color = color.borrow().clone();
                    this.write(move |eds| {
                        eds.create_source(Kind::Events, &name, &color).map(|_| ())
                    });
                }
            },
        );
    }

    fn edit_calendar(self: &Rc<Self>, source: &Source) {
        let (colors, color) = nodalix_ui::color_picker(&source.color);
        let extra = gtk::Box::new(gtk::Orientation::Vertical, 10);
        extra.append(&colors);
        let delete = gtk::Button::with_label(tr("Delete calendar"));
        delete.add_css_class("destructive-action");
        delete.set_halign(gtk::Align::Center);
        extra.append(&delete);
        let weak = Rc::downgrade(self);
        let target = source.clone();
        delete.connect_clicked(move |button| {
            let Some(this) = weak.upgrade() else { return };
            // Close the rename dialog first.
            if let Some(dialog) = this.window.visible_dialog() {
                dialog.close();
            }
            button.set_sensitive(false);
            let weak = weak.clone();
            let target = target.clone();
            nodalix_ui::confirm(
                &this.window,
                &format!("{} “{}”?", tr("Delete calendar"), target.name),
                tr("The calendar and its events are deleted."),
                tr("Cancel"),
                tr("Delete"),
                move || {
                    if let Some(this) = weak.upgrade() {
                        let target = target.clone();
                        this.write(move |eds| eds.remove_source(&target));
                    }
                },
            );
        });
        let weak = Rc::downgrade(self);
        let source = source.clone();
        let name = source.name.clone();
        nodalix_ui::ask_text(
            &self.window,
            tr("Edit calendar"),
            &name,
            tr("Cancel"),
            tr("Save"),
            Some(extra.upcast_ref()),
            move |name| {
                if let Some(this) = weak.upgrade() {
                    let (source, color) = (source.clone(), color.borrow().clone());
                    this.write(move |eds| {
                        eds.set_name_and_color(Kind::Events, &source, &name, &color)
                    });
                }
            },
        );
    }

    // ----- importing ------------------------------------------------------------------------

    fn import_waiting(self: &Rc<Self>) {
        let waiting = std::mem::take(&mut *self.waiting.borrow_mut());
        for argument in waiting {
            self.import(&argument);
        }
    }

    fn import(self: &Rc<Self>, argument: &str) {
        let file = gio::File::for_commandline_arg(argument);
        let components = read_events(&file);
        let components = match components {
            Ok(found) if !found.is_empty() => found,
            Ok(_) => {
                nodalix_ui::notice(
                    &self.window,
                    tr,
                    tr("Can't read this file"),
                    tr("It has no events."),
                );
                return;
            }
            Err(error) => {
                nodalix_ui::notice(&self.window, tr, tr("Can't read this file"), &error);
                return;
            }
        };
        let Some(home) = self.home_calendar() else {
            return;
        };
        let name = self
            .calendars
            .borrow()
            .source(&home)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let weak = Rc::downgrade(self);
        let body = format!(
            "{} {}\n{}: {name}",
            tr("Events in the file:"),
            components.len(),
            tr("Calendar")
        );
        nodalix_ui::confirm(
            &self.window,
            tr("Add its events to the calendar?"),
            &body,
            tr("Cancel"),
            tr("Add"),
            move || {
                if let Some(this) = weak.upgrade() {
                    let (home, components) = (home.clone(), components.clone());
                    this.write(move |eds| {
                        components
                            .iter()
                            .try_for_each(|c| eds.create(Kind::Events, &home, c))
                    });
                }
            },
        );
    }
}

/// The events of an `.ics` file, without the occurrences that only change another one.
fn read_events(file: &gio::File) -> Result<Vec<String>, String> {
    let info = file
        .query_info(
            "standard::size",
            gio::FileQueryInfoFlags::NONE,
            gio::Cancellable::NONE,
        )
        .map_err(|e| e.message().to_string())?;
    if u64::try_from(info.size()).unwrap_or(u64::MAX) > IMPORT_LIMIT {
        return Err(tr("Can't read this file").to_string());
    }
    let (bytes, _) = file
        .load_contents(gio::Cancellable::NONE)
        .map_err(|e| e.message().to_string())?;
    let text = String::from_utf8_lossy(&bytes);
    let mut found = Vec::new();
    if let Some(tree) = ical::parse(&text) {
        tree.into_all("VEVENT", &mut found);
    }
    Ok(found
        .into_iter()
        .filter(|c| c.get("RECURRENCE-ID").is_none())
        .map(|c| c.serialize())
        .collect())
}

/// What a search found, oldest first.
fn results(found: Vec<Occurrence>, shown: &Shown) -> gtk::Widget {
    if found.is_empty() {
        let empty = gtk::Label::new(Some(tr("No events found.")));
        empty.add_css_class("dim-label");
        empty.set_vexpand(true);
        return empty.upcast();
    }
    let list = gtk::ListBox::new();
    list.add_css_class("calendar-results");
    list.set_selection_mode(gtk::SelectionMode::None);
    // A long series would fill the list with itself.
    for occurrence in found.iter().take(300) {
        let day = occurrence.first;
        let date = gtk::Label::new(Some(&nodalix_ui::dates::short_date((
            day.year,
            i32::from(day.month),
            i32::from(day.day),
        ))));
        date.set_width_chars(12);
        date.set_xalign(0.0);
        date.add_css_class("dim-label");
        let line = gtk::Box::new(gtk::Orientation::Horizontal, 12);
        line.append(&date);
        let event = chip(occurrence, shown);
        event.set_hexpand(true);
        line.append(&event);
        let row = gtk::ListBoxRow::new();
        row.set_activatable(false);
        row.set_child(Some(&line));
        list.append(&row);
    }
    let scroll = gtk::ScrolledWindow::new();
    scroll.set_vexpand(true);
    scroll.set_child(Some(&list));
    scroll.upcast()
}
