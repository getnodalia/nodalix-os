//! The process table: what runs, sorted by any column, searched, and the one selected.

use std::cmp::Ordering;
use std::collections::HashMap;

use monitor_core::format_bytes;
use monitor_core::procs::{self, Process, Signal};
use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, CornerRadius, CursorIcon, Id, Key, Modifiers, Rect, Sense, Stroke,
    Ui, UiBuilder, WidgetInfo,
};
use nodalix_nui::widgets;

use crate::i18n::tr;
use crate::icons::ProcessIcons;

/// What the table shows for a process at one refresh.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Row {
    pub pid: u32,
    /// With the pid, names one process: a pid can be reused, a start time cannot.
    pub start_time: u64,
    pub name: String,
    pub user: String,
    pub cpu: f64,
    pub rss: u64,
    pub threads: u32,
    pub state: char,
    pub cmdline: String,
}

impl Row {
    fn key(&self) -> (u32, u64) {
        (self.pid, self.start_time)
    }

    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self.name.to_lowercase().contains(query)
            || self.user.to_lowercase().contains(query)
            || self.cmdline.to_lowercase().contains(query)
            || self.pid.to_string() == query
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Column {
    Name,
    User,
    Cpu,
    Memory,
    Id,
    Threads,
    State,
}

/// The columns, each with its heading, its first width and whether it holds numbers. The name
/// takes what the others leave.
const COLUMNS: [(Column, &str, f32, bool); 7] = [
    (Column::Name, "Name", 0.0, false),
    (Column::User, "User", 96.0, false),
    (Column::Cpu, "% CPU", 76.0, true),
    (Column::Memory, "Memory", 96.0, true),
    (Column::Id, "ID", 72.0, true),
    (Column::Threads, "Threads", 70.0, true),
    (Column::State, "State", 130.0, false),
];

const NAME_LEAST: f32 = 160.0;
const COLUMN_LEAST: f32 = 48.0;
const COLUMN_MOST: f32 = 420.0;
const ROW: f32 = 28.0;

/// What the menu of a process asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Signal(Signal),
    CopyPid,
    CopyCommand,
}

fn compare(column: Column, a: &Row, b: &Row) -> Ordering {
    match column {
        Column::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
        Column::User => a.user.cmp(&b.user),
        Column::Cpu => a.cpu.total_cmp(&b.cpu),
        Column::Memory => a.rss.cmp(&b.rss),
        Column::Id => a.pid.cmp(&b.pid),
        Column::Threads => a.threads.cmp(&b.threads),
        Column::State => a.state.cmp(&b.state),
    }
    // The pid has the last word: rows that tie (most of them on CPU) keep the same order
    // whatever order they were read in.
    .then_with(|| a.pid.cmp(&b.pid))
}

fn cell(row: &Row, column: Column) -> String {
    match column {
        Column::Name => row.name.clone(),
        Column::User => row.user.clone(),
        Column::Cpu => nodalix_base::decimals(format!("{:.1}", row.cpu), nodalix_base::spanish()),
        Column::Memory => format_bytes(row.rss),
        Column::Id => row.pid.to_string(),
        Column::Threads => row.threads.to_string(),
        Column::State => tr(procs::state_label(row.state)).to_string(),
    }
}

pub struct Table {
    rows: Vec<Row>,
    /// Which rows show, in order.
    order: Vec<usize>,
    users: HashMap<u32, String>,
    sort: Column,
    descending: bool,
    query: String,
    selected: Option<(u32, u64)>,
    widths: [f32; 7],
    /// Where the menu of a right click is open.
    menu: Option<ui::Pos2>,
    /// The selection moved with the keys: bring it into view.
    reveal: bool,
    /// How far the rows are scrolled.
    offset: f32,
}

impl Table {
    pub fn new(users: HashMap<u32, String>) -> Self {
        Self {
            rows: Vec::new(),
            order: Vec::new(),
            users,
            // Heaviest first, like every system monitor.
            sort: Column::Cpu,
            descending: true,
            query: String::new(),
            selected: None,
            widths: COLUMNS.map(|c| c.2),
            menu: None,
            reveal: false,
            offset: 0.0,
        }
    }

    /// Brings the table in line with a reading.
    pub fn refresh(&mut self, processes: &[(Process, f64)]) {
        self.rows = processes
            .iter()
            .map(|(p, cpu)| Row {
                pid: p.pid,
                start_time: p.start_time,
                name: p.name.clone(),
                user: self
                    .users
                    .get(&p.uid)
                    .cloned()
                    .unwrap_or_else(|| p.uid.to_string()),
                cpu: *cpu,
                rss: p.rss,
                threads: p.threads,
                state: p.state,
                cmdline: p.cmdline.clone(),
            })
            .collect();
        // A process is the pid together with its start time, so a pid handed to another process
        // is not the one that was selected.
        if let Some(selected) = self.selected {
            if !self.rows.iter().any(|r| r.key() == selected) {
                self.selected = None;
                self.menu = None;
            }
        }
        self.arrange();
    }

