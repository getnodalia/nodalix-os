//! The window: a small month and the calendars on the left, the chosen view on the right.

use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

use calendario_core::{month_grid, occurrences, shifted};
use glib::TimeZone;
use nodalix_base::{dates, Settings, COLORS};
use nodalix_nui::dialogs::{heading, sheet, Answer as Told, Dialog, Dialogs};
use nodalix_nui::forms::{self, Buttons, NameColor, Outcome};
use nodalix_nui::theme::{focus_ring, row_fill, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, CornerRadius, Id, Key, Modifiers, Rect, Role, Sense, Ui, UiBuilder,
    ViewportCommand, WidgetInfo,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Snapshot, Source};
use nodalix_pim::event::{self, Draft, Event as Entry, Occurrence};
use nodalix_pim::{ical, when};

use crate::editor::{Answer, Editor};
use crate::i18n::{tr, SECTIONS};
use crate::mini;
use crate::month::{self, capitalised, Ask, Shown};
use crate::store::{Event, Job, Store};
use crate::week;

/// Width of the sidebar.
const SIDEBAR: f32 = 236.0;

pub const DAY_URI: &str = "nodalix-calendar:day/";
pub const NEW_URI: &str = "nodalix-calendar:new/";

pub fn day_argument(value: &str) -> Option<Date> {
    if value.len() != 8 || !value.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some(when::When::parse(value, None)?.date)
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Day,
    Week,
    Month,
}

impl Mode {
    const ALL: [Self; 3] = [Self::Day, Self::Week, Self::Month];

    fn name(self) -> &'static str {
        match self {
            Self::Day => "day",
            Self::Week => "week",
            Self::Month => "month",
        }
    }

    fn from_name(name: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|m| m.name() == name)
            .unwrap_or(Self::Month)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    New,
    Quick,
    Find,
    Today,
    Previous,
    Next,
    View(Mode),
    Sidebar,
    Monday,
    NewCalendar,
    Refresh,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>n", Command::New),
    ("<Control><Shift>n", Command::Quick),
    ("<Control>f", Command::Find),
    ("<Control>t", Command::Today),
    ("<Alt>Left", Command::Previous),
    ("<Control>PageUp", Command::Previous),
    ("<Alt>Right", Command::Next),
    ("<Control>PageDown", Command::Next),
    ("<Control>1", Command::View(Mode::Day)),
    ("<Control>2", Command::View(Mode::Week)),
    ("<Control>3", Command::View(Mode::Month)),
    ("F9", Command::Sidebar),
    ("<Control>r", Command::Refresh),
    ("F5", Command::Refresh),
    ("<Control>w", Command::Close),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Confirm {
    DeleteCalendar,
    Import,
}

/// The occurrences last worked out, and the days and search they were worked out for.
struct Seen {
    from: Date,
    to: Date,
    query: Option<String>,
    found: Rc<Vec<Occurrence>>,
}

pub struct Calendar {
    send: Box<dyn Fn(Job)>,
    events: Option<mpsc::Receiver<Event>>,
    settings: Settings,
    pub calendars: Snapshot,
    pub entries: Vec<Entry>,
    /// Kept until the events, the calendars or the days change: expanding every series on
    /// every frame is what made the window drag.
    seen: Option<Seen>,
    loaded: bool,
    read_error: Option<String>,
    /// The day the views are around.
    pub date: Date,
    pub mode: Mode,
    pub first_weekday: u8,
    sidebar: bool,
    searching: bool,
    query: String,
    focus_search: bool,
    /// What is being typed at the foot.
    adding: String,
    focus_add: bool,
    /// Put the hours at the start of the working day when they are next shown.
    scroll_hours: bool,
    editor: Option<Editor>,
    /// The card of a new calendar, or of the one being changed.
    card: Option<(Option<Source>, NameColor)>,
    /// A change to a repeating event, waiting to know which occurrences it is for.
    repeats: Option<(Entry, Occurrence, Answer)>,
    /// One clock request at most, until we know the writable calendars.
    pending_draft: Option<Date>,
    /// Files named before the calendars had been read.
    waiting: Vec<String>,
    /// The events of files read, to be offered one file at a time.
    found: Vec<Vec<String>>,
    importing: Option<(String, Vec<String>)>,
    /// The calendar asked about before deleting it.
    deleting: Option<Source>,
    dialogs: Dialogs<Confirm>,
    zone: TimeZone,
    /// Counts cards, so that each one starts fresh.
    turn: u64,
}

fn add_field() -> Id {
    Id::unique("new event")
}

