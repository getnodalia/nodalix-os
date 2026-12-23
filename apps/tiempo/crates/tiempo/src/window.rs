//! The window: the places on the left, the forecast of the chosen one on the right.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::time::Duration;

use ndl::gtk::{self, gio, glib, prelude::*};
use nodalia_gtk as ndl;
use nodalix_online::location::{self, Accuracy};
use nodalix_online::places::{self, Place, Problem};
use nodalix_online::{encode, services, Client, Rules};
use nodalix_ui::{action, spanish, Settings};
use tiempo_core::units::Units;
use tiempo_core::{sky, Forecast, Sun};

use crate::views::{self, clock, Page};
use crate::{APP_ID, ICON};

const FORECAST: Rules = Rules {
    fresh: Duration::from_secs(30 * 60),
    gap: Duration::from_millis(100),
};
const SUN: Rules = Rules {
    fresh: Duration::from_secs(24 * 3600),
    gap: Duration::from_millis(100),
};
/// The name of the row for wherever the computer is, among the places' lines.
const HERE: &str = "here";

/// What is known of one place.
#[derive(Default)]
struct State {
    forecast: Option<Forecast>,
    sun: Option<Sun>,
    stale: bool,
    problem: Option<&'static str>,
}

pub struct Window {
    window: ndl::ApplicationWindow,
    client: Client,
    settings: Settings,
    units: Cell<Units>,
    places: RefCell<Vec<Place>>,
    /// Where the computer was last found, if the person asked for it.
    here: RefCell<Option<Place>>,
    /// [`HERE`] or the line of a place.
    selected: RefCell<String>,
    states: RefCell<HashMap<String, State>>,
    zones: RefCell<HashMap<String, glib::TimeZone>>,
    title: ndl::WindowTitle,
    sidebar: gtk::ListBox,
    side: gtk::ScrolledWindow,
    page: gtk::Box,
    search: gtk::Entry,
    results: gtk::ListBox,
    found: RefCell<Vec<Place>>,
    note: gtk::Label,
    popover: gtk::Popover,
    /// Said in the page while there is something to say instead of a forecast.
    message: RefCell<Option<&'static str>>,
    building: Cell<bool>,
}

impl nodalix_ui::AppWindow for Window {
    fn window(&self) -> &ndl::ApplicationWindow {
        &self.window
    }
}

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

fn language() -> &'static str {
    if spanish() {
        "es"
    } else {
        "en"
    }
}