    fn arrange(&mut self) {
        let (rows, query) = (&self.rows, &self.query);
        self.order = (0..rows.len())
            .filter(|&at| rows[at].matches(query))
            .collect();
        let (sort, descending) = (self.sort, self.descending);
        self.order.sort_by(|&a, &b| {
            let order = compare(sort, &rows[a], &rows[b]);
            if descending {
                order.reverse()
            } else {
                order
            }
        });
    }

    pub fn search(&mut self, text: &str) {
        let query = text.to_lowercase();
        if query != self.query {
            self.query = query;
            self.arrange();
        }
    }

    /// Sorts by `column`; a second press turns the order around.
    pub fn sort_by(&mut self, column: Column) {
        if self.sort == column {
            self.descending = !self.descending;
        } else {
            self.sort = column;
            self.descending = false;
        }
        self.arrange();
    }

    /// The rows that show, in order.
    #[cfg(test)]
    fn shown(&self) -> impl Iterator<Item = &Row> {
        self.order.iter().filter_map(|&at| self.rows.get(at))
    }

    pub fn selected(&self) -> Option<&Row> {
        let key = self.selected?;
        self.rows.iter().find(|r| r.key() == key)
    }

    pub fn unselect(&mut self) {
        self.selected = None;
        self.menu = None;
    }

    /// Moves the selection `by` rows.
    fn step(&mut self, by: isize) {
        if self.order.is_empty() {
            return;
        }
        let last = self.order.len() - 1;
        let now = self
            .selected
            .and_then(|key| self.order.iter().position(|&at| self.rows[at].key() == key));
        let next = match now {
            Some(now) => now.saturating_add_signed(by).min(last),
            None if by < 0 => last,
            None => 0,
        };
        self.selected = self.order.get(next).map(|&at| self.rows[at].key());
        self.reveal = true;
    }

