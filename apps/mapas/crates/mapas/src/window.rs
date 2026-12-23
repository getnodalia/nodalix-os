//! The window: search in the header, a panel of places or directions, and the map.

use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Duration;

use mapas_core::link::{self, Target};
use mapas_core::recent::remember;
use mapas_core::route::{self, Mode, Route};
use mapas_core::words;
use ndl::gtk::{self, gdk, glib, prelude::*};
use nodalia_gtk as ndl;
use nodalix_online::location::{self, Accuracy};
use nodalix_online::places::{self, Place, Problem};
use nodalix_online::{services, Client, Error, Rules};
use nodalix_ui::{action, icon_button, spanish, Settings};

use crate::i18n::tr;
use crate::map::{Map, Pin};
use crate::{APP_ID, ICON};

/// How many places looked at lately are kept.
const RECENT: usize = 8;

/// FOSSGIS asks for no more than one request a second.
const ROUTES: Rules = Rules {
    fresh: Duration::from_secs(3600),
    gap: Duration::from_millis(1100),
};

/// One end of a route.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    From,
    To,
}

/// What the panel is showing.
#[derive(Clone)]
enum Panel {
    Home,
    /// A search's answer; choosing fills the given end of the route, if any.
    Results(Option<End>, Vec<Place>),
    Place(Place),
    Directions,
}

#[derive(Default)]
struct Directions {
    /// `None` is where the computer is.
    from: Option<Place>,
    to: Option<Place>,
    mode: Mode,
    route: Option<Route>,
    /// Said instead of a route.
    note: Option<&'static str>,
}

pub struct Window {
    window: ndl::ApplicationWindow,
    client: Client,
    settings: Settings,
    map: Map,
    search: gtk::Entry,
    panel: gtk::Box,
    shown: RefCell<Panel>,
    saved: RefCell<Vec<Place>>,
    /// The places chosen lately, newest first.
    recent: RefCell<Vec<Place>>,
    directions: RefCell<Directions>,
    /// Where the computer was last found.
    me: Cell<Option<(f64, f64)>>,
    /// The number of the last route asked for; answers to older ones are dropped.
    asked: Cell<u64>,
}

impl nodalix_ui::AppWindow for Window {
    fn window(&self) -> &ndl::ApplicationWindow {
        &self.window
    }

    fn open(self: Rc<Self>, arguments: &[String]) {
        match arguments.first().and_then(|a| link::read(a)) {
            Some(Target::Point {
                latitude,
                longitude,
                zoom,
            }) => self.look_at(latitude, longitude, zoom.unwrap_or(16.0)),
            Some(Target::Search(words)) => {
                self.search.set_text(&words);
                self.look_up(None, words);
            }
            None => {}
        }
    }
}

fn language() -> &'static str {
    if spanish() {
        "es"
    } else {
        "en"
    }
}

/// The United States, Britain and a few others count road distances in miles.
fn imperial() -> bool {
    ["LC_ALL", "LC_MEASUREMENT", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .and_then(|l| {
            let country = l.split(['.', '@']).next()?.split_once('_')?.1.to_string();
            Some(matches!(country.as_str(), "US" | "GB" | "LR" | "MM"))
        })
        .unwrap_or(false)
}

fn distance(metres: f64) -> String {
    words::distance(metres, imperial(), spanish())
}

fn label(text: &str, class: &str) -> gtk::Label {
    let label = gtk::Label::new(Some(text));
    label.set_xalign(0.0);
    label.set_wrap(true);
    label.set_wrap_mode(gtk::pango::WrapMode::WordChar);
    label.add_css_class(class);
    label
}

fn block() -> gtk::Box {
    let block = gtk::Box::new(gtk::Orientation::Vertical, 8);
    block.add_css_class("maps-block");
    block
}

/// A list of places, or of anything with a title and a line under it.
fn list(rows: &[(String, String, Option<&str>)]) -> gtk::ListBox {
    let list = gtk::ListBox::new();
    list.set_selection_mode(gtk::SelectionMode::None);
    for (title, detail, icon) in rows {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 10);
        if let Some(icon) = icon {
            row.append(&gtk::Image::from_icon_name(icon));
        }
        let text = gtk::Box::new(gtk::Orientation::Vertical, 0);
        text.append(&label(title, "body"));
        if !detail.is_empty() {
            text.append(&label(detail, "maps-secondary"));
        }
        row.append(&text);
        list.append(&row);
    }
    list
}