impl Calendar {
    pub fn new(shell: &mut Shell) -> Self {
        let (store, events) = Store::start(shell.ctx.clone());
        let mut this = Self::with(
            Box::new(move |job| store.send(job)),
            TimeZone::local(),
            Settings::open("calendar"),
        );
        this.events = Some(events);
        this
    }

    /// `send` takes what has to be written; the clock is that of `zone`.
    pub fn with(send: Box<dyn Fn(Job)>, zone: TimeZone, settings: Settings) -> Self {
        let mode = Mode::from_name(&settings.text("view").unwrap_or_default());
        // Monday unless chosen otherwise; in the United States weeks start on Sunday.
        let american = std::env::var("LC_TIME")
            .or_else(|_| std::env::var("LANG"))
            .is_ok_and(|l| l.starts_with("en_US"));
        let monday = settings.flag("monday", !american);
        let sidebar = settings.flag("sidebar", true);
        let date = when::today(&zone);
        Self {
            send,
            events: None,
            settings,
            calendars: Snapshot::default(),
            entries: Vec::new(),
            seen: None,
            loaded: false,
            read_error: None,
            date,
            mode,
            first_weekday: if monday { 0 } else { 6 },
            sidebar,
            searching: false,
            query: String::new(),
            focus_search: false,
            adding: String::new(),
            focus_add: false,
            scroll_hours: true,
            editor: None,
            card: None,
            repeats: None,
            pending_draft: None,
            waiting: Vec::new(),
            found: Vec::new(),
            importing: None,
            deleting: None,
            dialogs: Dialogs::default(),
            zone,
            turn: 0,
        }
    }