    /// The arrows and their companions. Call only while nothing else takes the keyboard.
    pub fn keys(&mut self, ctx: &ui::Context) {
        let moves = [
            (Key::ArrowDown, 1),
            (Key::ArrowUp, -1),
            (Key::PageDown, 15),
            (Key::PageUp, -15),
            (Key::Home, isize::MIN + 1),
            (Key::End, isize::MAX),
        ];
        for (key, by) in moves {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, key)) {
                self.step(by);
            }
        }
    }

    /// Where each column is, from the left of a row of `width`.
    fn places(&self, width: f32) -> [(f32, f32); 7] {
        let fixed: f32 = self.widths.iter().skip(1).sum();
        let name = (width - fixed).max(NAME_LEAST);
        let mut left = 0.0;
        let mut places = [(0.0, 0.0); 7];
        for (at, place) in places.iter_mut().enumerate() {
            let wide = if at == 0 { name } else { self.widths[at] };
            *place = (left, wide);
            left += wide;
        }
        places
    }

    fn heading(&mut self, ui: &mut Ui, look: &Look, head: Rect) {
        let places = self.places(head.width());
        let painter = ui.painter().with_clip_rect(head);
        painter.hline(
            head.x_range(),
            head.bottom() - 0.5,
            Stroke::new(1.0, look.color(look.palette.border_subtle)),
        );
        let mut pressed = None;
        for (at, (column, title, _, numeric)) in COLUMNS.iter().enumerate() {
            let (left, wide) = places[at];
            let area = Rect::from_min_size(
                pos2(head.left() + left, head.top()),
                vec2(wide, head.height()),
            );
            let response = ui.interact(area, Id::unique(("heading", at)), Sense::click());
            let sorted = self.sort == *column;
            response
                .widget_info(|| WidgetInfo::selected(ui::Role::Button, true, sorted, tr(title)));
            if response.hovered() || response.has_focus() {
                painter.rect_filled(
                    area.shrink(2.0),
                    CornerRadius::same(6),
                    row_fill(look, 1.0, false),
                );
            }
            let ink = if sorted { look.ink() } else { look.quiet() };
            let (anchor, x) = if *numeric {
                (Align2::RIGHT_CENTER, area.right() - 12.0)
            } else {
                (Align2::LEFT_CENTER, area.left() + 12.0)
            };
            let words = painter.text(
                pos2(x, area.center().y),
                anchor,
                tr(title),
                look.strong(12.0),
                ink,
            );
            if sorted {
                let x = if *numeric {
                    words.left() - 9.0
                } else {
                    words.right() + 9.0
                };
                let arrow = Rect::from_center_size(pos2(x, area.center().y), vec2(10.0, 10.0));
                let name = if self.descending {
                    "chevron-down"
                } else {
                    "chevron-up"
                };
                widgets::icon(ui, arrow, name, ink);
            }
            if response.clicked() {
                pressed = Some(*column);
            }
        }
        // The edge of each column of fixed width can be dragged. The name takes the rest, so
        // the edge at a column's left widens it when pulled left.
        for (at, (left, _)) in places.iter().enumerate().skip(1) {
            let x = head.left() + left;
            let grip = Rect::from_center_size(pos2(x, head.center().y), vec2(8.0, head.height()));
            let response = ui.interact(grip, Id::unique(("grip", at)), Sense::drag());
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                painter.vline(
                    x,
                    head.shrink(7.0).y_range(),
                    Stroke::new(1.0, look.color(look.palette.border_default)),
                );
            }
            if response.dragged() {
                self.widths[at] =
                    (self.widths[at] - response.drag_delta().x).clamp(COLUMN_LEAST, COLUMN_MOST);
            }
        }
        if let Some(column) = pressed {
            self.sort_by(column);
        }
    }

    /// Draws the table in `area`. Returns what the menu of a process asked for; `ready` is
    /// whether the processes can be acted on.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        look: &Look,
        area: Rect,
        icons: &mut ProcessIcons,
        ready: bool,
    ) -> Option<Action> {
        ui.painter().rect_filled(
            area,
            CornerRadius::same(12),
            look.color(look.palette.surface_panel),
        );
        let head = Rect::from_min_size(area.min, vec2(area.width(), look.size(34.0)));
        self.heading(ui, look, head);
        let body = Rect::from_min_max(pos2(area.left(), head.bottom()), area.max - vec2(0.0, 6.0));
        let height = look.size(ROW);
        let places = self.places(area.width());
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt("processes")
                .max_rect(body)
                .layout(ui::Layout::top_down(ui::Align::Min)),
        );
        child.spacing_mut().item_spacing.y = 0.0;
        let mut scroll = ui::ScrollArea::vertical()
            .id_salt("process rows")
            .auto_shrink(false);
        if std::mem::take(&mut self.reveal) {
            let at = self
                .selected
                .and_then(|key| self.order.iter().position(|&at| self.rows[at].key() == key));
            if let Some(at) = at {
                let top = at as f32 * height;
                let wanted = self.offset.min(top).max(top + height - body.height());
                scroll = scroll.vertical_scroll_offset(wanted.max(0.0));
            }
        }
        let mut clicked = None;
        let mut menu_at = None;
        let shown = scroll.show_rows(&mut child, height, self.order.len(), |ui, range| {
            for at in range {
                let Some(row) = self.order.get(at).and_then(|&i| self.rows.get(i)) else {
                    continue;
                };
                let (rect, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
                // Named by the process, not the place: a row keeps its identity as it moves.
                let response =
                    ui.interact(rect, Id::unique(("process", row.key())), Sense::click());
                let selected = self.selected == Some(row.key());
                let label = format!(
                    "{}, {}, {} %, {}",
                    row.name,
                    row.user,
                    cell(row, Column::Cpu),
                    cell(row, Column::Memory)
                );
                response.widget_info(|| {
                    WidgetInfo::selected(ui::Role::Button, true, selected, label.as_str())
                });
                let inner = rect.shrink2(vec2(6.0, 1.0));
                if selected {
                    ui.painter().rect_filled(
                        inner,
                        CornerRadius::same(7),
                        look.color(look.palette.selection_bg),
                    );
                } else if response.hovered() {
                    ui.painter().rect_filled(
                        inner,
                        CornerRadius::same(7),
                        row_fill(look, 1.0, false),
                    );
                }
                for (c, (column, _, _, numeric)) in COLUMNS.iter().enumerate() {
                    let (left, wide) = places[c];
                    let mut area = Rect::from_min_size(
                        pos2(rect.left() + left, rect.top()),
                        vec2(wide, rect.height()),
                    )
                    .shrink2(vec2(12.0, 0.0));
                    if *column == Column::Name {
                        let icon = Rect::from_center_size(
                            pos2(area.left() + 9.0, area.center().y),
                            vec2(18.0, 18.0),
                        );
                        icons.paint(ui, look, icon, &row.name, &row.cmdline, &row.user);
                        area.min.x += 26.0;
                    }
                    let mut job = ui::text::LayoutJob::simple_singleline(
                        cell(row, *column),
                        look.regular(13.0),
                        look.ink(),
                    );
                    job.wrap = ui::text::TextWrapping::truncate_at_width(area.width().max(8.0));
                    let text = ui.painter().layout_job(job);
                    let x = if *numeric {
                        area.right() - text.size().x
                    } else {
                        area.left()
                    };
                    ui.painter().galley(
                        pos2(x, area.center().y - text.size().y / 2.0),
                        text,
                        look.ink(),
                    );
                }
                if response.clicked() {
                    // Ctrl+click lets go of the selected row.
                    let toggle = ui.input(|i| i.modifiers.command) && selected;
                    clicked = Some((!toggle).then_some(row.key()));
                }
                if response.secondary_clicked() {
                    clicked = Some(Some(row.key()));
                    menu_at = response.interact_pointer_pos();
                }
            }
        });
        self.offset = shown.state.clamped_offset().y;
        if let Some(clicked) = clicked {
            self.selected = clicked;
        }
        if menu_at.is_some() {
            self.menu = menu_at;
        }
        self.context_menu(ui, look, ready)
    }

    fn context_menu(&mut self, ui: &Ui, look: &Look, ready: bool) -> Option<Action> {
        let at = self.menu?;
        let mut open = true;
        let mut chosen = None;
        let has_menu = self.selected.is_some();
        ui::Popup::new(
            Id::unique("process menu"),
            ui.ctx().clone(),
            at,
            ui.layer_id(),
        )
        .kind(ui::PopupKind::Menu)
        .layout(ui::Layout::top_down_justified(ui::Align::Min))
        .style(ui::containers::menu::menu_style)
        .gap(0.0)
        .open_bool(&mut open)
        .show(|ui| {
            ui.set_width(look.size(210.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.add_enabled_ui(ready && has_menu, |ui| {
                for (icon, label, action) in [
                    ("close", "End process", Action::Signal(Signal::Terminate)),
                    ("delete", "Force quit", Action::Signal(Signal::Kill)),
                    ("pause", "Stop", Action::Signal(Signal::Stop)),
                    ("play", "Continue", Action::Signal(Signal::Continue)),
                ] {
                    if widgets::row(ui, look, icon, tr(label), "", false).clicked() {
                        chosen = Some(action);
                    }
                }
                ui.separator();
                for (label, action) in [
                    ("Copy ID", Action::CopyPid),
                    ("Copy command", Action::CopyCommand),
                ] {
                    if widgets::row(ui, look, "copy", tr(label), "", false).clicked() {
                        chosen = Some(action);
                    }
                }
            });
        });
        if !open || chosen.is_some() {
            self.menu = None;
        }
        chosen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(pid: u32) -> Row {
        Row {
            pid,
            ..Row::default()
        }
    }

    #[test]
    fn rows_that_tie_are_ordered_by_pid() {
        // The same two rows, added in either order, compare the same way.
        assert_eq!(compare(Column::Cpu, &row(100), &row(200)), Ordering::Less);
        assert_eq!(
            compare(Column::Cpu, &row(200), &row(100)),
            Ordering::Greater
        );
        assert_eq!(compare(Column::Cpu, &row(7), &row(7)), Ordering::Equal);
        // A real difference in the column still wins over the pid.
        let busy = Row { cpu: 5.0, ..row(1) };
        assert_eq!(compare(Column::Cpu, &busy, &row(2)), Ordering::Greater);
    }

    fn process(pid: u32, name: &str, rss: u64) -> (Process, f64) {
        (
            Process {
                pid,
                name: name.to_string(),
                state: 'S',
                uid: 1000,
                cpu_ticks: 0,
                start_time: u64::from(pid),
                rss,
                threads: 1,
                cmdline: format!("/usr/bin/{name}"),
            },
            0.0,
        )
    }

    #[test]
    fn the_search_the_order_and_the_selection() {
        let mut table = Table::new([(1000, "ana".to_string())].into());
        table.refresh(&[
            process(1, "Zed", 10),
            process(2, "alpha", 30),
            process(3, "beta", 20),
        ]);
        let names = |t: &Table| t.shown().map(|r| r.name.clone()).collect::<Vec<_>>();
        table.sort_by(Column::Name);
        assert_eq!(names(&table), ["alpha", "beta", "Zed"]);
        table.sort_by(Column::Name);
        assert_eq!(names(&table), ["Zed", "beta", "alpha"]);
        table.search("ALP");
        assert_eq!(names(&table), ["alpha"]);
        table.search("ana");
        assert_eq!(names(&table).len(), 3);
        table.search("3");
        assert_eq!(names(&table), ["beta"]);
        table.search("");
        table.step(1);
        assert_eq!(table.selected().map(|r| r.pid), Some(1));
        table.step(1);
        assert_eq!(table.selected().map(|r| r.pid), Some(3));
        table.step(isize::MAX);
        assert_eq!(table.selected().map(|r| r.pid), Some(2));
        table.step(isize::MIN + 1);
        assert_eq!(table.selected().map(|r| r.pid), Some(1));
        // The same pid with another start time is another process.
        let mut reused = process(1, "other", 1);
        reused.0.start_time = 99;
        table.refresh(&[reused]);
        assert!(table.selected().is_none());
    }
}