impl Window {
    pub fn new(app: &gtk::Application) -> Rc<Self> {
        let window = ndl::ApplicationWindow::new(app);
        window.set_title(Some(tr("Maps")));
        window.set_default_size(1000, 700);
        window.set_size_request(640, 420);
        window.set_icon_name(Some(ICON));
        let settings = Settings::open("maps");
        let places = |key| {
            settings
                .list(key)
                .iter()
                .filter_map(|l| Place::from_line(l))
                .collect()
        };
        let (saved, recent) = (places("saved"), places("recent"));
        let mode = Mode::from_name(&settings.text("mode").unwrap_or_default());
        let this = Rc::new(Self {
            window,
            client: Client::new("Maps"),
            settings,
            map: Map::new(),
            search: gtk::Entry::new(),
            panel: gtk::Box::new(gtk::Orientation::Vertical, 0),
            shown: RefCell::new(Panel::Home),
            saved: RefCell::new(saved),
            recent: RefCell::new(recent),
            directions: RefCell::new(Directions {
                mode,
                ..Directions::default()
            }),
            me: Cell::new(None),
            asked: Cell::new(0),
        });
        this.build();
        // Where the map was left, or a wide view to begin with.
        let view = this.settings.text("view").and_then(|v| {
            let mut n = v.split(' ').map(|p| p.parse::<f64>().ok());
            Some((n.next()??, n.next()??, n.next()??))
        });
        let (latitude, longitude, zoom) = view.unwrap_or((40.0, -3.5, 5.5));
        this.map.place(latitude, longitude, zoom);
        this.show(Panel::Home);
        this
    }