    pub fn today(&self) -> Date {
        when::today(&self.zone)
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Loaded(snapshot) => {
                self.entries = snapshot
                    .objects
                    .iter()
                    .flat_map(|(uid, objects)| event::group(uid, objects))
                    .collect();
                self.calendars = *snapshot;
                self.seen = None;
                self.loaded = true;
                self.read_error = None;
                self.start_pending_draft();
                for argument in std::mem::take(&mut self.waiting) {
                    (self.send)(Job::ReadFile(argument));
                }
            }
            Event::ReadFailed(error) => {
                self.pending_draft = None;
                self.read_error = Some(error);
            }
            Event::WriteFailed(error) => {
                self.dialogs.notice(tr("Can't save the change"), error);
            }
            Event::Found(components) => self.found.push(components),
            Event::BadFile(error) => self.dialogs.notice(tr("Can't read this file"), error),
        }
    }

    /// Asks about the next file read, once nothing else is being asked.
    fn offer(&mut self) {
        if self.dialogs.is_open() || self.found.is_empty() {
            return;
        }
        let components = self.found.remove(0);
        if components.is_empty() {
            self.dialogs
                .notice(tr("Can't read this file"), tr("It has no events."));
            return;
        }
        let Some(home) = self.home_calendar() else {
            self.cannot_add();
            return;
        };
        let name = self
            .calendars
            .source(&home)
            .map(|s| s.name.clone())
            .unwrap_or_default();
        let body = format!(
            "{} {}\n{}: {name}",
            tr("Events in the file:"),
            components.len(),
            tr("Calendar")
        );
        self.dialogs.present(Dialog::Confirm {
            heading: tr("Add its events to the calendar?").into(),
            body,
            accept: tr("Add").into(),
            ask: Confirm::Import,
        });
        self.importing = Some((home, components));
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::New => self.new_event(self.date, None),
            Command::Quick => self.focus_add = true,
            Command::Find => {
                self.searching = true;
                self.focus_search = true;
            }
            Command::Today => self.go(self.today()),
            Command::Previous => self.step(-1),
            Command::Next => self.step(1),
            Command::View(mode) => self.set_mode(mode),
            Command::Sidebar => {
                self.sidebar = !self.sidebar;
                self.settings.set_flag("sidebar", self.sidebar);
            }
            Command::Monday => {
                let monday = self.first_weekday != 0;
                self.first_weekday = if monday { 0 } else { 6 };
                self.settings.set_flag("monday", monday);
            }
            Command::NewCalendar => {
                self.turn += 1;
                self.card = Some((None, NameColor::new("", COLORS[0])));
            }
            Command::Refresh => (self.send)(Job::Load),
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Calendar").into(),
                comments: tr("Your events and appointments for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "calendar",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    // ----- moving around --------------------------------------------------------------------

    fn set_mode(&mut self, mode: Mode) {
        self.mode = mode;
        self.settings.set_text("view", mode.name());
        self.close_search();
    }

    fn close_search(&mut self) {
        self.searching = false;
        self.query.clear();
    }

    fn go(&mut self, date: Date) {
        self.date = date;
        self.close_search();
    }

    fn step(&mut self, by: i32) {
        let date = self.date;
        self.go(match self.mode {
            Mode::Day => date.plus_days(i64::from(by)),
            Mode::Week => date.plus_days(i64::from(by) * 7),
            Mode::Month => date.plus_months(by),
        });
    }

    /// The days the current view shows.
    pub fn range(&self) -> (Date, Date) {
        match self.mode {
            Mode::Day => (self.date, self.date),
            Mode::Week => {
                let first = self.date.week_start(self.first_weekday);
                (first, first.plus_days(6))
            }
            Mode::Month => {
                let grid = month_grid(self.date, self.first_weekday);
                (grid[0], grid[41])
            }
        }
    }

    pub fn heading(&self) -> (String, String) {
        let date = self.date;
        let month = |d: Date| capitalised(&dates::month_name(d.month));
        match self.mode {
            Mode::Day => (
                capitalised(&dates::long_date(date.month, date.day, date.weekday())),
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

    /// Events of the calendars that are shown, between two days.
    fn between(&self, from: Date, to: Date) -> Vec<Occurrence> {
        let mut found = occurrences(&self.entries, from, to, &self.zone);
        found.retain(|o| self.calendars.source(&o.calendar).is_none_or(|s| s.shown));
        found
    }

    /// What the search finds, a year back and two ahead, oldest first.
    pub fn results(&self) -> Vec<Occurrence> {
        let query = self.query.trim().to_lowercase();
        if query.is_empty() {
            return Vec::new();
        }
        let today = self.today();
        let mut found = self.between(today.plus_days(-365), today.plus_days(730));
        found.retain(|o| {
            o.summary.to_lowercase().contains(&query) || o.location.to_lowercase().contains(&query)
        });
        found.sort_by_key(|o| o.start);
        // A long series would fill the list with itself.
        found.truncate(300);
        found
    }

    /// What the views show: the days of the current one, or what the search finds.
    pub fn visible(&mut self) -> Rc<Vec<Occurrence>> {
        let (from, to, query) = if self.searching {
            // A year back and two ahead.
            let today = self.today();
            let query = self.query.trim().to_lowercase();
            // The search has its own days; today is kept so that midnight starts it again.
            (today, today, Some(query))
        } else {
            let (from, to) = self.range();
            (from, to, None)
        };
        if let Some(seen) = &self.seen {
            if seen.from == from && seen.to == to && seen.query == query {
                return seen.found.clone();
            }
        }
        let found = if query.is_some() {
            self.results()
        } else {
            self.between(from, to)
        };
        let found = Rc::new(found);
        self.seen = Some(Seen {
            from,
            to,
            query,
            found: found.clone(),
        });
        found
    }

    // ----- writing --------------------------------------------------------------------------

    fn writable(&self) -> Vec<Source> {
        self.calendars
            .sources
            .iter()
            .filter(|s| self.calendars.writable.contains(&s.uid))
            .cloned()
            .collect()
    }

    /// Where new events go: where the last one went, else the calendar that syncs with iCloud,
    /// else the personal one, else any.
    fn home_calendar(&self) -> Option<String> {
        let writable = &self.calendars.writable;
        let last = self.settings.text("calendar").unwrap_or_default();
        [last.as_str(), "nodalix-calendar", "system-calendar"]
            .iter()
            .find(|uid| writable.contains(**uid))
            .map(|uid| (*uid).to_string())
            .or_else(|| self.writable().first().map(|s| s.uid.clone()))
    }

    fn cannot_add(&mut self) {
        self.dialogs.notice(
            tr("Can't add an event"),
            tr("There is no calendar here that can be written to."),
        );
    }

    fn busy(&self) -> bool {
        self.dialogs.is_open()
            || self.editor.is_some()
            || self.card.is_some()
            || self.repeats.is_some()
    }

    fn visit_from_clock(&mut self, day: Date, create: bool) {
        // Raising an existing window must not retarget an edit or the quick-add line.
        if self.busy() || !self.adding.trim().is_empty() {
            return;
        }
        self.mode = Mode::Day;
        self.scroll_hours = true;
        self.go(day);
        self.pending_draft = create.then_some(day);
        self.start_pending_draft();
    }

    fn start_pending_draft(&mut self) {
        if !self.loaded {
            return;
        }
        let Some(day) = self.pending_draft.take() else {
            return;
        };
        if self.date == day && !self.busy() && self.adding.trim().is_empty() {
            self.new_event(day, None);
        }
    }

    fn new_event(&mut self, day: Date, minute: Option<u16>) {
        let Some(home) = self.home_calendar() else {
            self.cannot_add();
            return;
        };
        self.date = day;
        // An event made without clicking a time starts at nine.
        let draft = Draft::new(day, Some(minute.unwrap_or(9 * 60)));
        self.turn += 1;
        self.editor = Some(Editor::new(self.turn, draft, home, self.writable(), None));
    }

    fn create(&mut self, draft: &Draft, calendar: String) {
        let component = event::create(draft, &self.zone);
        // It shows at once; the server's signal brings it back as it was written.
        let text = component.serialize();
        self.entries
            .extend(event::group(&calendar, std::slice::from_ref(&text)));
        self.seen = None;
        (self.send)(Job::Create {
            calendar,
            component: text,
        });
    }

    /// Adds the event the typed line stands for, and shows its day.
    pub fn add(&mut self, text: &str) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        let Some(home) = self.home_calendar() else {
            self.cannot_add();
            return;
        };
        let draft = Draft::quick(text, self.today(), self.date);
        self.adding.clear();
        self.go(draft.start);
        self.create(&draft, home);
    }

    fn find(&self, occurrence: &Occurrence) -> Option<&Entry> {
        self.entries
            .iter()
            .find(|e| e.calendar == occurrence.calendar && e.uid == occurrence.uid)
    }

    fn open_event(&mut self, occurrence: &Occurrence) {
        let Some(entry) = self.find(occurrence).cloned() else {
            return;
        };
        let Some(draft) = entry.draft(occurrence) else {
            return;
        };
        if !self.calendars.writable.contains(&entry.calendar) {
            let first = occurrence.first;
            let mut text = vec![dates::short_date((
                first.year,
                i32::from(first.month),
                i32::from(first.day),
            ))];
            text.extend(
                [draft.location, draft.notes]
                    .into_iter()
                    .filter(|s| !s.is_empty()),
            );
            text.push(tr("This calendar can only be read.").to_string());
            self.dialogs.notice(draft.summary, text.join("\n"));
            return;
        }
        let calendar = entry.calendar.clone();
        self.turn += 1;
        self.editor = Some(Editor::new(
            self.turn,
            draft,
            calendar,
            self.writable(),
            Some((entry, occurrence.clone())),
        ));
    }

    /// An event dragged elsewhere.
    pub fn carry(&mut self, occurrence: &Occurrence, minutes: i64) {
        let Some(entry) = self.find(occurrence).cloned() else {
            return;
        };
        let Some(draft) = entry.draft(occurrence) else {
            return;
        };
        let calendar = entry.calendar.clone();
        let answer = Answer::Save(shifted(&draft, minutes), calendar);
        self.change(entry, occurrence.clone(), answer);
    }

    /// Carries out what was decided, asking first which occurrences of a series.
    fn change(&mut self, entry: Entry, occurrence: Occurrence, answer: Answer) {
        // A change of how it repeats can only be meant for all of them.
        let new_rule = match &answer {
            Answer::Save(draft, _) => entry
                .draft(&occurrence)
                .is_some_and(|before| before.repeat != draft.repeat),
            Answer::Delete => false,
        };
        if occurrence.recurring && !new_rule {
            self.repeats = Some((entry, occurrence, answer));
        } else {
            self.apply(&entry, &occurrence, answer, false);
        }
    }

    pub fn apply(&mut self, entry: &Entry, occurrence: &Occurrence, answer: Answer, one: bool) {
        let from = entry.calendar.clone();
        let uid = entry.uid.clone();
        let (draft, to) = match answer {
            Answer::Delete => {
                let rid = if one {
                    occurrence.rid.clone()
                } else {
                    self.entries.retain(|e| e.calendar != from || e.uid != uid);
                    self.seen = None;
                    String::new()
                };
                (self.send)(Job::Remove {
                    calendar: from,
                    uid,
                    rid,
                });
                return;
            }
            Answer::Save(draft, to) => (draft, to),
        };
        if one {
            if let Some(changed) = event::edit_one(entry, occurrence, &draft, &self.zone) {
                (self.send)(Job::Modify {
                    calendar: from,
                    component: changed.serialize(),
                    one: true,
                });
            }
            return;
        }
        let Some(master) = event::edit_all(entry, occurrence, &draft, &self.zone) else {
            return;
        };
        // Changed occurrences are tied to the old times: a new schedule drops them.
        let rescheduled = entry.draft(occurrence).is_some_and(|b| {
            (b.start, b.start_minute, b.all_day, b.repeat)
                != (draft.start, draft.start_minute, draft.all_day, draft.repeat)
        });
        let changed: Vec<&ical::Component> = entry
            .overrides
            .iter()
            .filter(|c| c.get("RECURRENCE-ID").is_some())
            .collect();
        // It shows where it was put without waiting for the server.
        self.seen = None;
        if let Some(kept) = self
            .entries
            .iter_mut()
            .find(|e| e.calendar == from && e.uid == uid)
        {
            kept.master = Some(master.clone());
            kept.calendar.clone_from(&to);
            if rescheduled {
                kept.overrides.clear();
            }
        }
        let master = master.serialize();
        if to != from {
            self.settings.set_text("calendar", &to);
            let changed = if rescheduled {
                Vec::new()
            } else {
                changed.iter().map(|c| c.serialize()).collect()
            };
            (self.send)(Job::Move {
                from,
                to,
                uid,
                master,
                changed,
            });
        } else if rescheduled && !changed.is_empty() {
            (self.send)(Job::Reschedule {
                calendar: from,
                uid,
                changed: changed
                    .iter()
                    .filter_map(|c| c.get("RECURRENCE-ID").map(|p| p.value.clone()))
                    .collect(),
                master,
            });
        } else {
            (self.send)(Job::Modify {
                calendar: from,
                component: master,
                one: false,
            });
        }
    }

    fn edited(&mut self, editor: Editor, answer: Answer) {
        match editor.target {
            Some((entry, occurrence)) => self.change(entry, occurrence, answer),
            None => {
                if let Answer::Save(draft, calendar) = answer {
                    self.settings.set_text("calendar", &calendar);
                    self.date = draft.start;
                    self.create(&draft, calendar);
                }
            }
        }
    }

    fn set_shown(&mut self, uid: &str) {
        let Some(source) = self.calendars.sources.iter_mut().find(|s| s.uid == uid) else {
            return;
        };
        let calendar = source.clone();
        source.shown = !source.shown;
        self.seen = None;
        let shown = source.shown;
        (self.send)(Job::SetShown { calendar, shown });
    }

    fn answer(&mut self, ask: Ask) {
        match ask {
            Ask::Open(occurrence) => self.open_event(&occurrence),
            Ask::New(day, minute) => self.new_event(day, minute),
            Ask::Select(day) => self.date = day,
            Ask::ShowDay(day) => {
                self.date = day;
                self.set_mode(Mode::Day);
            }
            Ask::Move(occurrence, minutes) => self.carry(&occurrence, minutes),
        }
    }

    // ----- showing --------------------------------------------------------------------------

    fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = nodalix_base::spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let monday = if self.first_weekday == 0 { "check" } else { "" };
        vec![
            vec![
                line("plus", tr("New calendar"), "", Command::NewCalendar),
                line(monday, tr("Week starts on Monday"), "", Command::Monday),
                line("refresh", tr("Refresh"), "<Control>r", Command::Refresh),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        let menu = self.menu();
        let (mut start, mut chosen, mut find) = (None, None, false);
        let mut view = Mode::ALL.iter().position(|m| *m == self.mode).unwrap_or(2);
        let mut switched = false;
        window::header(
            ui,
            look,
            row,
            "",
            "",
            |ui| {
                if widgets::icon_button(ui, look, "sidebar", tr("Sidebar")).clicked() {
                    start = Some(Command::Sidebar);
                }
                let today = ui.button(ui::RichText::new(tr("Today")).font(look.medium(13.0)));
                if today.clicked() {
                    start = Some(Command::Today);
                }
                if widgets::icon_button(ui, look, "chevron-left", tr("Previous")).clicked() {
                    start = Some(Command::Previous);
                }
                if widgets::icon_button(ui, look, "chevron-right", tr("Next")).clicked() {
                    start = Some(Command::Next);
                }
                if widgets::icon_button(ui, look, "plus", tr("New event")).clicked() {
                    start = Some(Command::New);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
                find = widgets::icon_button(ui, look, "search", tr("Search")).clicked();
                let names = [tr("Day"), tr("Week"), tr("Month")];
                switched = widgets::segmented(ui, look, vec2(210.0, 32.0), &names, &mut view);
            },
        );
        if switched {
            chosen = Some(Command::View(Mode::ALL[view]));
        }
        if find {
            chosen = Some(Command::Find);
        }
        if let Some(command) = start.or(chosen) {
            self.run(&ui.ctx().clone(), command);
        }
    }

    fn side(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        window::island(ui, look, area);
        let inner = area.shrink(8.0);
        let month =
            Rect::from_min_size(inner.min, vec2(inner.width(), mini::height(inner.width())));
        if let Some(day) = mini::show(ui, look, month, self.date, self.today(), self.first_weekday)
        {
            self.go(day);
        }
        let below = Rect::from_min_max(pos2(inner.left(), month.bottom() + 12.0), inner.max);
        let mut rest = ui.new_child(UiBuilder::new().id_salt("calendars").max_rect(below));
        rest.label(
            ui::RichText::new(tr("Calendars"))
                .font(look.strong(12.0))
                .color(look.quiet()),
        );
        let (mut toggle, mut edit) = (None, None);
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut rest, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for source in &self.calendars.sources {
                    match calendar_row(ui, look, source) {
                        Some(Touched::Box) => toggle = Some(source.uid.clone()),
                        Some(Touched::Edit) => edit = Some(source.clone()),
                        None => {}
                    }
                }
            });
        if let Some(uid) = toggle {
            self.set_shown(&uid);
        }
        if let Some(source) = edit {
            self.turn += 1;
            let card = NameColor::new(&source.name, &source.color);
            self.card = Some((Some(source), card));
        }
    }

    fn main(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        window::island(ui, look, area);
        let inner = area.shrink2(vec2(12.0, 10.0));
        let (title, subtitle) = self.heading();
        let title = ui.painter().text(
            inner.min + vec2(4.0, 0.0),
            Align2::LEFT_TOP,
            title,
            look.strong(22.0),
            look.ink(),
        );
        ui.painter().text(
            pos2(title.right() + 10.0, title.bottom() - 3.0),
            Align2::LEFT_BOTTOM,
            subtitle,
            look.regular(14.0),
            look.quiet(),
        );
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 38.0), inner.max);
        let mut body = Rect::from_min_max(
            pos2(inner.left(), inner.top() + 36.0),
            pos2(inner.right(), foot.top() - 8.0),
        );
        let trouble = self
            .read_error
            .as_ref()
            .map(|error| format!("{} {error}", tr("Can't read your calendars")))
            .or_else(|| {
                (!self.calendars.errors.is_empty()).then(|| self.calendars.errors.join(" "))
            });
        if let Some(trouble) = trouble {
            let ink = look.color(look.palette.status_danger_fg);
            let text = month::line_of(ui, &trouble, look.regular(12.0), ink, body.width());
            let height = text.size().y + 4.0;
            let said = Rect::from_min_size(body.min, vec2(body.width(), height));
            ui.painter().galley(body.min, text, ink);
            // It is only painted, so a screen reader is told what it says.
            ui.interact(said, Id::unique("trouble"), Sense::hover())
                .widget_info(|| WidgetInfo::labeled(Role::Label, true, &trouble));
            body.min.y += height;
        }
        if self.searching {
            self.search(ui, look, body);
        } else {
            self.view(ui, look, body);
        }
        self.add_row(ui, look, foot);
    }

    fn view(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let (from, _) = self.range();
        let found = self.visible();
        let shown = Shown {
            occurrences: &found,
            today: self.today(),
            selected: self.date,
            calendars: &self.calendars,
        };
        let ask = match self.mode {
            Mode::Month => month::show(ui, look, area, self.date, self.first_weekday, &shown),
            mode => {
                let count = if mode == Mode::Day { 1 } else { 7 };
                let days: Vec<Date> = (0..count).map(|n| from.plus_days(n)).collect();
                let scroll =
                    std::mem::take(&mut self.scroll_hours).then_some(7.0 * week::HOUR - 6.0);
                let (_, (hour, minute, _)) = when::wall(&self.zone, glib::real_time() / 1_000_000);
                let minute = u16::from(hour) * 60 + u16::from(minute);
                week::show(ui, look, area, &days, &shown, scroll, minute)
            }
        };
        if let Some(ask) = ask {
            self.answer(ask);
            ui.ctx().request_repaint();
        }
    }

    fn search(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let mut child = ui.new_child(UiBuilder::new().id_salt("search").max_rect(area));
        let field = forms::field(&mut child, look, &mut self.query, tr("Search events"), 1);
        if std::mem::take(&mut self.focus_search) {
            field.request_focus();
        }
        child.add_space(8.0);
        let found = self.visible();
        if found.is_empty() {
            if !self.query.trim().is_empty() {
                let below = Rect::from_min_max(pos2(area.left(), child.cursor().top()), area.max);
                widgets::empty(&child, look, below, "search", tr("No events found."));
            }
            return;
        }
        let mut open = None;
        let shown = Shown {
            occurrences: &found,
            today: self.today(),
            selected: self.date,
            calendars: &self.calendars,
        };
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 4.0;
                for (at, occurrence) in found.iter().enumerate() {
                    let height = look.size(24.0);
                    let (rect, _) =
                        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                    let day = occurrence.first;
                    ui.painter().text(
                        pos2(rect.left() + 4.0, rect.center().y),
                        Align2::LEFT_CENTER,
                        dates::short_date((day.year, i32::from(day.month), i32::from(day.day))),
                        look.regular(12.5),
                        look.quiet(),
                    );
                    let place = Rect::from_min_max(rect.min + vec2(130.0, 0.0), rect.max);
                    let id = ui.scope_id().with(("result", at));
                    let color = shown.color(occurrence);
                    if month::chip(ui, look, place, id, occurrence, color).clicked() {
                        open = Some(occurrence.clone());
                    }
                }
            });
        if let Some(occurrence) = open {
            self.open_event(&occurrence);
            child.ctx().request_repaint();
        }
    }

    fn add_row(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        let (response, entered) = forms::add_line(
            ui,
            look,
            row,
            add_field(),
            &mut self.adding,
            tr("New event. Try “Lunch with Ana friday at 14:00”"),
            tr("Quick event"),
        );
        if entered {
            let text = self.adding.clone();
            self.add(&text);
            ui.ctx().request_repaint();
        }
        if std::mem::take(&mut self.focus_add) {
            response.request_focus();
        }
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        self.header(ui, look, header);
        let mut main = content;
        // The sidebar slides in and out.
        let open = ui
            .ctx()
            .animate_bool_responsive(Id::unique("sidebar"), self.sidebar);
        if open > 0.0 {
            let side = Rect::from_min_size(content.min, vec2(SIDEBAR, content.height()))
                .translate(vec2(-(SIDEBAR + window::GAP) * (1.0 - open), 0.0));
            self.side(ui, look, side);
            main.min.x = side.right() + window::GAP;
        }
        self.main(ui, look, main);
        window::edges(ui);
    }

    fn cards(&mut self, ctx: &ui::Context, look: &Look) {
        if let Some(editor) = &mut self.editor {
            let (answer, close) = editor.show(ctx, look);
            if close || answer.is_some() {
                let editor = self.editor.take();
                // The card is still on screen until another frame is drawn.
                ctx.request_repaint();
                if let (Some(editor), Some(answer)) = (editor, answer) {
                    self.edited(editor, answer);
                }
            }
        }
        if let Some((target, card)) = &mut self.card {
            let id = Id::unique(("calendar card", self.turn));
            let (title, accept) = if target.is_some() {
                (tr("Edit calendar"), tr("Save"))
            } else {
                (tr("New calendar"), tr("Create"))
            };
            let words = Buttons {
                accept,
                cancel: tr("Cancel"),
                delete: target.is_some().then(|| tr("Delete calendar")),
            };
            let outcome = card.show(ctx, look, id, title, tr("Name"), words);
            if !matches!(outcome, Outcome::Open) {
                let target = self.card.take().and_then(|(target, _)| target);
                ctx.request_repaint();
                self.calendar_decided(target, outcome);
            }
        }
        if self.repeats.is_some() {
            self.which(ctx, look);
        }
    }

    fn calendar_decided(&mut self, target: Option<Source>, outcome: Outcome) {
        match (target, outcome) {
            (None, Outcome::Accepted(name, color)) => {
                (self.send)(Job::NewCalendar { name, color });
            }
            (Some(calendar), Outcome::Accepted(name, color)) => {
                (self.send)(Job::EditCalendar {
                    calendar,
                    name,
                    color,
                });
            }
            (Some(calendar), Outcome::Deleted) => {
                self.dialogs.present(Dialog::Confirm {
                    heading: format!("{} “{}”?", tr("Delete calendar"), calendar.name),
                    body: tr("The calendar and its events are deleted.").into(),
                    accept: tr("Delete").into(),
                    ask: Confirm::DeleteCalendar,
                });
                self.deleting = Some(calendar);
            }
            _ => {}
        }
    }

    /// Asks whether a change to a repeating event is for one occurrence or for all.
    fn which(&mut self, ctx: &ui::Context, look: &Look) {
        let Some((_, _, answer)) = &self.repeats else {
            return;
        };
        let body = if matches!(answer, Answer::Delete) {
            tr("Delete only this one, or every one?")
        } else {
            tr("Change only this one, or every one?")
        };
        let mut chosen = None;
        let id = Id::unique(("repeats", self.turn));
        let left = sheet(ctx, look, id, 400.0, |ui| {
            heading(ui, look, tr("This event repeats"));
            ui.label(ui::RichText::new(body).color(look.quiet()));
            let words = Buttons {
                accept: tr("Only this one"),
                cancel: tr("All events"),
                delete: Some(tr("Cancel")),
            };
            let pressed = forms::foot(ui, look, words, true);
            if pressed.accept {
                chosen = Some(Some(true));
            } else if pressed.cancel {
                chosen = Some(Some(false));
            } else if pressed.delete {
                chosen = Some(None);
            }
        });
        if left && chosen.is_none() {
            chosen = Some(None);
        }
        if let Some(chosen) = chosen {
            ctx.request_repaint();
            if let Some((entry, occurrence, answer)) = self.repeats.take() {
                if let Some(one) = chosen {
                    self.apply(&entry, &occurrence, answer, one);
                }
            }
        }
    }
}

