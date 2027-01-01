//! The window: resources, processes and file systems, and what can be done to a process.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;
use std::time::Duration;

use monitor_core::cpu::parse_model;
use monitor_core::procs::{self, Signal};
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, CornerRadius, Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder,
    ViewportCommand, WidgetInfo,
};
use nodalix_nui::widgets;
use nodalix_nui::{accel, window, Screen, Shell};

use crate::disks::Disks;
use crate::i18n::tr;
use crate::icons::ProcessIcons;
use crate::processes::{Action, Table};
use crate::resources::{self, History};
use crate::sampler::{Sampler, Snapshot};

/// How often the file systems are read again while they show.
const DISKS_EVERY: f64 = 10.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Resources,
    Processes,
    Disks,
}

/// The pages in the order of their tabs: resources first, the app opens on graphs.
const PAGES: [(Page, &str); 3] = [
    (Page::Resources, "Resources"),
    (Page::Processes, "Processes"),
    (Page::Disks, "File systems"),
];

/// What the "Keyboard shortcuts" window lists.
const SECTIONS: &[nodalix_base::Section] = &[(
    "General",
    &[
        ("Search processes", "<Control>f"),
        ("Close search or selection", "Escape"),
        ("Close", "<Control>w"),
    ],
)];

/// Reads the system once a second on a thread of its own.
fn sample_in_background(wanted: Arc<AtomicBool>, ctx: ui::Context) -> mpsc::Receiver<Snapshot> {
    let (tell, heard) = mpsc::channel();
    std::thread::spawn(move || {
        let mut sampler = Sampler::default();
        let mut send = |processes: bool| {
            let sent = tell.send(sampler.sample(processes)).is_ok();
            ctx.request_repaint();
            sent
        };
        // The first reading has no earlier one to compare with, so it shows no rates. The next
        // comes a moment early, so the graphs start with a real value.
        if !send(true) {
            return;
        }
        std::thread::sleep(Duration::from_millis(300));
        while send(wanted.load(Ordering::Relaxed)) {
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    heard
}

pub struct Monitor {
    pub page: Page,
    readings: Option<mpsc::Receiver<Snapshot>>,
    /// Whether the readings need the processes, which costs the most to read.
    wanted: Arc<AtomicBool>,
    pub history: History,
    readings_taken: u32,
    pub table: Table,
    /// The table is of this visit to the page, not of an earlier one.
    pub ready: bool,
    icons: ProcessIcons,
    pub disks: Disks,
    disks_read: Option<f64>,
    model: String,
    pub search_open: bool,
    search: String,
    focus_search: bool,
    toast: Option<(String, f64)>,
    dialogs: Dialogs<()>,
}

impl Monitor {
    pub fn new(shell: &mut Shell) -> Self {
        let model = std::fs::read_to_string("/proc/cpuinfo")
            .ok()
            .and_then(|t| parse_model(&t))
            .unwrap_or_default();
        let mut this = Self::with(Table::new(procs::read_users()), model);
        this.readings = Some(sample_in_background(this.wanted.clone(), shell.ctx.clone()));
        this.icons = ProcessIcons::new(shell.ctx.clone());
        // For screenshots and tests: open on another page.
        match std::env::var("NODALIX_MONITOR_PAGE").as_deref() {
            Ok("processes") => this.go(Page::Processes),
            Ok("disks") => this.go(Page::Disks),
            _ => {}
        }
        this
    }

    /// A monitor that takes no readings of its own.
    pub fn with(table: Table, model: String) -> Self {
        Self {
            page: Page::Resources,
            readings: None,
            wanted: Arc::new(AtomicBool::new(false)),
            history: History::default(),
            readings_taken: 0,
            table,
            ready: false,
            icons: ProcessIcons::plain(),
            disks: Disks::default(),
            disks_read: None,
            model,
            search_open: false,
            search: String::new(),
            focus_search: false,
            toast: None,
            dialogs: Dialogs::default(),
        }
    }

    pub fn take(&mut self, snapshot: &Snapshot) {
        // The first reading has no rates to show.
        if self.readings_taken > 0 {
            self.history.add(snapshot);
        } else {
            self.history.mem = snapshot.memory;
        }
        self.readings_taken = self.readings_taken.saturating_add(1);
        if !snapshot.processes.is_empty() {
            self.table.refresh(&snapshot.processes);
            self.ready = self.page == Page::Processes;
        }
    }

    pub fn go(&mut self, page: Page) {
        if page == self.page {
            return;
        }
        self.page = page;
        self.ready = false;
        self.wanted
            .store(page == Page::Processes, Ordering::Relaxed);
        // The mounts may have changed while another page was showing.
        self.disks_read = None;
    }

    fn set_search(&mut self, open: bool) {
        self.search_open = open;
        if open {
            self.go(Page::Processes);
            self.focus_search = true;
        } else {
            self.search.clear();
            self.table.search("");
        }
    }

    /// Whether there is a process to act on.
    pub fn can_act(&self) -> bool {
        self.page == Page::Processes && self.ready && self.table.selected().is_some()
    }

    pub fn act(&mut self, ctx: &ui::Context, action: Action) {
        let Some(row) = self.table.selected() else {
            return;
        };
        match action {
            Action::Signal(signal) => {
                if let Err(error) = procs::signal(row.pid, row.start_time, signal) {
                    let text = format!("{} ({}): {error}", row.name, row.pid);
                    self.toast = Some((text, ctx.input(|i| i.time)));
                }
            }
            Action::CopyPid => ctx.copy_text(row.pid.to_string()),
            // A kernel thread has no command line; its name is what there is to copy.
            Action::CopyCommand => ctx.copy_text(if row.cmdline.is_empty() {
                row.name.clone()
            } else {
                row.cmdline.clone()
            }),
        }
    }

    fn keys(&mut self, ctx: &ui::Context) {
        if self.dialogs.is_open() {
            return;
        }
        for key in ["<Control>w", "<Control>q"] {
            if accel::parse(key).is_some_and(|s| ctx.input_mut(|i| i.consume_shortcut(&s))) {
                ctx.send_viewport_cmd(ViewportCommand::Close);
            }
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::F)) {
            self.set_search(true);
        }
        if ui::Popup::is_any_open(ctx) {
            return;
        }
        if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            if self.search_open {
                self.set_search(false);
            } else {
                self.table.unselect();
            }
        }
        if self.page == Page::Processes {
            self.table.keys(ctx);
        }
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect) {
        let mut search = false;
        let mut end = false;
        // Where what is on the left ends.
        let mut taken = row.left() + 60.0;
        let mut chosen = None;
        let can_act = self.can_act();
        let processes = self.page == Page::Processes;
        let search_open = self.search_open;
        window::header(
            ui,
            look,
            row,
            "",
            "",
            |ui| {
                let response = widgets::icon_button(ui, look, "search", tr("Search processes"));
                if search_open {
                    ui.painter().rect_filled(
                        response.rect,
                        CornerRadius::same(9),
                        theme::row_fill(look, 1.0, true),
                    );
                }
                search = response.clicked();
                // Ending a process makes sense only next to the table of processes.
                if processes {
                    ui.add_space(6.0);
                    let button = destructive(ui, look, tr("End process"), can_act);
                    end = button.clicked();
                    taken = button.rect.right();
                }
            },
            |ui| {
                let more = widgets::icon_button(ui, look, "more-horizontal", tr("More actions"));
                ui::Popup::menu(&more).gap(4.0).show(|ui| {
                    ui.set_width(look.size(210.0));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.add_enabled_ui(can_act, |ui| {
                        for (icon, label, signal) in [
                            ("delete", "Force quit", Signal::Kill),
                            ("pause", "Stop", Signal::Stop),
                            ("play", "Continue", Signal::Continue),
                        ] {
                            if widgets::row(ui, look, icon, tr(label), "", false).clicked() {
                                chosen = Some(More::Act(Action::Signal(signal)));
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    let shortcuts = tr("Keyboard shortcuts");
                    if widgets::row(ui, look, "keyboard", shortcuts, "", false).clicked() {
                        chosen = Some(More::Shortcuts);
                        ui.close();
                    }
                    if widgets::row(ui, look, "info", tr("About"), "", false).clicked() {
                        chosen = Some(More::About);
                        ui.close();
                    }
                });
            },
        );
        // As wide as it can be in the middle without covering the button on the left.
        let width = look.size(396.0).min(2.0 * (row.center().x - taken - 10.0));
        let middle = Rect::from_center_size(row.center(), vec2(width, look.size(34.0)));
        let mut tabs = ui.new_child(
            UiBuilder::new()
                .id_salt("pages")
                .max_rect(middle)
                .layout(ui::Layout::left_to_right(ui::Align::Center)),
        );
        let names = PAGES.map(|(_, name)| tr(name));
        let mut at = PAGES.iter().position(|(p, _)| *p == self.page).unwrap_or(0);
        if widgets::segmented(&mut tabs, look, middle.size(), &names, &mut at) {
            if let Some((page, _)) = PAGES.get(at) {
                self.go(*page);
            }
        }
        if search {
            self.set_search(!self.search_open);
        }
        if end {
            self.act(&ui.ctx().clone(), Action::Signal(Signal::Terminate));
        }
        match chosen {
            Some(More::Act(action)) => self.act(&ui.ctx().clone(), action),
            Some(More::Shortcuts) => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Some(More::About) => self.dialogs.present(Dialog::About {
                name: tr("System Monitor").into(),
                comments: tr("A system monitor for Nodalix.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "monitor",
            }),
            None => {}
        }
    }

    fn processes(&mut self, ui: &mut Ui, look: &Look, content: Rect) {
        let tiles = Rect::from_min_size(content.min, vec2(content.width(), look.size(104.0)));
        resources::summary(ui, look, tiles, &self.history);
        let mut top = tiles.bottom() + 12.0;
        if self.search_open {
            let field = Rect::from_min_size(
                pos2(content.left(), top),
                vec2(content.width(), look.size(36.0)),
            );
            ui.painter().rect_filled(
                field,
                CornerRadius::same(10),
                look.color(look.palette.surface_panel),
            );
            widgets::icon(
                ui,
                Rect::from_center_size(
                    pos2(field.left() + 18.0, field.center().y),
                    vec2(15.0, 15.0),
                ),
                "search",
                look.quiet(),
            );
            let inner =
                Rect::from_min_max(field.min + vec2(34.0, 0.0), field.max - vec2(10.0, 0.0));
            let mut child = ui.new_child(
                UiBuilder::new()
                    .id_salt("search")
                    .max_rect(inner)
                    .layout(ui::Layout::left_to_right(ui::Align::Center)),
            );
            let id = Id::unique("process search");
            let response = child.add(
                ui::TextEdit::singleline(&mut self.search)
                    .id(id)
                    .frame(ui::Frame::NONE)
                    .hint_text(tr("Search processes"))
                    .desired_width(inner.width()),
            );
            child
                .ctx()
                .accesskit_node_builder(id, |node| node.set_label(tr("Search processes")));
            if std::mem::take(&mut self.focus_search) {
                response.request_focus();
            }
            self.table.search(&self.search);
            top = field.bottom() + 8.0;
        }
        let area = Rect::from_min_max(pos2(content.left(), top), content.max);
        if let Some(action) = self.table.show(ui, look, area, &mut self.icons, self.ready) {
            self.act(&ui.ctx().clone(), action);
        }
    }
}

enum More {
    Act(Action),
    Shortcuts,
    About,
}

/// A button for what cannot be taken back.
fn destructive(ui: &mut Ui, look: &Look, text: &str, enabled: bool) -> ui::Response {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        look.medium(13.0),
        look.color(look.palette.text_on_accent),
    );
    let size = vec2(galley.size().x + 28.0, look.size(32.0));
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(size, sense);
    response.widget_info(|| WidgetInfo::labeled(ui::Role::Button, enabled, text));
    let (fill, ink) = if !enabled {
        (
            look.color(look.palette.control_bg_disabled),
            look.color(look.palette.text_disabled),
        )
    } else {
        let red = look.color(look.palette.status_danger_fg);
        let fill = if response.hovered() {
            red.gamma_multiply(0.88)
        } else {
            red
        };
        (fill, look.color(look.palette.surface_panel))
    };
    ui.painter().rect_filled(rect, CornerRadius::same(9), fill);
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            CornerRadius::same(9),
            theme::focus_ring(look),
            ui::StrokeKind::Outside,
        );
    }
    let at = rect.center() - galley.size() / 2.0;
    ui.painter()
        .galley_with_override_text_color(at, galley, ink);
    response
}

impl Screen for Monitor {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let mut arrived = Vec::new();
        if let Some(readings) = &self.readings {
            arrived.extend(readings.try_iter());
        }
        for snapshot in &arrived {
            self.take(snapshot);
        }
        let ctx = ui.ctx().clone();
        self.keys(&ctx);
        self.disks.take();
        if self.page == Page::Disks && self.readings.is_some() {
            let now = ctx.input(|i| i.time);
            if self.disks_read.is_none_or(|then| now - then >= DISKS_EVERY) {
                self.disks_read = Some(now);
                self.disks.read(&ctx);
            }
        }

        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        self.header(ui, look, header);
        match self.page {
            Page::Processes => self.processes(ui, look, content),
            page => {
                // The scroll bar goes in the margin of the window, not over the cards.
                let mut outer = content;
                outer.max.x += window::GAP;
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .id_salt("page")
                        .max_rect(outer)
                        .layout(ui::Layout::top_down(ui::Align::Min)),
                );
                ui::ScrollArea::vertical()
                    .id_salt(("page", page as u8))
                    .auto_shrink(false)
                    .show(&mut child, |ui| {
                        ui.set_max_width(content.width());
                        if page == Page::Resources {
                            resources::show(ui, look, &self.history, &self.model);
                        } else {
                            self.disks.show(ui, look);
                        }
                    });
            }
        }
        if let Some((text, since)) = &self.toast {
            widgets::toast(&ctx, look, text, *since);
        }
        let _ = self.dialogs.show(&ctx, look, tr);
        window::edges(ui);
    }

    fn title(&self) -> String {
        tr("System Monitor").to_string()
    }
}