    fn build(self: &Rc<Self>) {
        let header = ndl::HeaderBar::new();
        self.search.set_placeholder_text(Some(tr("Search places")));
        self.search
            .set_primary_icon_name(Some("system-search-symbolic"));
        self.search.set_width_chars(34);
        header.set_title_widget(Some(&self.search));
        let weak = Rc::downgrade(self);
        self.search.connect_activate(move |entry| {
            if let Some(this) = weak.upgrade() {
                let words = entry.text().trim().to_string();
                if !words.is_empty() {
                    this.look_up(None, words);
                }
            }
        });
        let here = icon_button("find-location-symbolic", tr("Show my location"));
        here.set_action_name(Some("win.here"));
        header.pack_start(&here);
        let route = gtk::Button::with_label(tr("Directions"));
        route.set_action_name(Some("win.route"));
        header.pack_start(&route);
        let menu = nodalix_ui::menu_button(&[
            &[(tr("Print…"), "win.print", "printer-symbolic")],
            &[
                (tr("Zoom in"), "win.zoom-in", "zoom-in-symbolic"),
                (tr("Zoom out"), "win.zoom-out", "zoom-out-symbolic"),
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

        let side = gtk::ScrolledWindow::new();
        side.set_policy(gtk::PolicyType::Never, gtk::PolicyType::Automatic);
        side.set_child(Some(&self.panel));
        side.set_size_request(300, -1);
        side.set_hexpand(false);
        side.add_css_class("maps-panel");

        let over = gtk::Overlay::new();
        over.set_child(Some(&self.map.widget));
        if !self.map.on {
            let off = gtk::Label::new(Some(tr("The map is switched off.")));
            over.add_overlay(&off);
        }
        // A right click, or a long press on a touch screen, asks what is there.
        let click = gtk::GestureClick::new();
        click.set_button(gdk::BUTTON_SECONDARY);
        let weak = Rc::downgrade(self);
        click.connect_pressed(move |_, _, x, y| {
            if let Some(this) = weak.upgrade() {
                this.what_is_at(x, y);
            }
        });
        self.map.widget.add_controller(click);
        let press = gtk::GestureLongPress::new();
        press.set_touch_only(true);
        let weak = Rc::downgrade(self);
        press.connect_pressed(move |_, x, y| {
            if let Some(this) = weak.upgrade() {
                this.what_is_at(x, y);
            }
        });
        self.map.widget.add_controller(press);

        let content = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        content.append(&side);
        content.append(&over);
        let toolbar = ndl::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.set_content(Some(&content));
        self.window.set_content(Some(&toolbar));

        let weak = Rc::downgrade(self);
        self.window.connect_close_request(move |_| {
            if let Some(this) = weak.upgrade() {
                if let Some((latitude, longitude, zoom)) = this.map.centre() {
                    this.settings
                        .set_text("view", &format!("{latitude:.5} {longitude:.5} {zoom:.2}"));
                }
            }
            glib::Propagation::Proceed
        });

        action(&self.window, self, "search", |t| {
            t.search.grab_focus();
        });
        action(&self.window, self, "here", |t| t.show_me());
        action(&self.window, self, "route", |t| t.directions_to(None));
        action(&self.window, self, "zoom-in", |t| t.map.zoom(1.0));
        action(&self.window, self, "zoom-out", |t| t.map.zoom(-1.0));
        action(&self.window, self, "back", |t| t.show(Panel::Home));
        action(&self.window, self, "print", |t| t.print_route());
        action(&self.window, self, "shortcuts", |t| {
            crate::i18n::shortcuts(&t.window)
        });
        action(&self.window, self, "about", |t| {
            crate::i18n::about(&t.window)
        });
    }

    // ----- the panel ------------------------------------------------------------------------

    fn show(self: &Rc<Self>, panel: Panel) {
        *self.shown.borrow_mut() = panel.clone();
        while let Some(child) = self.panel.first_child() {
            self.panel.remove(&child);
        }
        match panel {
            Panel::Home => self.home(),
            Panel::Results(end, found) => self.results(end, found),
            Panel::Place(place) => self.card(&place),
            Panel::Directions => self.route_panel(),
        }
        self.mark();
    }

    /// The pins and the line that go with what the panel shows.
    fn mark(&self) {
        let mut pins = Vec::new();
        let directions = self.directions.borrow();
        let mut line: &[(f64, f64)] = &[];
        match &*self.shown.borrow() {
            Panel::Place(place) => pins.push((Pin::Place, place.latitude, place.longitude)),
            Panel::Results(_, found) => {
                pins.extend(found.iter().map(|p| (Pin::Place, p.latitude, p.longitude)));
            }
            Panel::Directions => {
                if let Some(route) = &directions.route {
                    line = &route.line;
                }
                if let Some(from) = &directions.from {
                    pins.push((Pin::Spot, from.latitude, from.longitude));
                }
                if let Some(to) = &directions.to {
                    pins.push((Pin::Place, to.latitude, to.longitude));
                }
            }
            Panel::Home => {}
        }
        if let Some((latitude, longitude)) = self.me.get() {
            pins.push((Pin::Spot, latitude, longitude));
        }
        self.map.show_line(line);
        self.map.show_pins(&pins);
    }

    fn heading(self: &Rc<Self>, text: &str) -> gtk::Box {
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.add_css_class("maps-block");
        let back = icon_button("go-previous-symbolic", tr("Back"));
        back.add_css_class("flat");
        back.set_action_name(Some("win.back"));
        row.append(&back);
        let title = label(text, "heading");
        title.set_hexpand(true);
        row.append(&title);
        row
    }

    /// A list of places that, chosen, do `then`.
    fn place_list(
        self: &Rc<Self>,
        found: Vec<Place>,
        icon: Option<&str>,
        then: impl Fn(&Rc<Self>, Place) + 'static,
    ) -> gtk::ListBox {
        let rows: Vec<_> = found
            .iter()
            .map(|p| (p.name.clone(), p.detail.clone(), icon))
            .collect();
        let list = list(&rows);
        let weak = Rc::downgrade(self);
        list.connect_row_activated(move |_, row| {
            let Some(this) = weak.upgrade() else { return };
            let place = usize::try_from(row.index())
                .ok()
                .and_then(|i| found.get(i).cloned());
            if let Some(place) = place {
                then(&this, place);
            }
        });
        list
    }

    fn home(self: &Rc<Self>) {
        let saved = self.saved.borrow().clone();
        // What is saved is already there.
        let mut recent = self.recent.borrow().clone();
        recent.retain(|p| !saved.iter().any(|s| s.same_spot(p)));
        if saved.is_empty() && recent.is_empty() {
            let hint = block();
            hint.append(&label(
                tr("Search for a place, or right-click the map to see what is there."),
                "maps-secondary",
            ));
            self.panel.append(&hint);
            return;
        }
        if !saved.is_empty() {
            let title = block();
            title.append(&label(tr("Saved places"), "heading"));
            self.panel.append(&title);
            self.panel.append(
                &self.place_list(saved, Some("starred-symbolic"), |this, place| {
                    this.choose(place)
                }),
            );
        }
        if !recent.is_empty() {
            let title = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            title.add_css_class("maps-block");
            let heading = label(tr("Recent"), "heading");
            heading.set_hexpand(true);
            title.append(&heading);
            let clear = gtk::Button::with_label(tr("Clear list"));
            clear.add_css_class("flat");
            let weak = Rc::downgrade(self);
            clear.connect_clicked(move |_| {
                let Some(this) = weak.upgrade() else { return };
                this.recent.borrow_mut().clear();
                this.settings.set_list("recent", &[]);
                this.show(Panel::Home);
            });
            title.append(&clear);
            self.panel.append(&title);
            self.panel.append(&self.place_list(
                recent,
                Some("document-open-recent-symbolic"),
                |this, place| this.choose(place),
            ));
        }
    }

    fn results(self: &Rc<Self>, end: Option<End>, found: Vec<Place>) {
        let title = match end {
            None => tr("Results"),
            Some(End::From) => tr("Choose the start"),
            Some(End::To) => tr("Choose the destination"),
        };
        self.panel.append(&self.heading(title));
        self.panel
            .append(&self.place_list(found, None, move |this, place| match end {
                None => this.choose(place),
                Some(end) => this.set_end(end, Some(place)),
            }));
        let credit = label(places::CREDIT, "maps-credit");
        self.panel.append(&credit);
    }

    fn card(self: &Rc<Self>, place: &Place) {
        self.panel.append(&self.heading(&place.name));
        let body = block();
        if !place.detail.is_empty() {
            body.append(&label(&place.detail, "body"));
        }
        let coordinates = label(
            &format!("{:.5}, {:.5}", place.latitude, place.longitude),
            "maps-secondary",
        );
        coordinates.set_selectable(true);
        body.append(&coordinates);

        let route = gtk::Button::with_label(tr("Directions"));
        route.add_css_class("suggested-action");
        let weak = Rc::downgrade(self);
        let to = place.clone();
        route.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.directions_to(Some(to.clone()));
            }
        });
        body.append(&route);

        let kept = self.saved.borrow().iter().any(|p| p.same_spot(place));
        let save = gtk::Button::with_label(if kept {
            tr("Remove from saved")
        } else {
            tr("Save place")
        });
        let weak = Rc::downgrade(self);
        let which = place.clone();
        save.connect_clicked(move |_| {
            if let Some(this) = weak.upgrade() {
                this.toggle_saved(&which);
            }
        });
        body.append(&save);

        let copy = gtk::Button::with_label(tr("Copy link"));
        let address = link::web(place.latitude, place.longitude);
        copy.connect_clicked(move |button| button.clipboard().set_text(&address));
        body.append(&copy);
        self.panel.append(&body);
        self.panel.append(&label(places::CREDIT, "maps-credit"));
    }