enum Touched {
    Box,
    Edit,
}

/// A calendar in the sidebar: its colour as a box that shows or hides it.
fn calendar_row(ui: &mut Ui, look: &Look, source: &Source) -> Option<Touched> {
    let mut touched = None;
    let height = look.size(32.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let shown = source.shown;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, shown, &source.name));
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
    let color = widgets::hex(&source.color);
    let mark = Rect::from_center_size(pos2(rect.left() + 17.0, rect.center().y), vec2(15.0, 15.0));
    let round = CornerRadius::same(5);
    let filled = ui
        .ctx()
        .animate_bool_responsive(response.id.with("shown"), shown);
    ui.painter().rect_stroke(
        mark,
        round,
        ui::Stroke::new(1.5, color),
        ui::StrokeKind::Inside,
    );
    if filled > 0.0 {
        ui.painter()
            .rect_filled(mark, round, color.gamma_multiply(filled));
        widgets::icon(
            ui,
            mark.shrink(2.0),
            "check",
            ui::Color32::WHITE.gamma_multiply(filled),
        );
    }
    let room = rect.width() - 70.0;
    let name = month::line_of(ui, &source.name, look.regular(13.5), look.ink(), room);
    ui.painter().galley(
        pos2(rect.left() + 32.0, rect.center().y - name.size().y / 2.0),
        name,
        look.ink(),
    );
    let response = if source.account.is_empty() {
        response
    } else {
        response.on_hover_text(&source.account)
    };
    if source.removable {
        let spot = Rect::from_min_size(
            pos2(rect.right() - 32.0, rect.top()),
            vec2(30.0, rect.height()),
        );
        let edit = ui.interact(spot, Id::unique(("edit", &source.uid)), Sense::click());
        let label = format!("{}: {}", tr("Edit calendar"), source.name);
        edit.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        // It stays out of the way until the row or itself is reached.
        let seen = hover.max(if edit.hovered() || edit.has_focus() {
            1.0
        } else {
            0.0
        });
        widgets::icon(
            ui,
            Rect::from_center_size(spot.center(), vec2(15.0, 15.0)),
            "edit",
            look.quiet().gamma_multiply(seen),
        );
        if edit.clicked() {
            touched = Some(Touched::Edit);
        }
    }
    if response.clicked() && touched.is_none() {
        touched = Some(Touched::Box);
    }
    touched
}

