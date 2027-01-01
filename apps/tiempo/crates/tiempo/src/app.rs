//! The window: the places on the left, the forecast of the chosen one on the right.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use nodalix_base::Settings;
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::ndl::creator;
use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Key, Rect, Role, Sense, Ui, UiBuilder, ViewportCommand, WidgetInfo,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};
use nodalix_online::places::Place;
use tiempo_core::units::Units;
use tiempo_core::{sky, Forecast, Sun};

use crate::i18n::{tr, SECTIONS};
use crate::net::{Event, Job, Net, Trouble};
use crate::page::{clock, Page};
use crate::picture;
use crate::search::{Answer, Search};

/// Width of the sidebar.
const SIDEBAR: f32 = 230.0;
/// The name of the row for wherever the computer is, among the places' lines.
pub const HERE: &str = "here";
/// How often the forecasts are looked at again; the client only asks once they are old.
const AGAIN: i64 = 300;

/// What is known of one place.
#[derive(Default)]
pub struct State {
    pub forecast: Option<Forecast>,
    sun: Option<Sun>,
    stale: bool,
    problem: Option<Trouble>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Add,
    Here,
    Remove,
    Imperial,
    Refresh,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>n", Command::Add),
    ("<Control>f", Command::Add),
    ("<Control>l", Command::Here),
    ("<Control>r", Command::Refresh),
    ("F5", Command::Refresh),
    ("<Control>w", Command::Close),
];

pub struct Weather {
    send: Box<dyn Fn(Job)>,
    events: Option<mpsc::Receiver<Event>>,
    settings: Settings,
    pub units: Units,
    pub places: Vec<Place>,
    /// Where the computer was last found, if the person asked for it.
    pub here: Option<Place>,
    /// [`HERE`] or the line of a place.
    pub selected: String,
    pub states: HashMap<String, State>,
    zones: HashMap<String, glib::TimeZone>,
    search: Option<Search>,
    /// Said in the page while there is something to say instead of a forecast.
    message: Option<&'static str>,
    /// The day whose hours are open.
    pub open_day: Option<u32>,
    /// When the forecasts are next looked at.
    again: i64,
    /// Set by tests to stop the clock.
    pub frozen: Option<i64>,
    dialogs: Dialogs<()>,
    turn: u64,
}

