//! What the window looks like: the header, the file and the cards over it.

use std::time::Duration;

use nodalix_code::Options;
use nodalix_nui::dialogs;
use nodalix_nui::ndl::creator;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, Id, Rect, Ui, UiBuilder};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Shell};

use super::{when, Command, Content, Reading, Sheet, Vista, SIZES};
use crate::i18n::tr;
use crate::pdf::PAGE_ACTIONS;
use crate::photo::choice;

/// A spinner shows only when reading takes longer than this.
const SPINNER_AFTER: f64 = 0.25;

impl Vista {
    pub(super) fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let (header, mut content) = window::frame(ui, &shell.look);
        // In full screen the header comes back when the pointer goes to the top.
        let top = ui.input(|i| i.pointer.hover_pos().is_some_and(|p| p.y < 60.0));
        let bare = self.fullscreen && !top;
        if bare {
            content = ui.ctx().content_rect();
        }
        let mut chosen = None;
        if !bare {
            chosen = self.header(ui, &shell.look, header);
        }
        let mut inside = ui.new_child(UiBuilder::new().id_salt("vista-file").max_rect(content));
        inside.set_clip_rect(content);
        if let Some(command) = self.file(&mut inside, &shell.look, content) {
            chosen = Some(command);
        }
        if let Some(command) = chosen {
            self.run(command, shell);
        }
        self.sheets(ui, shell);
        window::edges(ui);
    }

    fn menu(&self) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = nodalix_base::spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let shown = self.playlist.is_some();
        let pdf = matches!(self.content, Content::Pdf(_));
        let picture = matches!(self.content, Content::Picture(_));
        let mut file = vec![line(
            "open",
            tr("Open file…"),
            "<Control>o",
            Command::Choose,
        )];
        if shown {
            file.push(line(
                "external-link",
                tr("Open with…"),
                "",
                Command::OpenWith,
            ));
            if pdf || picture {
                file.push(line("print", tr("Print…"), "<Control>p", Command::Print));
                file.push(line("save", tr("Save"), "<Control>s", Command::Save));
                file.push(line(
                    "save-as",
                    tr("Save as…"),
                    "<Control><Shift>s",
                    Command::SaveAs,
                ));
            }
            file.push(line("info", tr("Information"), "<Control>i", Command::Info));
            file.push(line("folder", tr("Show in folder"), "", Command::Reveal));
        }
        let mut sections = vec![file];
        if pdf || picture {
            let mut edit = vec![line("undo", tr("Undo"), "<Control>z", Command::Undo)];
            if picture {
                edit.push(line("redo", tr("Redo"), "<Control><Shift>z", Command::Redo));
            } else {
                edit.push(line("copy", tr("Copy"), "<Control>c", Command::Copy));
                edit.push(line("search", tr("Find"), "<Control>f", Command::Find));
            }
            sections.push(edit);
        }
        if pdf {
            sections.push(
                PAGE_ACTIONS
                    .iter()
                    .map(|(label, icon, action)| line(icon, tr(label), "", Command::Page(*action)))
                    .collect(),
            );
        }
        let mut app = Vec::new();
        if shown {
            app.push(line("play", tr("Slideshow"), "F5", Command::Slideshow));
        }
        app.push(line(
            "fullscreen",
            tr("Full screen"),
            "F",
            Command::Fullscreen,
        ));
        app.push(line(
            "keyboard",
            tr("Keyboard shortcuts"),
            "",
            Command::Shortcuts,
        ));
        app.push(line("info", tr("About"), "", Command::About));
        sections.push(app);
        sections
    }

    /// "3 of 12 · Page 2 of 40": the file's place among the files, and what is in it.
    pub fn subtitle(&self) -> String {
        let (at, len) = self.position();
        let mut parts = Vec::new();
        if len > 1 {
            parts.push(format!("{at} {} {len}", tr("of")));
        }
        match &self.content {
            Content::Picture(photo) => {
                let (width, height) = photo.size();
                parts.push(format!("{width} × {height}"));
            }
            Content::Pdf(pdf) => parts.push(format!(
                "{} {} {} {}",
                tr("Page"),
                pdf.current_page(),
                tr("of"),
                pdf.pages()
            )),
            _ => {}
        }
        if self.modified() {
            parts.push(tr("Edited").to_string());
        }
        parts.join(" · ")
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect) -> Option<Command> {
        let menu = self.menu();
        let title = self
            .playlist
            .as_ref()
            .map_or_else(|| tr("Preview").to_string(), |_| self.meta.name.clone());
        let subtitle = self.subtitle();
        let (at, len) = self.position();
        let pdf = match &self.content {
            Content::Pdf(pdf) => Some((pdf.sidebar, pdf.note_mode())),
            _ => None,
        };
        let editing = match &self.content {
            Content::Picture(photo) => Some(photo.editing),
            Content::Media(player) => player.trim.as_ref().map(|t| t.open),
            _ => None,
        };
        let zooms = matches!(self.content, Content::Picture(_) | Content::Pdf(_));
        let (mut start, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            row,
            &title,
            &subtitle,
            |ui| {
                let arrows = [
                    ("chevron-left", tr("Previous"), at > 1, Command::Previous),
                    (
                        "chevron-right",
                        tr("Next"),
                        at > 0 && at < len,
                        Command::Next,
                    ),
                ];
                for (icon, label, can, command) in arrows {
                    ui.add_enabled_ui(can, |ui| {
                        if widgets::icon_button(ui, look, icon, label).clicked() {
                            start = Some(command);
                        }
                    });
                }
                if let Some((sidebar, note)) = pdf {
                    for (icon, label, on, command) in [
                        ("sidebar", tr("Sidebar"), sidebar, Command::Sidebar),
                        ("search", tr("Find"), false, Command::Find),
                        ("comment-add", tr("Add note"), note, Command::Note),
                    ] {
                        let button = widgets::icon_button(ui, look, icon, label);
                        if on {
                            // A line under what is switched on.
                            ui.painter().hline(
                                button.rect.x_range().shrink(9.0),
                                button.rect.bottom() - 2.0,
                                ui::Stroke::new(2.0, look.color(look.palette.accent_default)),
                            );
                        }
                        if button.clicked() {
                            start = Some(command);
                        }
                    }
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
                let open = ui::RichText::new(tr("Open")).font(look.medium(13.0));
                let can = len > 0;
                if ui.add_enabled(can, ui::Button::new(open)).clicked() {
                    chosen = Some(Command::OpenDefault);
                }
                if zooms {
                    for (icon, label, command) in [
                        ("zoom", tr("Zoom in"), Command::ZoomIn),
                        ("fit", tr("Fit to window"), Command::ZoomFit),
                        ("zoom-out", tr("Zoom out"), Command::ZoomOut),
                    ] {
                        if widgets::icon_button(ui, look, icon, label).clicked() {
                            chosen = Some(command);
                        }
                    }
                }
                if let Some(on) = editing {
                    if choice(ui, look, tr("Edit"), on).clicked() {
                        chosen = Some(Command::Edit);
                    }
                }
            },
        );
        start.or(chosen)
    }

    /// The file itself, or what stands for it.
    fn file(&mut self, ui: &mut Ui, look: &Look, area: Rect) -> Option<Command> {
        let mut command = None;
        let now = ui.input(|i| i.time);
        let size = SIZES[self.size.min(SIZES.len() - 1)];
        match &mut self.content {
            Content::Empty => {
                let lines = [tr("Choose a file, or drop one here.").to_string()];
                let title = tr("Nothing to preview");
                if card(ui, look, "open", title, &lines, tr("Open file…")) {
                    command = Some(Command::Choose);
                }
            }
            Content::Loading(since) => {
                let wait = *since + SPINNER_AFTER - now;
                if wait > 0.0 {
                    ui.ctx()
                        .request_repaint_after(Duration::from_secs_f64(wait));
                } else {
                    let middle = Rect::from_center_size(area.center(), vec2(32.0, 32.0));
                    ui.put(middle, ui::Spinner::new().size(32.0));
                }
            }
            Content::Picture(photo) => photo.show(ui, look),
            Content::Pdf(pdf) => {
                if let Some((page, action)) = pdf.show(ui, look) {
                    command = None;
                    let at = pdf.current_page() - 1;
                    // The strip's menu works on the page it was opened over.
                    if page != at {
                        pdf.goto(page);
                    }
                    command = command.or(Some(Command::Page(action)));
                }
            }
            Content::Media(player) => {
                if player.show(ui, look, &self.meta.name) {
                    command = Some(Command::SaveTrimmed);
                }
            }
            Content::Text(reading) => read_text(ui, look, reading, size),
            Content::Card { note, items } => {
                let mut lines = Vec::new();
                match note {
                    Some(note) => lines.push(tr(note).to_string()),
                    None if !self.meta.mime.is_empty() => {
                        lines.push(gio::content_type_get_description(&self.meta.mime).to_string())
                    }
                    None => {}
                }
                if let Some(items) = *items {
                    let word = if items == 1 { tr("item") } else { tr("items") };
                    lines.push(format!("{items} {word}"));
                }
                lines.extend(self.meta.size.map(archivador_core::format::size));
                lines.extend(self.meta.modified.and_then(when));
                let icon = if items.is_some() {
                    "folder"
                } else {
                    icon_for(&self.meta.mime)
                };
                if card(ui, look, icon, &self.meta.name, &lines, tr("Open")) {
                    command = Some(Command::OpenDefault);
                }
            }
        }
        command
    }

    fn sheets(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = ui.ctx().clone();
        let look = &shell.look;
        match self.sheet.take() {
            None => {}
            Some(Sheet::Info(lines)) => {
                let mut close = false;
                let left = dialogs::sheet(&ctx, look, Id::unique("vista-info"), 420.0, |ui| {
                    dialogs::heading(ui, look, tr("Information"));
                    for (label, value) in &lines {
                        ui.add_space(6.0);
                        ui.label(
                            ui::RichText::new(*label)
                                .font(look.strong(12.0))
                                .color(look.quiet()),
                        );
                        ui.add(ui::Label::new(value.as_str()).wrap());
                    }
                    ui.add_space(14.0);
                    ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                        close =
                            creator::primary_button(ui, &look.shared(), tr("OK"), true).clicked();
                    });
                });
                if close || left {
                    ctx.request_repaint();
                } else {
                    self.sheet = Some(Sheet::Info(lines));
                }
            }
            Some(Sheet::Unsaved(then)) => {
                let body = format!(
                    "“{}”\n{}",
                    self.meta.name,
                    tr("Your changes will be lost if you leave without saving.")
                );
                let choices = [tr("Cancel"), tr("Discard"), tr("Save")];
                let id = Id::unique("vista-unsaved");
                let heading = tr("Save changes?");
                match dialogs::question(&ctx, look, id, heading, &body, choices) {
                    None => self.sheet = Some(Sheet::Unsaved(then)),
                    Some(1) => {
                        self.discard();
                        self.then(then, shell);
                    }
                    Some(2) => self.save(Some(then), shell),
                    Some(_) => {}
                }
            }
        }
        // What is left to show of a notice, the shortcuts or About.
        self.dialogs.show(&ctx, &shell.look, tr);
    }
}