impl Screen for Calendar {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        while let Some(event) = self.events.as_ref().and_then(|e| e.try_recv().ok()) {
            self.handle(event);
        }
        let ctx = ui.ctx().clone();
        if !self.busy() {
            self.offer();
            if let Some(command) = accel::first(&ctx, KEYS) {
                self.run(&ctx, command);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.close_search();
                self.adding.clear();
            }
        }
        // The line of "now" moves, and at midnight the day changes.
        ctx.request_repaint_after(Duration::from_secs(60));
        self.draw(ui, shell);
        self.cards(&ctx, &shell.look);
        match self.dialogs.show(&ctx, &shell.look, tr) {
            Some(Told::Yes(Confirm::DeleteCalendar)) => {
                if let Some(calendar) = self.deleting.take() {
                    (self.send)(Job::DeleteCalendar(calendar));
                }
            }
            Some(Told::Yes(Confirm::Import)) => {
                if let Some((calendar, components)) = self.importing.take() {
                    (self.send)(Job::Import {
                        calendar,
                        components,
                    });
                }
            }
            _ => {}
        }
    }

    fn open(&mut self, arguments: &[String], _shell: &mut Shell) {
        for argument in arguments {
            if argument.starts_with("nodalix-calendar:") {
                if let Some(day) = argument.strip_prefix(DAY_URI).and_then(day_argument) {
                    self.visit_from_clock(day, false);
                } else if let Some(day) = argument.strip_prefix(NEW_URI).and_then(day_argument) {
                    self.visit_from_clock(day, true);
                }
                continue;
            }
            if self.loaded {
                (self.send)(Job::ReadFile(argument.clone()));
            } else {
                self.waiting.push(argument.clone());
            }
        }
    }

    fn title(&self) -> String {
        tr("Calendar").to_string()
    }
}