fn locale() -> String {
    ["LC_ALL", "LC_MEASUREMENT", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default()
}

impl Weather {
    pub fn new(shell: &mut Shell) -> Self {
        let (net, events) = Net::start(shell.ctx.clone());
        let mut this = Self::with(
            Box::new(move |job| net.send(job)),
            Settings::open("weather"),
        );
        this.events = Some(events);
        if this.here.is_some() {
            (this.send)(Job::Locate { asked: false });
        }
        this
    }

    /// `send` takes what has to be asked of the services.
    pub fn with(send: Box<dyn Fn(Job)>, settings: Settings) -> Self {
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
        let mut this = Self {
            send,
            events: None,
            settings,
            units,
            places,
            here,
            selected,
            states: HashMap::new(),
            zones: HashMap::new(),
            search: None,
            message: None,
            open_day: None,
            again: 0,
            frozen: None,
            dialogs: Dialogs::default(),
            turn: 0,
        };
        this.keep_selection_valid();
        this
    }

    fn now(&self) -> i64 {
        match self.frozen {
            Some(timestamp) => timestamp,
            None => glib::real_time() / 1_000_000,
        }
    }

    // ----- places ---------------------------------------------------------------------------

    /// The rows of the sidebar: each with its key and its place.
    pub fn rows(&self) -> Vec<(String, Place)> {
        let here = self.here.clone().map(|p| (HERE.to_string(), p));
        here.into_iter()
            .chain(self.places.iter().map(|p| (p.line(), p.clone())))
            .collect()
    }

    pub(crate) fn current(&self) -> Option<Place> {
        self.rows()
            .into_iter()
            .find(|(key, _)| *key == self.selected)
            .map(|(_, place)| place)
    }

    fn keep_selection_valid(&mut self) {
        if self.current().is_none() {
            self.selected = self
                .rows()
                .first()
                .map_or_else(String::new, |r| r.0.clone());
        }
    }

    fn select(&mut self, key: String) {
        if key != self.selected {
            self.open_day = None;
        }
        self.settings.set_text("selected", &key);
        self.selected = key;
    }

    fn save_places(&self) {
        let lines: Vec<String> = self.places.iter().map(Place::line).collect();
        self.settings.set_list("places", &lines);
    }

    pub fn add(&mut self, place: Place) {
        let known = self
            .places
            .iter()
            .find(|p| p.same_spot(&place))
            .map(Place::line);
        let key = known.unwrap_or_else(|| {
            let key = place.line();
            self.places.push(place);
            self.save_places();
            key
        });
        self.message = None;
        self.select(key);
        self.load();
    }

    fn remove(&mut self) {
        if self.selected == HERE {
            self.here = None;
            self.settings.set_text("here", "");
        } else {
            let selected = self.selected.clone();
            self.places.retain(|p| p.line() != selected);
            self.save_places();
        }
        self.states.remove(&self.selected);
        self.keep_selection_valid();
    }

    // ----- reading --------------------------------------------------------------------------

    /// The clock of a place: where the computer is, the computer's own.
    pub fn zone(&mut self, key: &str, place: &Place) -> glib::TimeZone {
        if key == HERE {
            return glib::TimeZone::local();
        }
        self.zones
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

    pub fn load(&mut self) {
        self.again = self.now() + AGAIN;
        for (key, place) in self.rows() {
            let zone = self.zone(&key, &place);
            (self.send)(Job::Fetch { key, place, zone });
        }
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Fetched { key, fetched } => {
                // The place may have been removed while it was asked about.
                if !self.rows().iter().any(|(k, _)| *k == key) {
                    return;
                }
                let kept = self.states.entry(key).or_default();
                match fetched {
                    Ok(fetched) => {
                        *kept = State {
                            forecast: Some(fetched.forecast),
                            sun: fetched.sun,
                            stale: fetched.stale,
                            problem: None,
                        };
                    }
                    // A failure does not take away what was already on screen.
                    Err(trouble) => {
                        kept.problem = Some(trouble);
                        kept.stale = kept.forecast.is_some();
                    }
                }
            }
            Event::Found { query, found } => {
                if let Some(search) = &mut self.search {
                    search.found(&query, found);
                }
            }
            Event::Located {
                asked,
                place: Some(place),
            } => {
                self.settings.set_text("here", &place.line());
                self.here = Some(place);
                self.message = None;
                if asked {
                    self.select(HERE.to_string());
                }
                self.keep_selection_valid();
                self.load();
            }
            Event::Located { asked, place: None } => {
                if asked {
                    self.message = Some(tr(
                        "Your location is not available. Turn on location services in Settings, under Privacy.",
                    ));
                }
            }
        }
    }

    // ----- commands -------------------------------------------------------------------------

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::Add => {
                self.turn += 1;
                self.search = Some(Search::new(self.turn));
            }
            Command::Here => {
                self.message = Some(tr("Finding where you are…"));
                (self.send)(Job::Locate { asked: true });
            }
            Command::Remove => self.remove(),
            Command::Imperial => {
                let (units, name) = match self.units {
                    Units::Metric => (Units::Imperial, "imperial"),
                    Units::Imperial => (Units::Metric, "metric"),
                };
                self.units = units;
                self.settings.set_text("units", name);
            }
            Command::Refresh => self.load(),
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Weather").into(),
                comments: tr("The forecast for your places, from MET Norway.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "cloud",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = nodalix_base::spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let imperial = if self.units == Units::Imperial {
            "check"
        } else {
            ""
        };
        let mut places = vec![line(
            "pin",
            tr("Use my location"),
            "<Control>l",
            Command::Here,
        )];
        if self.current().is_some() {
            places.push(line("delete", tr("Remove this place"), "", Command::Remove));
        }
        vec![
            places,
            vec![
                line(imperial, tr("Fahrenheit and miles"), "", Command::Imperial),
                line("refresh", tr("Refresh"), "<Control>r", Command::Refresh),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    // ----- showing --------------------------------------------------------------------------

    fn sidebar(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let now = self.now();
        let mut chosen = None;
        let inner = window::sidebar(ui, look, area);
        let mut list = ui.new_child(UiBuilder::new().id_salt("places").max_rect(inner));
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut list, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (key, place) in self.rows() {
                    let moment = self
                        .states
                        .get(&key)
                        .and_then(|s| s.forecast.as_ref())
                        .and_then(|f| f.now(now));
                    let row = PlaceRow {
                        name: &place.name,
                        here: key == HERE,
                        chosen: key == self.selected,
                        moment: moment
                            .map(|m| (sky(m.symbol()), self.units.degrees(m.temperature))),
                    };
                    if row.show(ui, look) {
                        chosen = Some(key);
                    }
                }
            });
        if let Some(key) = chosen {
            self.message = None;
            self.select(key);
        }
    }

    fn page(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        window::island(ui, look, area);
        let inner = area.shrink2(vec2(14.0, 10.0));
        if let Some(message) = self.message {
            widgets::empty(ui, look, inner, "pin", message);
            return;
        }
        if self.current().is_none() {
            self.welcome(ui, look, inner);
            return;
        }
        let key = self.selected.clone();
        let Some(place) = self.current() else { return };
        let zone = self.zone(&key, &place);
        let state = self.states.get(&key);
        let waiting = match state.and_then(|s| s.problem) {
            Some(Trouble::Off) => tr("The weather service is switched off."),
            Some(Trouble::Unreachable) => tr("Can't get the forecast. Check your connection."),
            None => tr("Loading…"),
        };
        let now = self.now();
        let Some((state, forecast)) =
            state.and_then(|s| Some((s, s.forecast.as_ref().filter(|f| f.now(now).is_some())?)))
        else {
            widgets::empty(ui, look, inner, "cloud", waiting);
            return;
        };
        let page = Page {
            forecast,
            sun: state.sun,
            zone: &zone,
            units: self.units,
            stale: state.stale,
            now,
        };
        let open = &mut self.open_day;
        let mut child = ui.new_child(UiBuilder::new().id_salt("forecast").max_rect(inner));
        ui::ScrollArea::vertical()
            .id_salt(&key)
            .auto_shrink(false)
            .show(&mut child, |ui| {
                page.show(ui, look, open);
            });
    }

    /// What is shown before there is any place: the two ways to a first one.
    fn welcome(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let centre = area.center();
        picture::paint(
            ui.painter(),
            look,
            Rect::from_center_size(centre - vec2(0.0, 90.0), vec2(96.0, 96.0)),
            sky("partlycloudy_day"),
        );
        let mut command = None;
        let block = Rect::from_min_max(
            pos2(area.left(), centre.y - 30.0),
            pos2(area.right(), area.bottom()),
        );
        let mut child = ui.new_child(UiBuilder::new().id_salt("welcome").max_rect(block));
        child.vertical_centered(|ui| {
            ui.label(
                ui::RichText::new(tr("No places yet"))
                    .font(look.strong(20.0))
                    .color(look.ink()),
            );
            ui.label(
                ui::RichText::new(tr("Add a town or use your location to see the weather."))
                    .color(look.quiet()),
            );
            ui.add_space(12.0);
            let shared = look.shared();
            if creator::primary_button(ui, &shared, tr("Add a place"), true).clicked() {
                command = Some(Command::Add);
            }
            ui.add_space(4.0);
            if creator::secondary_button(ui, &shared, tr("Use my location"), true).clicked() {
                command = Some(Command::Here);
            }
        });
        if let Some(command) = command {
            self.run(ui.ctx(), command);
        }
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let current = self.current();
        let title = current
            .as_ref()
            .map_or_else(|| tr("Weather").to_string(), |p| p.name.clone());
        let subtitle = self.subtitle(current.as_ref());
        let menu = self.menu();
        let (mut add, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            header,
            &title,
            &subtitle,
            |ui| {
                if widgets::icon_button(ui, look, "plus", tr("Add a place")).clicked() {
                    add = Some(Command::Add);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        if let Some(command) = add.or(chosen) {
            self.run(&ui.ctx().clone(), command);
        }
        let mut main = content;
        if !self.rows().is_empty() {
            let side =
                Rect::from_min_size(content.min, vec2(SIDEBAR - window::GAP, content.height()));
            self.sidebar(ui, look, side);
            main.min.x = side.right() + window::GAP;
        }
        self.page(ui, look, main);
        window::edges(ui);
    }

    /// When the forecast shown was made, and the time there when it is not the time here.
    fn subtitle(&mut self, place: Option<&Place>) -> String {
        let Some(place) = place else {
            return String::new();
        };
        let key = self.selected.clone();
        let zone = self.zone(&key, place);
        let Some(forecast) = self.states.get(&key).and_then(|s| s.forecast.as_ref()) else {
            return String::new();
        };
        let updated = format!("{} {}", tr("Updated"), clock(forecast.updated, &zone));
        let here = clock(self.now(), &glib::TimeZone::local());
        let there = clock(self.now(), &zone);
        if here == there {
            updated
        } else {
            format!("{} {there} · {updated}", tr("Local time"))
        }
    }

    fn search_card(&mut self, ctx: &ui::Context, look: &Look) {
        let Some(search) = &mut self.search else {
            return;
        };
        let (answer, close) = search.show(ctx, look);
        if close || matches!(answer, Some(Answer::Add(_))) {
            self.search = None;
            // The card is still on screen until another frame is drawn.
            ctx.request_repaint();
        }
        match answer {
            Some(Answer::Look(query)) => (self.send)(Job::Search(query)),
            Some(Answer::Add(place)) => self.add(place),
            None => {}
        }
    }
}

/// A place in the sidebar, with the weather there now.
struct PlaceRow<'a> {
    name: &'a str,
    here: bool,
    chosen: bool,
    moment: Option<(tiempo_core::Look, String)>,
}

impl PlaceRow<'_> {
    fn show(&self, ui: &mut Ui, look: &Look) -> bool {
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
        let enabled = ui.is_enabled();
        let spoken = self.moment.as_ref().map_or_else(
            || self.name.to_string(),
            |(_, degrees)| format!("{}, {degrees}", self.name),
        );
        response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, self.chosen, &spoken));
        let hover = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
        ui.painter()
            .rect_filled(rect, 10.0, theme::row_fill(look, hover, self.chosen));
        let mut left = rect.left() + 10.0;
        if self.here {
            widgets::icon(
                ui,
                Rect::from_center_size(pos2(left + 7.0, rect.center().y), vec2(14.0, 14.0)),
                "pin",
                look.quiet(),
            );
            left += 20.0;
        }
        let mut right = rect.right() - 10.0;
        let painter = ui.painter();
        if let Some((sky_now, degrees)) = &self.moment {
            let text = painter.text(
                pos2(right, rect.center().y),
                Align2::RIGHT_CENTER,
                degrees,
                look.medium(15.0),
                look.ink(),
            );
            right = text.left() - 6.0;
            picture::paint(
                painter,
                look,
                Rect::from_center_size(pos2(right - 12.0, rect.center().y), vec2(24.0, 24.0)),
                *sky_now,
            );
            right -= 30.0;
        }
        // A long name ends in an ellipsis before the sky and the degrees.
        let mut job = ui::text::LayoutJob::simple_singleline(
            self.name.to_owned(),
            look.medium(13.5),
            look.ink(),
        );
        job.wrap = ui::text::TextWrapping::truncate_at_width((right - left).max(20.0));
        let name = painter.layout_job(job);
        let cut = name.elided;
        painter.galley(
            pos2(left, rect.center().y - name.size().y / 2.0),
            name,
            look.ink(),
        );
        let clicked = response.clicked();
        if cut {
            response.on_hover_text(self.name);
        }
        clicked
    }
}

impl Screen for Weather {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        while let Some(event) = self.events.as_ref().and_then(|e| e.try_recv().ok()) {
            self.handle(event);
        }
        // "Now" moves on with the clock, and a forecast goes stale.
        if self.now() >= self.again {
            self.load();
        }
        let ctx = ui.ctx().clone();
        ctx.request_repaint_after(Duration::from_secs(60));
        if !self.dialogs.is_open() && self.search.is_none() {
            if let Some(command) = accel::first(&ctx, KEYS) {
                self.run(&ctx, command);
            }
            if ui.input_mut(|i| i.consume_key(ui::Modifiers::NONE, Key::Escape)) {
                self.message = None;
            }
        }
        self.draw(ui, shell);
        self.search_card(&ctx, &shell.look);
        self.dialogs.show(&ctx, &shell.look, tr);
    }

    fn title(&self) -> String {
        tr("Weather").to_string()
    }
}