fn locale() -> String {
    ["LC_ALL", "LC_MEASUREMENT", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(crate::i18n::tr("Weather")));
        window.set_default_size(860, 700);
        window.set_size_request(560, 420);
        window.set_icon_name(Some(ICON));
        let settings = Settings::open("weather");
        let places: Vec<Place> = settings
            .list("places")
            .iter()
            .filter_map(|l| Place::from_line(l))
            .collect();
        let here = settings.text("here").and_then(|l| Place::from_line(&l));
        let selected = settings.text("selected").unwrap_or_default();
        let units = match settings.text("units").as_deref() {
            Some("imperial") => Units::Imperial,
            Some("metric") => Units::Metric,
            _ => Units::of_locale(&locale()),
        };
        let this = Rc::new(Self {
            window,
            client: Client::new("Weather"),
            settings,
            units: Cell::new(units),
            places: RefCell::new(places),
            here: RefCell::new(here),
            selected: RefCell::new(selected),
            states: RefCell::default(),
            zones: RefCell::default(),
            title: ndl::WindowTitle::new(crate::i18n::tr("Weather"), ""),
            sidebar: gtk::ListBox::new(),
            side: gtk::ScrolledWindow::new(),
            page: gtk::Box::new(gtk::Orientation::Vertical, 14),
            search: gtk::Entry::new(),
            results: gtk::ListBox::new(),
            found: RefCell::default(),
            note: gtk::Label::new(None),
            popover: gtk::Popover::new(),
            message: RefCell::new(None),
            building: Cell::new(false),
        });
        this.build();
        this.keep_selection_valid();
        this.fill_sidebar();
        this.show();
        this.load();
        if this.here.borrow().is_some() {
            this.find_me(false);
        }
        // "Now" moves on with the clock, and a forecast goes stale; the client only asks the
        // server again once it has.
        let weak = Rc::downgrade(&this);
        glib::timeout_add_seconds_local(300, move || match weak.upgrade() {
            Some(this) => {
                this.load();
                this.show();
                glib::ControlFlow::Continue
            }
            None => glib::ControlFlow::Break,
        });
        this
    }

    fn build(self: &Rc<Self>) {
        let tr = crate::i18n::tr;
        let header = ndl::HeaderBar::new();
        header.set_title_widget(Some(&self.title));

        // The search for a new place drops from the header's "+".
        self.search
            .set_placeholder_text(Some(tr("Search a town or city")));
        self.search
            .set_primary_icon_name(Some("system-search-symbolic"));
        self.results.set_selection_mode(gtk::SelectionMode::None);
        self.note.set_wrap(true);
        self.note.set_max_width_chars(32);
        self.note.set_label(tr("Press Enter to search"));
        self.note.add_css_class("weather-secondary");
        let found = gtk::ScrolledWindow::new();
        found.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        found.set_propagate_natural_height(true);
        found.set_max_content_height(320);
        found.set_child(Some(&self.results));
        let credit = gtk::Label::new(Some(places::CREDIT));
        credit.add_css_class("weather-credit");
        let inside = gtk::Box::new(gtk::Orientation::Vertical, 8);
        inside.set_size_request(300, -1);
        inside.append(&self.search);
        inside.append(&self.note);
        inside.append(&found);
        inside.append(&credit);
        self.popover.set_child(Some(&inside));
        let add = gtk::MenuButton::new();
        add.set_icon_name("list-add-symbolic");
        add.set_tooltip_text(Some(tr("Add a place")));
        add.update_property(&[gtk::accessible::Property::Label(tr("Add a place"))]);
        add.set_popover(Some(&self.popover));
        header.pack_start(&add);
        let weak = Rc::downgrade(self);
        self.search.connect_activate(move |_| {
            if let Some(this) = weak.upgrade() {
                this.look_up();
            }
        });
        let weak = Rc::downgrade(self);
        self.results.connect_row_activated(move |_, row| {
            let Some(this) = weak.upgrade() else { return };
            let place = usize::try_from(row.index())
                .ok()
                .and_then(|i| this.found.borrow().get(i).cloned());
            if let Some(place) = place {
                this.popover.popdown();
                this.add(place);
            }
        });

        let menu = nodalix_ui::menu_button(&[
            &[
                (tr("Use my location"), "win.here", "find-location-symbolic"),
                (tr("Remove this place"), "win.remove", "user-trash-symbolic"),
            ],
            &[
                (
                    tr("Fahrenheit and miles"),
                    "win.imperial",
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

        self.sidebar.add_css_class("navigation-sidebar");
        self.sidebar.set_selection_mode(gtk::SelectionMode::Single);
        let weak = Rc::downgrade(self);
        self.sidebar.connect_row_selected(move |_, row| {
            let (Some(this), Some(row)) = (weak.upgrade(), row) else {
                return;
            };
            if !this.building.get() {
                this.select(row.widget_name().to_string());
            }
        });
        self.side
            .set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        self.side.set_child(Some(&self.sidebar));
        self.side.set_size_request(220, -1);
        self.side.set_hexpand(false);
        self.side.add_css_class("weather-sidebar");

        self.page.set_margin_top(20);
        self.page.set_margin_bottom(20);
        self.page.set_margin_start(20);
        self.page.set_margin_end(20);
        let clamp = ndl::Clamp::new();
        clamp.set_maximum_size(720);
        clamp.set_child(Some(&self.page));
        let scroll = gtk::ScrolledWindow::new();
        scroll.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        scroll.set_hexpand(true);
        scroll.set_child(Some(&clamp));

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&self.side);
        content.append(&scroll);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));
        self.actions(&add);
    }

    fn actions(self: &Rc<Self>, add: &gtk::MenuButton) {
        let button = add.clone();
        action(&self.window, self, "add", move |_| button.popup());
        action(&self.window, self, "here", |t| t.find_me(true));
        action(&self.window, self, "remove", |t| t.remove());
        action(&self.window, self, "refresh", |t| t.load());
        action(&self.window, self, "shortcuts", |t| {
            crate::i18n::shortcuts(&t.window)
        });
        action(&self.window, self, "about", |t| {
            crate::i18n::about(&t.window)
        });
        let imperial = gio::SimpleAction::new_stateful(
            "imperial",
            None,
            &(self.units.get() == Units::Imperial).to_variant(),
        );
        let weak = Rc::downgrade(self);
        imperial.connect_activate(move |action, _| {
            let Some(this) = weak.upgrade() else { return };
            let (units, name) = match this.units.get() {
                Units::Metric => (Units::Imperial, "imperial"),
                Units::Imperial => (Units::Metric, "metric"),
            };
            this.units.set(units);
            this.settings.set_text("units", name);
            action.set_state(&(units == Units::Imperial).to_variant());
            this.fill_sidebar();
            this.show();
        });
        self.window.add_action(&imperial);
    }

    // ----- places ---------------------------------------------------------------------------

    /// The rows of the sidebar: each with its key and its place.
    fn rows(&self) -> Vec<(String, Place)> {
        let here = self.here.borrow().clone().map(|p| (HERE.to_string(), p));
        here.into_iter()
            .chain(self.places.borrow().iter().map(|p| (p.line(), p.clone())))
            .collect()
    }

    fn current(&self) -> Option<Place> {
        let selected = self.selected.borrow();
        self.rows()
            .into_iter()
            .find(|(key, _)| *key == *selected)
            .map(|(_, place)| place)
    }

    fn keep_selection_valid(&self) {
        if self.current().is_none() {
            let first = self
                .rows()
                .first()
                .map_or_else(String::new, |r| r.0.clone());
            *self.selected.borrow_mut() = first;
        }
    }

    fn select(&self, key: String) {
        self.settings.set_text("selected", &key);
        *self.selected.borrow_mut() = key;
        self.show();
    }

    fn save_places(&self) {
        let lines: Vec<String> = self.places.borrow().iter().map(Place::line).collect();
        self.settings.set_list("places", &lines);
    }

    fn add(self: &Rc<Self>, place: Place) {
        let known = self
            .places
            .borrow()
            .iter()
            .find(|p| p.same_spot(&place))
            .map(Place::line);
        let key = known.unwrap_or_else(|| {
            let key = place.line();
            self.places.borrow_mut().push(place);
            self.save_places();
            key
        });
        self.message.borrow_mut().take();
        self.select(key);
        self.fill_sidebar();
        self.load();
    }

    fn remove(&self) {
        let selected = self.selected.borrow().clone();
        if selected == HERE {
            self.here.borrow_mut().take();
            self.settings.set_text("here", "");
        } else {
            self.places.borrow_mut().retain(|p| p.line() != selected);
            self.save_places();
        }
        self.states.borrow_mut().remove(&selected);
        self.keep_selection_valid();
        self.fill_sidebar();
        self.show();
    }

    /// Asks where the computer is. `asked` when the person did, and so wants to see it.
    fn find_me(self: &Rc<Self>, asked: bool) {
        if asked {
            *self.message.borrow_mut() = Some(crate::i18n::tr("Finding where you are…"));
            self.show();
        }
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let fix = location::locate(APP_ID, Accuracy::City).await;
            let Some(this) = weak.upgrade() else { return };
            let fix = match fix {
                Ok(fix) => fix,
                Err(error) => {
                    glib::g_message!("nodalix-weather", "location: {error}");
                    if asked {
                        *this.message.borrow_mut() = Some(crate::i18n::tr(
                            "Your location is not available. Turn on location services in Settings, under Privacy.",
                        ));
                        this.show();
                    }
                    return;
                }
            };
            let named = places::reverse(&this.client, fix.latitude, fix.longitude, 10, language())
                .await
                .ok()
                .flatten();
            let place = Place {
                name: named.as_ref().map_or_else(
                    || crate::i18n::tr("My location").to_string(),
                    |p| p.name.clone(),
                ),
                detail: named
                    .as_ref()
                    .map_or_else(String::new, |p| p.detail.clone()),
                latitude: fix.latitude,
                longitude: fix.longitude,
                country: named.map_or_else(String::new, |p| p.country),
            };
            this.settings.set_text("here", &place.line());
            *this.here.borrow_mut() = Some(place);
            this.message.borrow_mut().take();
            if asked {
                this.select(HERE.to_string());
            }
            this.keep_selection_valid();
            this.fill_sidebar();
            this.load();
            this.show();
        });
    }

    fn look_up(self: &Rc<Self>) {
        let query = self.search.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        self.note.set_label(crate::i18n::tr("Searching…"));
        self.note.set_visible(true);
        self.results.remove_all();
        self.found.borrow_mut().clear();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(this) = weak.upgrade() else { return };
            let found = places::search(&this.client, &query, language()).await;
            // Only the answer to what is written now.
            if this.search.text().trim() != query {
                return;
            }
            let found = match found {
                Ok(found) => found,
                Err(problem) => {
                    let text = match problem {
                        Problem::Off => crate::i18n::tr("The place search is switched off."),
                        Problem::Request(_) | Problem::Unreadable(_) => {
                            crate::i18n::tr("The place search can't be reached.")
                        }
                    };
                    this.note.set_label(text);
                    return;
                }
            };
            this.note.set_visible(found.is_empty());
            this.note.set_label(crate::i18n::tr("Nothing found."));
            this.results.remove_all();
            for place in &found {
                let row = gtk::Box::new(gtk::Orientation::Vertical, 0);
                row.add_css_class("weather-place");
                for (text, class) in [(&place.name, "body"), (&place.detail, "weather-secondary")] {
                    let line = gtk::Label::new(Some(text));
                    line.set_xalign(0.0);
                    line.set_ellipsize(gtk::pango::EllipsizeMode::End);
                    line.set_max_width_chars(36);
                    line.add_css_class(class);
                    row.append(&line);
                }
                this.results.append(&row);
            }
            *this.found.borrow_mut() = found;
        });
    }

    // ----- reading --------------------------------------------------------------------------

    /// The clock of a place: where the computer is, the computer's own.
    fn zone(&self, key: &str, place: &Place) -> glib::TimeZone {
        if key == HERE {
            return glib::TimeZone::local();
        }
        self.zones
            .borrow_mut()
            .entry(key.to_string())
            .or_insert_with(|| {
                std::fs::read_to_string(tiempo_core::zones::TABLE)
                    .ok()
                    .and_then(|table| {
                        tiempo_core::zones::zone_for(
                            &table,
                            &place.country,
                            place.latitude,
                            place.longitude,
                        )
                    })
                    .and_then(|name| glib::TimeZone::from_identifier(Some(&name)))
                    .unwrap_or_else(glib::TimeZone::local)
            })
            .clone()
    }

    fn load(self: &Rc<Self>) {
        for (key, place) in self.rows() {
            let zone = self.zone(&key, &place);
            let weak = Rc::downgrade(self);
            glib::spawn_future_local(async move {
                let Some(this) = weak.upgrade() else { return };
                let state = this.fetch(&place, &zone).await;
                {
                    let mut states = this.states.borrow_mut();
                    let kept = states.entry(key.clone()).or_default();
                    // A failure does not take away what was already on screen.
                    if state.forecast.is_some() {
                        *kept = state;
                    } else {
                        kept.problem = state.problem;
                        kept.stale = kept.forecast.is_some();
                    }
                }
                this.fill_sidebar();
                if *this.selected.borrow() == key {
                    this.show();
                }
            });
        }
    }

    async fn fetch(&self, place: &Place, zone: &glib::TimeZone) -> State {
        let tr = crate::i18n::tr;
        let unreachable = tr("Can't get the forecast. Check your connection.");
        let Some(base) = services::address(services::WEATHER) else {
            return State {
                problem: Some(tr("The weather service is switched off.")),
                ..State::default()
            };
        };
        // MET asks for no more than four decimals.
        let spot = format!("lat={:.4}&lon={:.4}", place.latitude, place.longitude);
        let reply = match self.client.get(&format!("{base}?{spot}"), FORECAST).await {
            Ok(reply) => reply,
            Err(error) => {
                glib::g_message!("nodalix-weather", "forecast: {error}");
                return State {
                    problem: Some(unreachable),
                    ..State::default()
                };
            }
        };
        let forecast = match tiempo_core::parse(&reply.body) {
            Ok(forecast) => forecast,
            Err(error) => {
                glib::g_warning!("nodalix-weather", "forecast: {error}");
                return State {
                    problem: Some(unreachable),
                    ..State::default()
                };
            }
        };
        let mut state = State {
            forecast: Some(forecast),
            stale: reply.stale,
            ..State::default()
        };
        // Sunrise and sunset are a nicety: without them the forecast still stands.
        let today =
            glib::DateTime::now(zone).and_then(|d| Ok((d.format("%Y-%m-%d")?, d.format("%:z")?)));
        if let (Some(base), Ok((date, offset))) = (services::address(services::SUN), today) {
            let address = format!("{base}?{spot}&date={date}&offset={}", encode(&offset));
            if let Ok(reply) = self.client.get(&address, SUN).await {
                state.sun = tiempo_core::parse_sun(&reply.body).ok();
            }
        }
        state
    }

    // ----- showing --------------------------------------------------------------------------

    fn fill_sidebar(&self) {
        self.building.set(true);
        self.sidebar.remove_all();
        let rows = self.rows();
        let states = self.states.borrow();
        for (key, place) in &rows {
            let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
            row.add_css_class("weather-place");
            if key == HERE {
                let pin = gtk::Image::from_icon_name("find-location-symbolic");
                pin.set_tooltip_text(Some(crate::i18n::tr("My location")));
                row.append(&pin);
            }
            let name = gtk::Label::new(Some(&place.name));
            name.set_xalign(0.0);
            name.set_hexpand(true);
            name.set_ellipsize(gtk::pango::EllipsizeMode::End);
            row.append(&name);
            let moment = states
                .get(key)
                .and_then(|s| s.forecast.as_ref())
                .and_then(|f| f.now(now()));
            if let Some(moment) = moment {
                row.append(&views::picture(sky(moment.symbol()), 16));
                row.append(&gtk::Label::new(Some(
                    &self.units.get().degrees(moment.temperature),
                )));
            }
            let item = gtk::ListBoxRow::new();
            item.set_widget_name(key);
            item.set_child(Some(&row));
            self.sidebar.append(&item);
            if *key == *self.selected.borrow() {
                self.sidebar.select_row(Some(&item));
            }
        }
        self.side.set_visible(!rows.is_empty());
        self.building.set(false);
    }

    fn show(&self) {
        let tr = crate::i18n::tr;
        while let Some(child) = self.page.first_child() {
            self.page.remove(&child);
        }
        let current = self.current();
        if let Some(action) = self
            .window
            .lookup_action("remove")
            .and_then(|a| a.downcast::<gio::SimpleAction>().ok())
        {
            action.set_enabled(current.is_some());
        }
        self.title.set_title(
            current
                .as_ref()
                .map_or_else(|| tr("Weather"), |p| p.name.as_str()),
        );
        self.title.set_subtitle("");
        if let Some(message) = *self.message.borrow() {
            self.say(message);
            return;
        }
        let Some(place) = current else {
            self.welcome();
            return;
        };
        let key = self.selected.borrow().clone();
        let zone = self.zone(&key, &place);
        let states = self.states.borrow();
        let state = states.get(&key);
        let Some(forecast) = state.and_then(|s| s.forecast.as_ref()) else {
            let text = state.and_then(|s| s.problem).unwrap_or(tr("Loading…"));
            self.say(text);
            return;
        };
        let state_stale = state.is_some_and(|s| s.stale);
        let mut subtitle = format!("{} {}", tr("Updated"), clock(forecast.updated, &zone));
        // Far away, say what time it is there.
        let here = clock(now(), &glib::TimeZone::local());
        let there = clock(now(), &zone);
        if here != there {
            subtitle = format!("{} {there} · {subtitle}", tr("Local time"));
        }
        self.title.set_subtitle(&subtitle);
        Page {
            forecast,
            sun: state.and_then(|s| s.sun),
            zone: &zone,
            units: self.units.get(),
            stale: state_stale,
            now: now(),
        }
        .build(&self.page);
        if self.page.first_child().is_none() {
            let text = state.and_then(|s| s.problem).unwrap_or(tr("Loading…"));
            self.say(text);
            return;
        }
        let credit = gtk::Label::new(Some(&format!(
            "{}  ·  {}",
            tiempo_core::CREDIT,
            places::CREDIT
        )));
        credit.add_css_class("weather-credit");
        credit.set_wrap(true);
        self.page.append(&credit);
    }

    fn say(&self, text: &str) {
        let label = gtk::Label::new(Some(text));
        label.set_wrap(true);
        label.set_justify(gtk::Justification::Center);
        label.set_margin_top(80);
        label.add_css_class("weather-secondary");
        self.page.append(&label);
    }

    /// What is shown before there is any place: the two ways to a first one.
    fn welcome(&self) {
        let tr = crate::i18n::tr;
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 8);
        row.set_halign(gtk::Align::Center);
        let search = gtk::Button::with_label(tr("Add a place"));
        search.add_css_class("suggested-action");
        search.set_action_name(Some("win.add"));
        let here = gtk::Button::with_label(tr("Use my location"));
        here.set_action_name(Some("win.here"));
        row.append(&search);
        row.append(&here);
        let status = ndl::StatusPage::builder()
            .icon_name("weather-few-clouds-symbolic")
            .title(tr("No places yet"))
            .description(tr("Add a town or use your location to see the weather."))
            .build();
        status.set_child(Some(&row));
        status.set_margin_top(48);
        self.page.append(&status);
    }
}