    fn route_panel(self: &Rc<Self>) {
        self.panel.append(&self.heading(tr("Directions")));
        let directions = self.directions.borrow();
        let body = block();
        for (end, hint, place, empty) in [
            (End::From, tr("From"), &directions.from, tr("My location")),
            (End::To, tr("To"), &directions.to, tr("To")),
        ] {
            let entry = gtk::Entry::new();
            entry.set_placeholder_text(Some(empty));
            entry.set_tooltip_text(Some(hint));
            entry.update_property(&[gtk::accessible::Property::Label(hint)]);
            entry.set_primary_icon_name(Some(match end {
                End::From => "find-location-symbolic",
                End::To => "mark-location-symbolic",
            }));
            if let Some(place) = place {
                entry.set_text(&place.name);
            }
            let weak = Rc::downgrade(self);
            entry.connect_activate(move |entry| {
                let Some(this) = weak.upgrade() else { return };
                let words = entry.text().trim().to_string();
                if words.is_empty() {
                    this.set_end(end, None);
                } else {
                    this.look_up(Some(end), words);
                }
            });
            body.append(&entry);
        }
        let modes = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        modes.add_css_class("linked");
        modes.set_homogeneous(true);
        let mut group: Option<gtk::ToggleButton> = None;
        for mode in Mode::ALL {
            let name = match mode {
                Mode::Car => tr("By car"),
                Mode::Bike => tr("By bike"),
                Mode::Foot => tr("On foot"),
            };
            let button = gtk::ToggleButton::with_label(name);
            button.set_group(group.as_ref());
            button.set_active(mode == directions.mode);
            let weak = Rc::downgrade(self);
            button.connect_toggled(move |b| {
                let (true, Some(this)) = (b.is_active(), weak.upgrade()) else {
                    return;
                };
                if this.directions.borrow().mode != mode {
                    this.directions.borrow_mut().mode = mode;
                    this.settings.set_text("mode", mode.name());
                    this.find_route();
                }
            });
            modes.append(&button);
            group.get_or_insert(button);
        }
        body.append(&modes);
        let swap = gtk::Button::with_label(tr("Swap"));
        // My location can only be a start.
        swap.set_sensitive(directions.from.is_some() && directions.to.is_some());
        let weak = Rc::downgrade(self);
        swap.connect_clicked(move |_| {
            let Some(this) = weak.upgrade() else { return };
            {
                let mut d = this.directions.borrow_mut();
                let d = &mut *d;
                std::mem::swap(&mut d.from, &mut d.to);
            }
            this.find_route();
        });
        body.append(&swap);
        self.panel.append(&body);

        if let Some(note) = directions.note {
            let said = block();
            said.append(&label(note, "maps-secondary"));
            self.panel.append(&said);
        } else if let Some(route) = &directions.route {
            let total = block();
            total.append(&label(&words::duration(route.duration), "title-2"));
            total.append(&label(&distance(route.distance), "maps-secondary"));
            let take = gtk::Box::new(gtk::Orientation::Horizontal, 6);
            take.set_homogeneous(true);
            let copy = gtk::Button::with_label(tr("Copy directions"));
            let weak = Rc::downgrade(self);
            copy.connect_clicked(move |button| {
                if let Some(text) = weak.upgrade().and_then(|this| this.itinerary()) {
                    button.clipboard().set_text(&text);
                }
            });
            take.append(&copy);
            let print = gtk::Button::with_label(tr("Print…"));
            print.set_action_name(Some("win.print"));
            take.append(&print);
            total.append(&take);
            self.panel.append(&total);
            let rows: Vec<_> = route
                .steps
                .iter()
                .map(|step| {
                    let far = if step.distance > 0.0 {
                        distance(step.distance)
                    } else {
                        String::new()
                    };
                    (words::instruction(step, spanish()), far, None)
                })
                .collect();
            let steps = list(&rows);
            let points: Vec<(f64, f64)> = route.steps.iter().map(|s| s.at).collect();
            let weak = Rc::downgrade(self);
            steps.connect_row_activated(move |_, row| {
                let Some(this) = weak.upgrade() else { return };
                let at = usize::try_from(row.index())
                    .ok()
                    .and_then(|i| points.get(i));
                if let Some(&(latitude, longitude)) = at {
                    this.map.go(latitude, longitude, 17.0);
                }
            });
            self.panel.append(&steps);
            self.panel
                .append(&label(tr("Routes: OSRM, FOSSGIS"), "maps-credit"));
        }
    }

