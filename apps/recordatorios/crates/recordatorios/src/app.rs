//! The window: the smart lists and the person's own on the left, the reminders on the right.

use std::collections::HashMap;
use std::sync::mpsc;
use std::time::Duration;

use glib::TimeZone;
use nodalix_base::{dates, format_time};
use nodalix_nui::dialogs::{Answer, Dialog, Dialogs};
use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align, Align2, Color32, CornerRadius, Id, Key, Layout, Modifiers, Rect, Role,
    Sense, Stroke, Ui, UiBuilder, ViewportCommand, WidgetInfo,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};
use nodalix_pim::date::Date;
use nodalix_pim::eds::{Snapshot, Source};
use nodalix_pim::task::{self, Task};
use nodalix_pim::when;
use recordatorios_core::{quick, View};

use crate::i18n::{tr, SECTIONS};
use crate::sheets::{ListSheet, ListSheetAnswer, TaskSheet, TaskSheetAnswer};
use crate::store::{Event, Job, Store};

/// Width of the sidebar.
const SIDEBAR: f32 = 250.0;
/// How long a ticked reminder stays before it leaves a list of things to do.
pub const LINGER: f64 = 1.2;

/// The smart lists, each with its label and icon.
const CARDS: &[(View, &str, &str)] = &[
    (View::Today, "Today", "calendar"),
    (View::Scheduled, "Scheduled", "clock"),
    (View::All, "All", "inbox"),
    (View::Flagged, "Flagged", "flag"),
    (View::Completed, "Completed", "check"),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    New,
    NewList,
    EditList,
    DeleteList,
    ShowDone,
    Refresh,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>n", Command::New),
    ("<Control><Shift>n", Command::NewList),
    ("<Control>h", Command::ShowDone),
    ("<Control>r", Command::Refresh),
    ("F5", Command::Refresh),
    ("<Control>w", Command::Close),
];

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    DeleteList,
}

fn now() -> i64 {
    glib::real_time() / 1_000_000
}

pub struct Reminders {
    send: Box<dyn Fn(Job)>,
    events: Option<mpsc::Receiver<Event>>,
    pub lists: Snapshot,
    pub tasks: Vec<Task>,
    loaded: bool,
    read_error: Option<String>,
    pub view: View,
    pub show_done: bool,
    /// What is being typed at the foot.
    adding: String,
    focus_add: bool,
    /// The reminders just ticked, and when they leave.
    leaving: HashMap<String, f64>,
    task_sheet: Option<TaskSheet>,
    list_sheet: Option<ListSheet>,
    /// The list asked about before deleting it.
    deleting: Option<Source>,
    dialogs: Dialogs<Ask>,
    zone: TimeZone,
    /// Counts sheets, so that each one starts fresh.
    turn: u64,
}

fn add_field() -> Id {
    Id::unique("new reminder")
}

impl Reminders {
    pub fn new(shell: &mut Shell) -> Self {
        let (store, events) = Store::start(shell.ctx.clone());
        let mut this = Self::with(Box::new(move |job| store.send(job)), TimeZone::local());
        this.events = Some(events);
        this
    }

