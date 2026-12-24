//! The window: the map all over it, and on the left a floating panel with the search, a place
//! or the directions.

use std::sync::mpsc;

use mapas_core::link::{self, Target};
use mapas_core::recent::remember;
use mapas_core::route::{Mode, Route};
use mapas_core::words;
use nodalix_base::{spanish, Settings};
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::forms;
use nodalix_nui::theme::{focus_ring, row_fill, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, CornerRadius, Id, Key, Modifiers, Rect, Role, Sense, Ui, UiBuilder,
    ViewportCommand, WidgetInfo,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, print, window, Reply, Screen, Shell};
use nodalix_online::places::Place;
use nodalix_online::services;

use crate::i18n::{tr, SECTIONS};
use crate::map::{Asked, Map, Pin, Scene};
use crate::net::{End, Event, Job, Net, NoRoute, Trouble};

/// How many places looked at lately are kept.
const RECENT: usize = 8;
/// Width of the floating panel.
const PANEL: f32 = 320.0;
/// How close a place is looked at.
const CLOSE: f64 = 14.0;

/// What the panel is showing.
#[derive(Clone, PartialEq, Debug)]
pub enum Panel {
    Home,
    /// A line about a search under way or gone wrong.
    Said(&'static str),
    /// A search's answer; choosing fills the given end of the route, if any.
    Results(Option<End>, Vec<Place>),
    Place(Place),
    Directions,
}

#[derive(Default)]
pub struct Directions {
    /// `None` is where the computer is.
    pub from: Option<Place>,
    pub to: Option<Place>,
    pub mode: Mode,
    pub route: Option<Route>,
    /// Said instead of a route.
    pub note: Option<&'static str>,
    /// What the two fields say.
    from_text: String,
    to_text: String,
}

impl Directions {
    fn sync(&mut self) {
        let name = |p: &Option<Place>| p.as_ref().map_or_else(String::new, |p| p.name.clone());
        self.from_text = name(&self.from);
        self.to_text = name(&self.to);
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Search,
    Here,
    Route,
    ZoomIn,
    ZoomOut,
    Back,
    Print,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>f", Command::Search),
    ("<Control>l", Command::Here),
    ("<Control>d", Command::Route),
    ("<Control>Plus", Command::ZoomIn),
    ("<Control>Equals", Command::ZoomIn),
    ("<Control>Minus", Command::ZoomOut),
    ("<Control>p", Command::Print),
    ("<Control>w", Command::Close),
];

fn no_location() -> &'static str {
    tr("Your location is not available. Turn on location services in Settings, under Privacy.")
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

/// Text as Pango markup writes it.
fn escaped(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn search_field() -> Id {
    Id::unique("search places")
}

pub struct Maps {
    send: Box<dyn Fn(Job)>,
    events: Option<mpsc::Receiver<Event>>,
    settings: Settings,
    pub map: Map,
    pub panel: Panel,
    query: String,
    focus_search: bool,
    saved: Vec<Place>,
    /// The places chosen lately, newest first.
    pub recent: Vec<Place>,
    pub directions: Directions,
    /// Where the computer was last found.
    me: Option<(f64, f64)>,
    /// The number of the last route asked for; answers to older ones are dropped.
    turn: u64,
    /// The number of the last point asked about.
    ticket: u64,
    /// The pin waiting for its name.
    unnamed: Option<Place>,
    /// Something done, and when it was said.
    said: Option<(&'static str, f64)>,
    dialogs: Dialogs<()>,
}

impl Maps {
    pub fn new(shell: &mut Shell) -> Self {
        let (net, events) = Net::start(shell.ctx.clone());
        // Ctrl and plus zooms the map, not the whole window.
        shell.ctx.options_mut(|o| o.zoom_with_keyboard = false);
        let mut this = Self::with(
            Box::new(move |job| net.send(job)),
            Settings::open("maps"),
            services::address(services::TILES).is_some(),
        );
        this.events = Some(events);
        this
    }

    /// `send` takes what has to be asked; `tiles` is whether there is a map to draw.
    pub fn with(send: Box<dyn Fn(Job)>, settings: Settings, tiles: bool) -> Self {
        let places = |key| {
            settings
                .list(key)
                .iter()
                .filter_map(|l| Place::from_line(l))
                .collect()
        };
        let (saved, recent) = (places("saved"), places("recent"));
        let mut map = Map::new(tiles);
        // Where the map was left, or a wide view to begin with.
        let view = settings.text("view").and_then(|v| {
            let mut n = v.split(' ').map(|p| p.parse::<f64>().ok());
            Some((n.next()??, n.next()??, n.next()??))
        });
        if let Some((latitude, longitude, zoom)) = view {
            map.place(latitude, longitude, zoom);
        }
        let directions = Directions {
            mode: Mode::from_name(&settings.text("mode").unwrap_or_default()),
            ..Directions::default()
        };
        Self {
            send,
            events: None,
            settings,
            map,
            panel: Panel::Home,
            query: String::new(),
            focus_search: false,
            saved,
            recent,
            directions,
            me: None,
            turn: 0,
            ticket: 0,
            unnamed: None,
            said: None,
            dialogs: Dialogs::default(),
        }
    }

    pub fn handle(&mut self, ctx: &ui::Context, event: Event) {
        match event {
            Event::Tile { tile, image } => self.map.receive(ctx, tile, image),
            Event::Found { end, found } => self.found(end, found),
            Event::Named { ticket, place } => self.named(ticket, place),
            Event::Me(Some((latitude, longitude))) => {
                self.me = Some((latitude, longitude));
                self.map.go(latitude, longitude, 15.0);
            }
            Event::Me(None) => self.dialogs.notice(tr("My location"), no_location()),
            Event::Route { turn, me, route } => {
                self.me = me.or(self.me);
                if turn != self.turn {
                    return;
                }
                match route {
                    Ok(route) => {
                        self.map.frame(&route.line);
                        self.directions.note = None;
                        self.directions.route = Some(*route);
                    }
                    Err(why) => {
                        self.directions.route = None;
                        self.directions.note = Some(match why {
                            NoRoute::Off => tr("Routes are switched off."),
                            NoRoute::NoLocation => no_location(),
                            NoRoute::NoWay => tr("There is no route between these places."),
                            NoRoute::Unreachable => tr("The route service can't be reached."),
                        });
                    }
                }
            }
        }
    }

    fn found(&mut self, end: Option<End>, found: Result<Vec<Place>, Trouble>) {
        let problem = match found {
            Ok(found) if found.is_empty() => tr("Nothing found."),
            Ok(found) => {
                if end.is_none() {
                    let first = &found[0];
                    self.map.go(first.latitude, first.longitude, 13.0);
                }
                self.panel = Panel::Results(end, found);
                return;
            }
            Err(Trouble::Off) => tr("The place search is switched off."),
            Err(Trouble::Unreachable) => tr("The place search can't be reached."),
        };
        // Without losing the route being set up.
        if end.is_some() {
            self.panel = Panel::Directions;
            self.directions.note = Some(problem);
            self.directions.route = None;
        } else {
            self.panel = Panel::Said(problem);
        }
    }

    fn named(&mut self, ticket: u64, place: Option<Place>) {
        if ticket != self.ticket {
            return;
        }
        let (Some(pin), Some(place)) = (self.unnamed.take(), place) else {
            return;
        };
        // Only if the pin is still what is shown.
        if matches!(&self.panel, Panel::Place(p) if *p == pin) {
            self.panel = Panel::Place(Place {
                latitude: pin.latitude,
                longitude: pin.longitude,
                ..place
            });
        }
    }

    // ----- what the person does ---------------------------------------------------------------

    /// Searches for `words`, to show, or to fill one end of a route.
    pub fn look_up(&mut self, end: Option<End>, words: &str) {
        let words = words.trim().to_string();
        if words.is_empty() {
            return;
        }
        if end.is_some() {
            self.turn += 1;
            self.directions.note = Some(tr("Searching…"));
            self.directions.route = None;
        } else {
            self.query.clone_from(&words);
            self.panel = Panel::Said(tr("Searching…"));
        }
        (self.send)(Job::Search { words, end });
    }

    /// Shows a pin at a point at once, and its name when the answer comes.
    pub fn name_point(&mut self, latitude: f64, longitude: f64) {
        let pin = Place {
            name: tr("Dropped pin").to_string(),
            detail: String::new(),
            latitude,
            longitude,
            country: String::new(),
        };
        self.ticket += 1;
        self.unnamed = Some(pin.clone());
        self.panel = Panel::Place(pin);
        (self.send)(Job::Name {
            latitude,
            longitude,
            ticket: self.ticket,
        });
    }

    pub fn choose(&mut self, place: Place) {
        remember(&mut self.recent, place.clone(), Place::same_spot, RECENT);
        let lines: Vec<String> = self.recent.iter().map(Place::line).collect();
        self.settings.set_list("recent", &lines);
        let zoom = self.map.centre().2.max(CLOSE);
        self.map.go(place.latitude, place.longitude, zoom);
        self.panel = Panel::Place(place);
    }

    fn toggle_saved(&mut self, place: &Place) {
        let before = self.saved.len();
        self.saved.retain(|p| !p.same_spot(place));
        if self.saved.len() == before {
            self.saved.push(place.clone());
        }
        let lines: Vec<String> = self.saved.iter().map(Place::line).collect();
        self.settings.set_list("saved", &lines);
    }

    fn set_end(&mut self, end: End, place: Option<Place>) {
        match end {
            End::From => self.directions.from = place,
            End::To => self.directions.to = place,
        }
        self.find_route();
    }

    fn directions_to(&mut self, to: Option<Place>) {
        if let Some(to) = to {
            self.directions.to = Some(to);
        }
        self.find_route();
    }

    fn find_route(&mut self) {
        self.turn += 1;
        self.panel = Panel::Directions;
        self.directions.sync();
        self.directions.route = None;
        let point = |p: &Place| (p.latitude, p.longitude);
        let Some(to) = self.directions.to.as_ref().map(point) else {
            self.directions.note = Some(tr("Write where to go and press Enter."));
            return;
        };
        let from = self.directions.from.as_ref().map(point);
        self.directions.note = Some(if from.is_some() {
            tr("Working out the route…")
        } else {
            tr("Finding where you are…")
        });
        (self.send)(Job::Route {
            turn: self.turn,
            mode: self.directions.mode,
            from,
            to,
        });
    }

    /// The route shown, as text to take away.
    pub fn itinerary(&self) -> Option<String> {
        let route = self.directions.route.as_ref()?;
        let to = self.directions.to.as_ref()?;
        let from = self
            .directions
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

    fn print_route(&mut self, shell: &Shell) {
        let Some(text) = self.itinerary() else {
            return;
        };
        match print::text_to_pdf(&escaped(&text)) {
            Ok(file) => shell.desktop.print(tr("Directions"), file),
            Err(error) => self.dialogs.notice(tr("Can't print"), error),
        }
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::Search => {
                if self.panel == Panel::Directions {
                    self.panel = Panel::Home;
                }
                self.focus_search = true;
            }
            Command::Here => (self.send)(Job::Locate),
            // To the place on show, if there is one.
            Command::Route => {
                let shown = match &self.panel {
                    Panel::Place(place) => Some(place.clone()),
                    _ => None,
                };
                self.directions_to(shown);
            }
            Command::ZoomIn => self.map.zoom_by(1.0),
            Command::ZoomOut => self.map.zoom_by(-1.0),
            Command::Back => {
                self.turn += 1;
                self.panel = Panel::Home;
                self.query.clear();
            }
            // Printing needs the desktop: it is done where the shell is at hand.
            Command::Print => {}
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Maps").into(),
                comments: tr("Places and routes on OpenStreetMap.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "pin",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
        ctx.request_repaint();
    }

    // ----- showing --------------------------------------------------------------------------

    /// The pins and the line that go with what the panel shows.
    fn scene(&self) -> Scene {
        let at = |pin, p: &Place| (pin, p.latitude, p.longitude);
        let mut pins = Vec::new();
        let mut line = Vec::new();
        match &self.panel {
            Panel::Place(place) => pins.push(at(Pin::Place, place)),
            Panel::Results(_, found) => pins.extend(found.iter().map(|p| at(Pin::Place, p))),
            Panel::Directions => {
                if let Some(route) = &self.directions.route {
                    line.clone_from(&route.line);
                }
                pins.extend(self.directions.from.iter().map(|p| at(Pin::Spot, p)));
                pins.extend(self.directions.to.iter().map(|p| at(Pin::Place, p)));
            }
            Panel::Home | Panel::Said(_) => {}
        }
        if let Some((latitude, longitude)) = self.me {
            pins.push((Pin::Spot, latitude, longitude));
        }
        Scene {
            pins,
            line,
            covered: PANEL + window::GAP,
        }
    }

    fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        vec![
            vec![line("print", tr("Print…"), "<Control>p", Command::Print)],
            vec![
                line("plus", tr("Zoom in"), "<Control>Plus", Command::ZoomIn),
                line("minus", tr("Zoom out"), "<Control>Minus", Command::ZoomOut),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect) -> Option<Command> {
        let menu = self.menu();
        let (mut start, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            row,
            tr("Maps"),
            "",
            |ui| {
                if widgets::icon_button(ui, look, "pin", tr("Show my location")).clicked() {
                    start = Some(Command::Here);
                }
                let route = ui.button(ui::RichText::new(tr("Directions")).font(look.medium(13.0)));
                if route.clicked() {
                    start = Some(Command::Route);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        start.or(chosen)
    }

    /// The floating panel.
    fn panel(&mut self, ui: &mut Ui, shell: &mut Shell, area: Rect) {
        let look = &shell.look;
        // What is under it must not be dragged or clicked through it.
        ui.interact(area, Id::unique("panel"), Sense::click_and_drag());
        ui.painter().add(
            ui::Shadow {
                offset: [0, 4],
                blur: 18,
                spread: 0,
                color: look.color(look.palette.elevation_overlay.color),
            }
            .as_shape(area, CornerRadius::same(12)),
        );
        window::island(ui, look, area);
        let inner = area.shrink(10.0);
        let mut child = ui.new_child(UiBuilder::new().id_salt("panel-body").max_rect(inner));
        child.set_clip_rect(inner.expand(4.0));
        if self.panel == Panel::Directions {
            self.directions_panel(&mut child, shell);
        } else {
            self.places_panel(&mut child, shell);
        }
    }

    fn places_panel(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let field = ui
            .push_id(search_field(), |ui| {
                forms::field(ui, look, &mut self.query, tr("Search places"), 1)
            })
            .inner;
        if std::mem::take(&mut self.focus_search) {
            field.request_focus();
        }
        if field.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
            let words = self.query.clone();
            self.look_up(None, &words);
        }
        ui.add_space(8.0);
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                match self.panel.clone() {
                    Panel::Home => self.home(ui, look),
                    Panel::Said(text) => {
                        back(ui, look, tr("Results"), &mut self.panel);
                        note(ui, look, text);
                    }
                    Panel::Results(end, found) => self.results(ui, look, end, found),
                    Panel::Place(place) => self.card(ui, look, &place),
                    Panel::Directions => {}
                }
            });
    }

    fn home(&mut self, ui: &mut Ui, look: &Look) {
        let mut chosen = None;
        // What is saved is already there.
        let mut recent = self.recent.clone();
        recent.retain(|p| !self.saved.iter().any(|s| s.same_spot(p)));
        if self.saved.is_empty() && recent.is_empty() {
            note(
                ui,
                look,
                tr("Search for a place, or right-click the map to see what is there."),
            );
            return;
        }
        if !self.saved.is_empty() {
            title(ui, look, tr("Saved places"));
            for place in &self.saved {
                if place_row(ui, look, "star", &place.name, &place.detail).clicked() {
                    chosen = Some(place.clone());
                }
            }
        }
        if !recent.is_empty() {
            let mut clear = false;
            ui.horizontal(|ui| {
                title(ui, look, tr("Recent"));
                ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                    clear = ui
                        .button(ui::RichText::new(tr("Clear list")).font(look.regular(12.0)))
                        .clicked();
                });
            });
            for place in &recent {
                if place_row(ui, look, "clock", &place.name, &place.detail).clicked() {
                    chosen = Some(place.clone());
                }
            }
            if clear {
                self.recent.clear();
                self.settings.set_list("recent", &[]);
            }
        }
        if let Some(place) = chosen {
            self.choose(place);
        }
    }

    fn results(&mut self, ui: &mut Ui, look: &Look, end: Option<End>, found: Vec<Place>) {
        let heading = match end {
            None => tr("Results"),
            Some(End::From) => tr("Choose the start"),
            Some(End::To) => tr("Choose the destination"),
        };
        back(ui, look, heading, &mut self.panel);
        let mut chosen = None;
        for place in found {
            if place_row(ui, look, "pin", &place.name, &place.detail).clicked() {
                chosen = Some(place);
            }
        }
        if let Some(place) = chosen {
            match end {
                None => self.choose(place),
                Some(end) => self.set_end(end, Some(place)),
            }
        }
    }

    fn card(&mut self, ui: &mut Ui, look: &Look, place: &Place) {
        back(ui, look, &place.name, &mut self.panel);
        if !place.detail.is_empty() {
            ui.label(ui::RichText::new(&place.detail).color(look.ink()));
        }
        let coordinates = format!("{:.5}, {:.5}", place.latitude, place.longitude);
        ui.label(
            ui::RichText::new(coordinates)
                .font(look.regular(12.0))
                .color(look.quiet()),
        );
        ui.add_space(8.0);
        let shared = look.shared();
        let kept = self.saved.iter().any(|p| p.same_spot(place));
        let save = if kept {
            tr("Remove from saved")
        } else {
            tr("Save place")
        };
        use nodalix_nui::ndl::creator::{primary_button, secondary_button};
        let route = primary_button(ui, &shared, tr("Directions"), true).clicked();
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            if secondary_button(ui, &shared, save, true).clicked() {
                self.toggle_saved(place);
            }
            if secondary_button(ui, &shared, tr("Copy link"), true).clicked() {
                ui.ctx()
                    .copy_text(link::web(place.latitude, place.longitude));
                self.said = Some((tr("Copied"), ui.input(|i| i.time)));
            }
        });
        if route {
            self.directions_to(Some(place.clone()));
        }
    }

    fn directions_panel(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        back(ui, look, tr("Directions"), &mut self.panel);
        let mut search = None;
        for (end, name, hint) in [
            (End::From, tr("From"), tr("My location")),
            (End::To, tr("To"), tr("To")),
        ] {
            let text = match end {
                End::From => &mut self.directions.from_text,
                End::To => &mut self.directions.to_text,
            };
            let field = end_field(ui, look, text, name, hint);
            if field.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                search = Some((end, text.trim().to_string()));
            }
            ui.add_space(4.0);
        }
        let names = [tr("By car"), tr("By bike"), tr("On foot")];
        let mut mode = Mode::ALL
            .iter()
            .position(|m| *m == self.directions.mode)
            .unwrap_or(0);
        ui.add_space(4.0);
        let size = vec2(ui.available_width(), 32.0);
        let changed = widgets::segmented(ui, look, size, &names, &mut mode);
        ui.add_space(4.0);
        // My location can only be a start.
        let both = self.directions.from.is_some() && self.directions.to.is_some();
        let swap = ui
            .add_enabled(
                both,
                ui::Button::new(ui::RichText::new(tr("Swap")).font(look.medium(12.5))),
            )
            .clicked();
        if let Some((end, words)) = search {
            if words.is_empty() {
                self.set_end(end, None);
            } else {
                self.look_up(Some(end), &words);
            }
        }
        if changed {
            self.directions.mode = Mode::ALL[mode];
            self.settings.set_text("mode", self.directions.mode.name());
            self.find_route();
        }
        if swap {
            std::mem::swap(&mut self.directions.from, &mut self.directions.to);
            self.find_route();
        }
        ui.add_space(8.0);
        if let Some(text) = self.directions.note {
            note(ui, look, text);
            return;
        }
        self.route(ui, shell);
    }

    fn route(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let Some(route) = &self.directions.route else {
            return;
        };
        ui.label(
            ui::RichText::new(words::duration(route.duration))
                .font(look.strong(24.0))
                .color(look.ink()),
        );
        ui.label(ui::RichText::new(distance(route.distance)).color(look.quiet()));
        let shared = look.shared();
        let (mut copy, mut printed) = (false, false);
        ui.horizontal_wrapped(|ui| {
            use nodalix_nui::ndl::creator::secondary_button;
            copy = secondary_button(ui, &shared, tr("Copy directions"), true).clicked();
            printed = secondary_button(ui, &shared, tr("Print…"), true).clicked();
        });
        ui.add_space(6.0);
        let mut go = None;
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for step in &route.steps {
                    let far = if step.distance > 0.0 {
                        distance(step.distance)
                    } else {
                        String::new()
                    };
                    let what = words::instruction(step, spanish());
                    if place_row(ui, look, "", &what, &far).clicked() {
                        go = Some(step.at);
                    }
                }
                ui.label(
                    ui::RichText::new(tr("Routes: OSRM, FOSSGIS"))
                        .font(look.regular(11.0))
                        .color(look.faint()),
                );
            });
        if let Some((latitude, longitude)) = go {
            self.map.go(latitude, longitude, 17.0);
            ui.ctx().request_repaint();
        }
        if copy {
            if let Some(text) = self.itinerary() {
                ui.ctx().copy_text(text);
                self.said = Some((tr("Copied"), ui.input(|i| i.time)));
            }
        }
        if printed {
            self.print_route(shell);
        }
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) -> Option<Command> {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let command = self.header(ui, look, header);
        let scene = self.scene();
        let send = &self.send;
        let asked = self
            .map
            .show(ui, look, content, &scene, &mut |tile| send(Job::Tile(tile)));
        if !self.map.on {
            ui.painter().text(
                pos2(content.center().x + PANEL / 2.0, content.center().y),
                Align2::CENTER_CENTER,
                tr("The map is switched off."),
                look.regular(14.0),
                look.quiet(),
            );
        }
        match asked {
            Some(Asked::Point(latitude, longitude)) => self.name_point(latitude, longitude),
            Some(Asked::Credit) => shell
                .desktop
                .open_uri("https://www.openstreetmap.org/copyright"),
            None => {}
        }
        let side = Rect::from_min_size(
            content.min + vec2(window::GAP, window::GAP),
            vec2(PANEL, content.height() - 2.0 * window::GAP),
        );
        self.panel(ui, shell, side);
        window::edges(ui);
        command
    }