    // ----- what the person does ---------------------------------------------------------------

    /// The route shown, as text to take away.
    fn itinerary(&self) -> Option<String> {
        let directions = self.directions.borrow();
        let route = directions.route.as_ref()?;
        let to = directions.to.as_ref()?;
        let from = directions
            .from
            .as_ref()
            .map_or_else(|| tr("My location"), |p| p.name.as_str());
        Some(words::itinerary(
            from,
            &to.name,
            route,
            imperial(),
            spanish(),
        ))
    }

    fn print_route(&self) {
        if let Some(text) = self.itinerary() {
            let markup = glib::markup_escape_text(&text).to_string();
            nodalix_ui::print_text(&self.window, tr, tr("Directions"), markup, false);
        }
    }

    fn choose(self: &Rc<Self>, place: Place) {
        {
            let mut recent = self.recent.borrow_mut();
            remember(&mut recent, place.clone(), Place::same_spot, RECENT);
            let lines: Vec<String> = recent.iter().map(Place::line).collect();
            self.settings.set_list("recent", &lines);
        }
        let zoom = self.map.centre().map_or(14.0, |c| c.2.max(14.0));
        self.map.go(place.latitude, place.longitude, zoom);
        self.show(Panel::Place(place));
    }

    fn toggle_saved(self: &Rc<Self>, place: &Place) {
        {
            let mut saved = self.saved.borrow_mut();
            let before = saved.len();
            saved.retain(|p| !p.same_spot(place));
            if saved.len() == before {
                saved.push(place.clone());
            }
            let lines: Vec<String> = saved.iter().map(Place::line).collect();
            self.settings.set_list("saved", &lines);
        }
        self.show(Panel::Place(place.clone()));
    }