    /// `send` takes what has to be written; the clock is that of `zone`.
    pub fn with(send: Box<dyn Fn(Job)>, zone: TimeZone) -> Self {
        Self {
            send,
            events: None,
            lists: Snapshot::default(),
            tasks: Vec::new(),
            loaded: false,
            read_error: None,
            view: View::Today,
            show_done: false,
            adding: String::new(),
            focus_add: true,
            leaving: HashMap::new(),
            task_sheet: None,
            list_sheet: None,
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
                self.tasks = snapshot
                    .objects
                    .iter()
                    .flat_map(|(uid, objects)| task::read(uid, objects))
                    .collect();
                self.lists = *snapshot;
                self.loaded = true;
                self.read_error = None;
                // A list that was deleted elsewhere is not there to show.
                if let View::List(uid) = &self.view {
                    if !self.lists.sources.is_empty() && self.lists.source(uid).is_none() {
                        self.view = View::All;
                    }
                }
            }
            Event::ReadFailed(error) => self.read_error = Some(error),
            Event::WriteFailed(error) => {
                self.dialogs.notice(tr("Can't save the change"), error);
            }
        }
    }

    /// The list being shown, when it is one of the person's and not a smart one.
    pub fn current(&self) -> Option<&Source> {
        match &self.view {
            View::List(uid) => self.lists.source(uid),
            _ => None,
        }
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::New => self.focus_add = true,
            Command::NewList => {
                self.turn += 1;
                self.list_sheet = Some(ListSheet::new(self.turn, None));
            }
            Command::EditList => {
                if let Some(list) = self.current().cloned() {
                    self.turn += 1;
                    self.list_sheet = Some(ListSheet::new(self.turn, Some(list)));
                }
            }
            Command::DeleteList => {
                if let Some(list) = self.current().filter(|s| s.removable).cloned() {
                    self.dialogs.present(Dialog::Confirm {
                        heading: format!("{} “{}”?", tr("Delete list"), list.name),
                        body: tr("The list and its reminders are deleted.").into(),
                        accept: tr("Delete").into(),
                        ask: Ask::DeleteList,
                    });
                    self.deleting = Some(list);
                }
            }
            Command::ShowDone => self.show_done = !self.show_done,
            Command::Refresh => (self.send)(Job::Load),
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Reminders").into(),
                comments: tr("Lists of things to do for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "check",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    // ----- writing --------------------------------------------------------------------------

    /// Where a reminder goes when the view does not say.
    fn home_list(&self) -> Option<String> {
        let writable = &self.lists.writable;
        if let View::List(uid) = &self.view {
            return writable.contains(uid).then(|| uid.clone());
        }
        writable.get("system-task-list").cloned().or_else(|| {
            self.lists
                .sources
                .iter()
                .find(|s| writable.contains(&s.uid))
                .map(|s| s.uid.clone())
        })
    }

    pub fn add(&mut self, text: &str) {
        if text.trim().is_empty() {
            return;
        }
        let Some(list) = self.home_list() else {
            self.dialogs.notice(
                tr("Can't add a reminder"),
                tr("There is no list here that can be written to."),
            );
            return;
        };
        let today = self.today();
        let draft = self.view.draft(quick(text, today), today);
        let component = task::create(&draft, &self.zone);
        // It shows at once; the server's signal brings it back as it was written.
        self.tasks.push(Task {
            list: list.clone(),
            component: component.clone(),
        });
        self.adding.clear();
        (self.send)(Job::Create {
            list,
            component: component.serialize(),
        });
    }

    /// Ticks or unticks the reminder at `at` of `tasks`.
    fn tick(&mut self, at: usize, done: bool, time: f64) {
        let Some(task) = self.tasks.get_mut(at) else {
            return;
        };
        let component = task.ticked(done, now(), &self.zone);
        (self.send)(Job::Modify {
            list: task.list.clone(),
            component: component.serialize(),
        });
        task.component = component;
        if done {
            self.leaving.insert(task.uid(), time + LINGER);
        } else {
            self.leaving.remove(&task.uid());
        }
    }

    fn edit(&mut self, at: usize) {
        let Some(task) = self.tasks.get(at) else {
            return;
        };
        if !self.lists.writable.contains(&task.list) {
            return;
        }
        let lists: Vec<Source> = self
            .lists
            .sources
            .iter()
            .filter(|s| self.lists.writable.contains(&s.uid))
            .cloned()
            .collect();
        self.turn += 1;
        self.task_sheet = Some(TaskSheet::new(
            self.turn,
            task.clone(),
            lists,
            self.today(),
            &self.zone,
        ));
    }

    fn save(&mut self, answer: TaskSheetAnswer) {
        match answer {
            TaskSheetAnswer::Delete(task) => {
                let uid = task.uid();
                self.tasks.retain(|t| t.uid() != uid);
                (self.send)(Job::Remove {
                    list: task.list,
                    uid,
                });
            }
            TaskSheetAnswer::Save(task, draft, list) => {
                let component = task.edited(&draft, &self.zone);
                let uid = task.uid();
                if let Some(kept) = self.tasks.iter_mut().find(|t| t.uid() == uid) {
                    kept.component = component.clone();
                    kept.list.clone_from(&list);
                }
                (self.send)(if list == task.list {
                    Job::Modify {
                        list,
                        component: component.serialize(),
                    }
                } else {
                    Job::Move {
                        from: task.list,
                        to: list,
                        uid,
                        component: component.serialize(),
                    }
                });
            }
        }
    }

    // ----- showing --------------------------------------------------------------------------

    /// The places in `tasks` of what the view shows, in order.
    pub fn shown(&self, time: f64) -> Vec<usize> {
        let today = self.today();
        let mut shown: Vec<Task> = self
            .tasks
            .iter()
            .filter(|t| {
                self.view.holds(t, today, &self.zone, self.show_done)
                    || self
                        .leaving
                        .get(&t.uid())
                        .is_some_and(|until| *until > time)
            })
            .cloned()
            .collect();
        task::sort(&mut shown, &self.zone);
        shown
            .iter()
            .filter_map(|s| {
                let uid = s.uid();
                self.tasks
                    .iter()
                    .position(|t| t.list == s.list && t.uid() == uid)
            })
            .collect()
    }

    fn title_of(&self, view: &View) -> String {
        match view {
            View::List(uid) => self
                .lists
                .source(uid)
                .map(|s| s.name.clone())
                .unwrap_or_default(),
            other => CARDS
                .iter()
                .find(|(v, _, _)| v == other)
                .map_or_else(String::new, |(_, label, _)| tr(label).to_string()),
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
        let done = if self.show_done { "check" } else { "" };
        let mut lists = vec![line(
            "plus",
            tr("New list"),
            "<Control><Shift>n",
            Command::NewList,
        )];
        if let Some(current) = self.current() {
            lists.push(line("edit", tr("Edit list"), "", Command::EditList));
            if current.removable {
                lists.push(line("delete", tr("Delete list"), "", Command::DeleteList));
            }
        }
        vec![
            lists,
            vec![
                line(done, tr("Show completed"), "<Control>h", Command::ShowDone),
                line("refresh", tr("Refresh"), "<Control>r", Command::Refresh),
            ],
            vec![
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    fn sidebar(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let today = self.today();
        let mut go = None;
        let width = (area.width() - window::GAP) / 2.0;
        for (at, (view, label, icon)) in CARDS.iter().enumerate() {
            let wide = at == CARDS.len() - 1 && at % 2 == 0;
            let min = area.min
                + vec2(
                    (at % 2) as f32 * (width + window::GAP),
                    (at / 2) as f32 * 66.0,
                );
            let size = vec2(if wide { area.width() } else { width }, 58.0);
            let count = view.count(&self.tasks, today, &self.zone);
            let card = Card {
                label: tr(label),
                icon,
                count,
                chosen: self.view == *view,
            };
            if card.show(ui, look, Rect::from_min_size(min, size)) {
                go = Some(view.clone());
            }
        }
        let below = Rect::from_min_max(area.min + vec2(0.0, 3.0 * 66.0 + 4.0), area.max);
        let mut rest = ui.new_child(UiBuilder::new().id_salt("lists").max_rect(below));
        rest.label(
            ui::RichText::new(tr("My lists"))
                .font(look.strong(12.0))
                .color(look.quiet()),
        );
        let mut new_list = false;
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut rest, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for source in &self.lists.sources {
                    let view = View::List(source.uid.clone());
                    let count = view.count(&self.tasks, today, &self.zone);
                    let chosen = self.view == view;
                    let response =
                        widgets::row(ui, look, "", &source.name, &count.to_string(), chosen);
                    let dot = pos2(response.rect.left() + 17.0, response.rect.center().y);
                    ui.painter()
                        .circle_filled(dot, 6.0, widgets::hex(&source.color));
                    let response = if source.account.is_empty() {
                        response
                    } else {
                        response.on_hover_text(&source.account)
                    };
                    if response.clicked() {
                        go = Some(view);
                    }
                }
                if widgets::row(ui, look, "plus", tr("New list"), "", false).clicked() {
                    new_list = true;
                }
            });
        if let Some(view) = go {
            self.view = view;
        }
        if new_list {
            self.run(ui.ctx(), Command::NewList);
        }
    }

    fn list(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        window::island(ui, look, area);
        let inner = area.shrink2(vec2(16.0, 12.0));
        ui.painter().text(
            inner.min,
            Align2::LEFT_TOP,
            self.title_of(&self.view),
            look.strong(24.0),
            look.ink(),
        );
        let foot = Rect::from_min_max(pos2(inner.left(), inner.bottom() - 38.0), inner.max);
        let body = Rect::from_min_max(
            pos2(inner.left(), inner.top() + 42.0),
            pos2(inner.right(), foot.top() - 8.0),
        );
        let time = ui.input(|i| i.time);
        self.leaving.retain(|_, until| *until > time);
        if let Some(next) = self.leaving.values().copied().reduce(f64::min) {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64((next - time).max(0.0)));
        }
        let shown = self.shown(time);
        let trouble = self
            .read_error
            .as_ref()
            .map(|error| format!("{}\n{error}", tr("Can't read your reminders")))
            .or_else(|| (!self.lists.errors.is_empty()).then(|| self.lists.errors.join("\n")));
        if shown.is_empty() {
            let text = match &trouble {
                Some(text) => text.clone(),
                None if !self.loaded => tr("Loading…").to_string(),
                None => tr("Nothing here.").to_string(),
            };
            widgets::empty(ui, look, body, "check", &text);
        } else {
            self.rows(ui, look, body, &shown, trouble);
        }
        self.add_row(ui, look, foot);
    }

    fn rows(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        body: Rect,
        shown: &[usize],
        trouble: Option<String>,
    ) {
        let today = self.today();
        let time = ui.input(|i| i.time);
        let mut tick = None;
        let mut edit = None;
        let mut child = ui.new_child(UiBuilder::new().id_salt("reminders").max_rect(body));
        ui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                if let Some(trouble) = &trouble {
                    let ink = look.color(look.palette.status_danger_fg);
                    ui.label(ui::RichText::new(trouble).color(ink));
                }
                for at in shown.iter().copied() {
                    let Some(task) = self.tasks.get(at) else {
                        continue;
                    };
                    let row = Row {
                        task,
                        title: task.title(),
                        meta: self.meta(task, today),
                        overdue: task.overdue(now(), &self.zone),
                        color: self
                            .lists
                            .source(&task.list)
                            .map_or(look.faint(), |s| widgets::hex(&s.color)),
                        writable: self.lists.writable.contains(&task.list),
                    };
                    match row.show(ui, look) {
                        Some(Touched::Box) => tick = Some((at, !task.done())),
                        Some(Touched::Row) => edit = Some(at),
                        None => {}
                    }
                }
            });
        if let Some((at, done)) = tick {
            self.tick(at, done, time);
            ui.ctx().request_repaint();
        }
        if let Some(at) = edit {
            self.edit(at);
        }
    }

    fn meta(&self, task: &Task, today: Date) -> String {
        let mut meta = Vec::new();
        if let Some((day, minute)) = task.due(&self.zone) {
            let mut due = if day == today {
                tr("Today").to_string()
            } else if day == today.plus_days(1) {
                tr("Tomorrow").to_string()
            } else {
                dates::short_date((day.year, i32::from(day.month), i32::from(day.day)))
            };
            if let Some(minute) = minute {
                due = format!("{due}, {}", format_time(minute));
            }
            meta.push(due);
        }
        if task.component.get("RRULE").is_some() {
            meta.push(tr("Repeats").to_string());
        }
        // Outside its own list, say which one it is from.
        if !matches!(self.view, View::List(_)) {
            if let Some(list) = self.lists.source(&task.list) {
                meta.push(list.name.clone());
            }
        }
        let notes = task.component.text("DESCRIPTION");
        if let Some(first) = notes.lines().find(|l| !l.trim().is_empty()) {
            meta.push(first.to_string());
        }
        meta.join(" · ")
    }

    fn add_row(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        ui.painter().rect_filled(
            row,
            CornerRadius::same(10),
            look.color(look.palette.surface_sunken),
        );
        widgets::icon(
            ui,
            Rect::from_center_size(pos2(row.left() + 18.0, row.center().y), vec2(16.0, 16.0)),
            "plus",
            look.quiet(),
        );
        let field = Rect::from_min_max(row.min + vec2(34.0, 0.0), row.max - vec2(10.0, 0.0));
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt("add")
                .max_rect(field)
                .layout(Layout::left_to_right(Align::Center)),
        );
        let response = child.add(
            ui::TextEdit::singleline(&mut self.adding)
                .id(add_field())
                .frame(ui::Frame::NONE)
                .margin(ui::Margin::ZERO)
                .align(Align2::LEFT_CENTER)
                .hint_text(tr("New reminder. Try “Call Ana friday at 18:00”"))
                .desired_width(field.width())
                .min_size(vec2(field.width(), 22.0)),
        );
        child
            .ctx()
            .accesskit_node_builder(add_field(), |node| node.set_label(tr("New reminder")));
        // Taken, not only read: a notice this opens must not be closed by the same Enter.
        if response.lost_focus() && child.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter))
        {
            let text = self.adding.clone();
            self.add(&text);
            response.request_focus();
        }
        if std::mem::take(&mut self.focus_add) {
            response.request_focus();
        }
    }

    fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let menu = self.menu();
        let (mut new, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            header,
            tr("Reminders"),
            "",
            |ui| {
                if widgets::icon_button(ui, look, "new-item", tr("New reminder")).clicked() {
                    new = Some(Command::New);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        if let Some(command) = new.or(chosen) {
            self.run(&ui.ctx().clone(), command);
        }
        let side = Rect::from_min_size(content.min, vec2(SIDEBAR - window::GAP, content.height()));
        self.sidebar(ui, look, side);
        let main = Rect::from_min_max(pos2(side.right() + window::GAP, content.top()), content.max);
        self.list(ui, look, main);
        window::edges(ui);
    }

    fn sheets(&mut self, ctx: &ui::Context, look: &Look) {
        if let Some(sheet) = &mut self.task_sheet {
            let (answer, close) = sheet.show(ctx, look);
            if close || answer.is_some() {
                self.task_sheet = None;
                self.focus_add = true;
                // The card is still on screen until another frame is drawn.
                ctx.request_repaint();
            }
            if let Some(answer) = answer {
                self.save(answer);
            }
        }
        if let Some(sheet) = &mut self.list_sheet {
            let (answer, close) = sheet.show(ctx, look);
            if close || answer.is_some() {
                self.list_sheet = None;
                self.focus_add = true;
                ctx.request_repaint();
            }
            match answer {
                Some(ListSheetAnswer::New(name, color)) => {
                    (self.send)(Job::NewList { name, color });
                }
                Some(ListSheetAnswer::Edit(list, name, color)) => {
                    (self.send)(Job::EditList { list, name, color });
                }
                None => {}
            }
        }
    }
}

/// One of the smart lists, as a card.
struct Card {
    label: &'static str,
    icon: &'static str,
    count: usize,
    chosen: bool,
}

impl Card {
    fn show(&self, ui: &mut Ui, look: &Look, rect: Rect) -> bool {
        let response = ui.interact(rect, Id::unique(("card", self.label)), Sense::click());
        let enabled = ui.is_enabled();
        response
            .widget_info(|| WidgetInfo::selected(Role::Button, enabled, self.chosen, self.label));
        let ctx = ui.ctx();
        let chosen = ctx.animate_bool_responsive(response.id.with("chosen"), self.chosen);
        let hover = ctx.animate_bool_responsive(response.id.with("hover"), response.hovered());
        let palette = &look.palette;
        let fill = look
            .color(palette.surface_panel)
            .lerp_to_gamma(look.color(palette.accent_default), chosen);
        let ink = if self.chosen {
            look.color(palette.text_on_accent)
        } else {
            look.ink()
        };
        let round = CornerRadius::same(12);
        ui.painter().rect_filled(rect, round, fill);
        ui.painter()
            .rect_filled(rect, round, look.ink().gamma_multiply(0.05 * hover));
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, round, theme::focus_ring(look), ui::StrokeKind::Inside);
        }
        widgets::icon(
            ui,
            Rect::from_min_size(rect.min + vec2(10.0, 9.0), vec2(18.0, 18.0)),
            self.icon,
            ink,
        );
        ui.painter().text(
            rect.right_top() + vec2(-12.0, 8.0),
            Align2::RIGHT_TOP,
            self.count,
            look.strong(19.0),
            ink,
        );
        ui.painter().text(
            rect.left_bottom() + vec2(10.0, -8.0),
            Align2::LEFT_BOTTOM,
            self.label,
            look.medium(12.0),
            ink,
        );
        response.clicked()
    }
}