    /// Arrows move the map while nothing is being typed.
    fn arrows(&mut self, ctx: &ui::Context) {
        if ctx.memory(|m| m.focused().is_some()) {
            return;
        }
        let pressed = |key| ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key));
        for (key, x, y) in [
            (Key::ArrowLeft, -1.0, 0.0),
            (Key::ArrowRight, 1.0, 0.0),
            (Key::ArrowUp, 0.0, -1.0),
            (Key::ArrowDown, 0.0, 1.0),
        ] {
            if pressed(key) {
                self.map.pan(x, y);
                ctx.request_repaint();
            }
        }
    }
}

/// A heading with the way back beside it.
fn back(ui: &mut Ui, look: &Look, text: &str, panel: &mut Panel) {
    ui.horizontal(|ui| {
        if widgets::icon_button(ui, look, "chevron-left", tr("Back")).clicked() {
            *panel = Panel::Home;
        }
        ui.add(
            ui::Label::new(
                ui::RichText::new(text)
                    .font(look.strong(15.0))
                    .color(look.ink()),
            )
            .wrap(),
        );
    });
    ui.add_space(4.0);
}

fn title(ui: &mut Ui, look: &Look, text: &str) {
    ui.add_space(6.0);
    ui.label(
        ui::RichText::new(text)
            .font(look.strong(12.0))
            .color(look.quiet()),
    );
}