    /// Searches for `words`, to show, or to fill one end of a route.
    fn look_up(self: &Rc<Self>, end: Option<End>, words: String) {
        self.say(end, tr("Searching…"));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(this) = weak.upgrade() else { return };
            match places::search(&this.client, &words, language()).await {
                Ok(found) if found.is_empty() => this.say(end, tr("Nothing found.")),
                Ok(found) => {
                    if end.is_none() {
                        let first = &found[0];
                        this.map.go(first.latitude, first.longitude, 13.0);
                    }
                    this.show(Panel::Results(end, found));
                }
                Err(Problem::Off) => this.say(end, tr("The place search is switched off.")),
                Err(Problem::Request(_) | Problem::Unreadable(_)) => {
                    this.say(end, tr("The place search can't be reached."));
                }
            }
        });
    }

    /// A line of status in the panel, without losing the route being set up.
    fn say(self: &Rc<Self>, end: Option<End>, text: &'static str) {
        if end.is_some() {
            {
                let mut directions = self.directions.borrow_mut();
                directions.note = Some(text);
                directions.route = None;
            }
            self.show(Panel::Directions);
            return;
        }
        self.show(Panel::Results(None, Vec::new()));
        let said = block();
        said.append(&label(text, "maps-secondary"));
        self.panel.append(&said);
    }

    fn look_at(self: &Rc<Self>, latitude: f64, longitude: f64, zoom: f64) {
        self.map.go(latitude, longitude, zoom);
        self.name_point(latitude, longitude);
    }

    fn what_is_at(self: &Rc<Self>, x: f64, y: f64) {
        if let Some((latitude, longitude)) = self.map.point_at(x, y) {
            self.name_point(latitude, longitude);
        }
    }

    /// Shows a pin at a point at once, and its name when the answer comes.
    fn name_point(self: &Rc<Self>, latitude: f64, longitude: f64) {
        let pin = Place {
            name: tr("Dropped pin").to_string(),
            detail: String::new(),
            latitude,
            longitude,
            country: String::new(),
        };
        self.show(Panel::Place(pin.clone()));
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(this) = weak.upgrade() else { return };
            let named = places::reverse(&this.client, latitude, longitude, 18, language()).await;
            let Ok(Some(named)) = named else { return };
            // Only if the pin is still what is shown.
            let still = matches!(&*this.shown.borrow(), Panel::Place(p) if *p == pin);
            if still {
                this.show(Panel::Place(Place {
                    latitude,
                    longitude,
                    ..named
                }));
            }
        });
    }

    fn show_me(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let fix = location::locate(APP_ID, Accuracy::Exact).await;
            let Some(this) = weak.upgrade() else { return };
            match fix {
                Ok(fix) => {
                    this.me.set(Some((fix.latitude, fix.longitude)));
                    this.map.go(fix.latitude, fix.longitude, 15.0);
                    this.mark();
                }
                Err(error) => {
                    glib::g_message!("nodalix-maps", "location: {error}");
                    nodalix_ui::notice(
                        &this.window,
                        tr,
                        tr("My location"),
                        tr("Your location is not available. Turn on location services in Settings, under Privacy."),
                    );
                }
            }
        });
    }

    fn directions_to(self: &Rc<Self>, to: Option<Place>) {
        if let Some(to) = to {
            self.directions.borrow_mut().to = Some(to);
        }
        self.show(Panel::Directions);
        self.find_route();
    }

    fn set_end(self: &Rc<Self>, end: End, place: Option<Place>) {
        {
            let mut directions = self.directions.borrow_mut();
            match end {
                End::From => directions.from = place,
                End::To => directions.to = place,
            }
        }
        self.find_route();
    }

    fn route_note(self: &Rc<Self>, note: Option<&'static str>, route: Option<Route>) {
        {
            let mut directions = self.directions.borrow_mut();
            directions.note = note;
            directions.route = route;
        }
        if matches!(&*self.shown.borrow(), Panel::Directions) {
            self.show(Panel::Directions);
        }
    }

    fn find_route(self: &Rc<Self>) {
        let turn = self.asked.get() + 1;
        self.asked.set(turn);
        let (from, to, mode) = {
            let d = self.directions.borrow();
            (d.from.clone(), d.to.clone(), d.mode)
        };
        self.show(Panel::Directions);
        let Some(to) = to else {
            self.route_note(Some(tr("Write where to go and press Enter.")), None);
            return;
        };
        let Some(base) = services::address(services::ROUTER) else {
            self.route_note(Some(tr("Routes are switched off.")), None);
            return;
        };
        self.route_note(Some(tr("Working out the route…")), None);
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Some(this) = weak.upgrade() else { return };
            let from = match from {
                Some(place) => (place.latitude, place.longitude),
                None => {
                    this.route_note(Some(tr("Finding where you are…")), None);
                    match location::locate(APP_ID, Accuracy::Exact).await {
                        Ok(fix) => {
                            this.me.set(Some((fix.latitude, fix.longitude)));
                            (fix.latitude, fix.longitude)
                        }
                        Err(error) => {
                            glib::g_message!("nodalix-maps", "location: {error}");
                            if this.asked.get() == turn {
                                this.route_note(Some(tr(
                                    "Your location is not available. Turn on location services in Settings, under Privacy.",
                                )), None);
                            }
                            return;
                        }
                    }
                }
            };
            let address = route::address(&base, mode, from, (to.latitude, to.longitude));
            let reply = this.client.get(&address, ROUTES).await;
            if this.asked.get() != turn {
                return;
            }
            let found = match reply {
                Ok(reply) => route::parse(&reply.body),
                // OSRM says "no route between these" with status 400.
                Err(Error::Refused(400)) => Ok(None),
                Err(error) => Err(error.to_string()),
            };
            match found {
                Ok(Some(found)) => {
                    this.frame(&found);
                    this.route_note(None, Some(found));
                }
                Ok(None) => {
                    this.route_note(Some(tr("There is no route between these places.")), None);
                }
                Err(error) => {
                    glib::g_message!("nodalix-maps", "route: {error}");
                    this.route_note(Some(tr("The route service can't be reached.")), None);
                }
            }
        });
    }

    fn frame(&self, route: &Route) {
        let Some(bounds) = route::bounds(&route.line) else {
            return;
        };
        let (south, west, north, east) = bounds;
        let zoom = route::fitting_zoom(
            bounds,
            f64::from(self.map.widget.width()),
            f64::from(self.map.widget.height()),
        );
        self.map
            .go((south + north) / 2.0, (west + east) / 2.0, zoom);
    }
}