enum Touched {
    Box,
    Row,
}

/// A reminder in the list.
struct Row<'a> {
    task: &'a Task,
    title: String,
    meta: String,
    overdue: bool,
    color: Color32,
    writable: bool,
}

impl Row<'_> {
    fn show(&self, ui: &mut Ui, look: &Look) -> Option<Touched> {
        let done = self.task.done();
        let room = ui.available_width() - 70.0;
        let mut job = ui::text::LayoutJob::default();
        let mut format = ui::TextFormat {
            font_id: look.regular(14.5),
            color: if done { look.faint() } else { look.ink() },
            ..Default::default()
        };
        if done {
            format.strikethrough = Stroke::new(1.0, look.faint());
        }
        job.append(&self.title, 0.0, format);
        job.wrap.max_width = room;
        let title = ui.painter().layout_job(job);
        let meta = (!self.meta.is_empty()).then(|| {
            let ink = if self.overdue {
                look.color(look.palette.status_danger_fg)
            } else {
                look.quiet()
            };
            let mut job =
                ui::text::LayoutJob::simple_singleline(self.meta.clone(), look.regular(12.0), ink);
            job.wrap = ui::text::TextWrapping::truncate_at_width(room);
            ui.painter().layout_job(job)
        });
        let text_height = title.size().y + meta.as_ref().map_or(0.0, |m| m.size().y + 2.0);
        let height = (text_height + 16.0).max(40.0);
        let (rect, row) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        let uid = self.task.uid();
        let enabled = ui.is_enabled();
        row.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &self.title));
        let hover = ui
            .ctx()
            .animate_bool_responsive(row.id.with(&uid), row.hovered() || row.has_focus());
        ui.painter()
            .rect_filled(rect, 8.0, theme::row_fill(look, hover, false));
        ui.painter().hline(
            rect.x_range().shrink(6.0),
            rect.bottom(),
            Stroke::new(1.0, look.color(look.palette.border_subtle)),
        );

        // The round box, over the row.
        let at = pos2(rect.left() + 18.0, rect.center().y);
        let hit = Rect::from_center_size(at, vec2(30.0, 30.0));
        let sense = if self.writable {
            Sense::click()
        } else {
            Sense::hover()
        };
        let tick = ui.interact(hit, Id::unique(("tick", &uid)), sense);
        tick.widget_info(|| {
            let label = format!("{}: {}", tr("Completed"), self.title);
            WidgetInfo::selected(Role::CheckBox, self.writable, done, label)
        });
        let filled = ui.ctx().animate_bool_responsive(tick.id, done);
        let ring = if done { self.color } else { look.faint() };
        ui.painter().circle_stroke(at, 9.0, Stroke::new(1.5, ring));
        if filled > 0.0 {
            ui.painter().circle_filled(at, 9.0 * filled, self.color);
            let mark = [vec2(-4.0, 0.0), vec2(-1.0, 3.0), vec2(4.5, -3.0)]
                .map(|o| at + o * filled)
                .to_vec();
            ui.painter()
                .add(ui::Shape::line(mark, Stroke::new(2.0, Color32::WHITE)));
        }

        let left = rect.left() + 38.0;
        let top = rect.center().y - text_height / 2.0;
        let under = top + title.size().y + 2.0;
        ui.painter().galley(pos2(left, top), title, look.ink());
        if let Some(meta) = meta {
            ui.painter().galley(pos2(left, under), meta, look.quiet());
        }
        if self.task.flagged() {
            let flag = Rect::from_center_size(
                pos2(rect.right() - 16.0, rect.center().y),
                vec2(15.0, 15.0),
            );
            widgets::icon(ui, flag, "flag", look.color(look.palette.status_warning_fg));
        }
        if tick.clicked() {
            Some(Touched::Box)
        } else if row.clicked() {
            Some(Touched::Row)
        } else {
            None
        }
    }
}

impl Screen for Reminders {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        while let Some(event) = self.events.as_ref().and_then(|e| e.try_recv().ok()) {
            self.handle(event);
        }
        let ctx = ui.ctx().clone();
        let busy = self.dialogs.is_open() || self.task_sheet.is_some() || self.list_sheet.is_some();
        if !busy {
            if let Some(command) = accel::first(&ctx, KEYS) {
                self.run(&ctx, command);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.adding.clear();
            }
        }
        // "Today" and "overdue" move on with the clock.
        ctx.request_repaint_after(Duration::from_secs(60));
        self.draw(ui, shell);
        self.sheets(&ctx, &shell.look);
        if let Some(Answer::Yes(Ask::DeleteList)) = self.dialogs.show(&ctx, &shell.look, tr) {
            if let Some(list) = self.deleting.take() {
                self.view = View::All;
                (self.send)(Job::DeleteList(list));
                ctx.request_repaint();
            }
        }
    }

    fn title(&self) -> String {
        tr("Reminders").to_string()
    }
}