fn note(ui: &mut Ui, look: &Look, text: &str) {
    ui.add(ui::Label::new(ui::RichText::new(text).color(look.quiet())).wrap());
}

/// One end of a route, typed.
fn end_field(ui: &mut Ui, look: &Look, text: &mut String, name: &str, hint: &str) -> ui::Response {
    let response = nodalix_nui::ndl::creator::field_frame(&look.shared())
        .inner_margin(ui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(
                ui::TextEdit::singleline(text)
                    .id_salt(name)
                    .frame(ui::Frame::NONE)
                    .margin(ui::Margin::ZERO)
                    .align(Align2::LEFT_CENTER)
                    .min_size(vec2(0.0, 20.0))
                    .hint_text(hint)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(name));
    response
}

/// A row of two lines: a place and where it is, or an instruction and how far it goes.
fn place_row(ui: &mut Ui, look: &Look, icon: &str, what: &str, detail: &str) -> ui::Response {
    let left = if icon.is_empty() { 10.0 } else { 34.0 };
    let room = (ui.available_width() - left - 8.0).max(40.0);
    let galley = |text: &str, font, ink, rows| {
        let mut job = ui::text::LayoutJob::simple(text.to_owned(), font, ink, room);
        job.wrap.max_rows = rows;
        ui.painter().layout_job(job)
    };
    let first = galley(what, look.regular(13.5), look.ink(), 3);
    let second = (!detail.is_empty()).then(|| galley(detail, look.regular(11.5), look.quiet(), 1));
    let height = first.size().y + second.as_ref().map_or(0.0, |g| g.size().y + 2.0) + 12.0;
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, what));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), row_fill(look, hover, false));
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(8),
            focus_ring(look),
            ui::StrokeKind::Inside,
        );
    }
    if !icon.is_empty() {
        let at =
            Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(16.0, 16.0));
        widgets::icon(ui, at, icon, look.quiet());
    }
    let top = rect.top() + 6.0;
    let below = top + first.size().y + 2.0;
    ui.painter()
        .galley(pos2(rect.left() + left, top), first, look.ink());
    if let Some(second) = second {
        ui.painter()
            .galley(pos2(rect.left() + left, below), second, look.quiet());
    }
    response
}