/// Text to read: it can be selected and copied.
fn read_text(ui: &mut Ui, look: &Look, reading: &mut Reading, size: f32) {
    let dark = look.mode.is_dark();
    if reading.colouring.as_ref().map(|c| c.dark()) != Some(dark) {
        reading.colouring = reading
            .language
            .and_then(|l| editor_core::highlight::Colouring::new(l, dark));
    }
    let mut area = ui.available_rect_before_wrap();
    window::island(ui, look, area);
    if reading.truncated {
        area.max.y -= 28.0;
        ui.painter().text(
            area.left_bottom() + vec2(12.0, 14.0),
            ui::Align2::LEFT_CENTER,
            tr("Only the start of the file is shown."),
            look.regular(12.0),
            look.quiet(),
        );
    }
    let options = Options {
        wrap: reading.wrap,
        numbers: true,
        size,
        tabs: false,
        read_only: true,
    };
    let mut inside = ui.new_child(UiBuilder::new().id_salt("vista-text").max_rect(area));
    reading.view.show(
        Id::unique("vista-text"),
        &mut inside,
        look,
        &mut reading.buffer,
        &mut reading.colouring,
        options,
        &[],
        std::mem::take(&mut reading.focus),
    );
}

/// A picture, a name, what is known and a button, in the middle. `true` when it was pressed.
fn card(ui: &mut Ui, look: &Look, icon: &str, title: &str, lines: &[String], button: &str) -> bool {
    let area = ui.available_rect_before_wrap();
    let width = (area.width() - 48.0).clamp(80.0, 460.0);
    let height = 190.0 + 20.0 * lines.len() as f32;
    let middle = Rect::from_center_size(area.center(), vec2(width, height));
    let mut column = ui.new_child(
        UiBuilder::new()
            .id_salt("vista-card")
            .max_rect(middle)
            .layout(ui::Layout::top_down(ui::Align::Center)),
    );
    let ui = &mut column;
    let (picture, _) = ui.allocate_exact_size(vec2(64.0, 64.0), ui::Sense::hover());
    widgets::icon(ui, picture, icon, look.faint());
    ui.add_space(12.0);
    ui.add(
        ui::Label::new(
            ui::RichText::new(title)
                .font(look.strong(18.0))
                .color(look.ink()),
        )
        .wrap(),
    );
    ui.add_space(4.0);
    for line in lines {
        ui.label(ui::RichText::new(line).color(look.quiet()));
    }
    ui.add_space(16.0);
    creator::primary_button(ui, &look.shared(), button, true).clicked()
}

/// The icon that stands for a kind of file.
fn icon_for(mime: &str) -> &'static str {
    let (top, sub) = mime.split_once('/').unwrap_or((mime, ""));
    match top {
        "image" => "image",
        "audio" => "music",
        "video" => "video-camera",
        "text" => "file-text",
        _ if ["zip", "tar", "compressed", "archive", "package"]
            .iter()
            .any(|w| sub.contains(w)) =>
        {
            "package"
        }
        _ => "file",
    }
}