impl Screen for Maps {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = ui.ctx().clone();
        while let Some(event) = self.events.as_ref().and_then(|e| e.try_recv().ok()) {
            self.handle(&ctx, event);
        }
        let mut command = None;
        if !self.dialogs.is_open() {
            command = accel::first(&ctx, KEYS);
            // Escape leaves a field first, and only then what the panel shows.
            if ctx.memory(|m| m.focused().is_none())
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                command = Some(Command::Back);
            }
            self.arrows(&ctx);
        }
        let chosen = self.draw(ui, shell);
        if let Some(command) = command.or(chosen) {
            if command == Command::Print {
                self.print_route(shell);
            }
            self.run(&ctx, command);
        }
        if let Some((text, since)) = self.said {
            widgets::toast(&ctx, &shell.look, text, since);
        }
        self.dialogs.show(&ctx, &shell.look, tr);
    }

    fn open(&mut self, arguments: &[String], _shell: &mut Shell) {
        let Some(argument) = arguments.first() else {
            return;
        };
        // Words given on the command line arrive as a path from where it was run.
        let words = std::env::current_dir()
            .ok()
            .and_then(|here| {
                let path = std::path::Path::new(argument);
                let inside = path.strip_prefix(here).ok()?;
                (!path.exists()).then(|| inside.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| argument.clone());
        match link::read(&words) {
            Some(Target::Point {
                latitude,
                longitude,
                zoom,
            }) => {
                self.map.go(latitude, longitude, zoom.unwrap_or(16.0));
                self.name_point(latitude, longitude);
            }
            Some(Target::Search(words)) => self.look_up(None, &words),
            None => {}
        }
    }

    fn reply(&mut self, reply: Reply, _shell: &mut Shell) {
        if let Reply::Failed(_, error) = reply {
            self.dialogs.notice(tr("Can't print"), error);
        }
    }

    fn close(&mut self, _shell: &mut Shell) -> bool {
        let (latitude, longitude, zoom) = self.map.centre();
        self.settings
            .set_text("view", &format!("{latitude:.5} {longitude:.5} {zoom:.2}"));
        true
    }

    fn title(&self) -> String {
        tr("Maps").to_string()
    }
}
