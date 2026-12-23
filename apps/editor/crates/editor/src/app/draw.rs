//! What the windows look like: header, tabs, find bar, text, status line and cards.

use std::path::{Path, PathBuf};

use editor_core::highlight::{self, Colouring};
use nodalix_base::spanish;
use nodalix_nui::dialogs::{self, Answer, Picked};
use nodalix_nui::forms;
use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, CornerRadius, Id, Key, Modifiers, Rect, Role, Sense, Ui, UiBuilder,
    ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, WidgetInfo,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Shell};

use super::{Command, Editor, Line, Sheet, COMMANDS, KEYS, SIZES, STATUS, TABS};
use crate::i18n::tr;
use crate::view::Options;

impl Editor {
    // ----- showing ---------------------------------------------------------------------------

    fn menu(&self, window: usize) -> Vec<Vec<MenuLine<'static, Command>>> {
        let spanish = spanish();
        let line = |icon, label, keys: &str, action| MenuLine {
            icon,
            label,
            shortcut: accel::label(keys, spanish),
            action,
        };
        let on = |yes| if yes { "check" } else { "" };
        let win = &self.windows[window];
        vec![
            vec![
                line("new-item", tr("New tab"), "<Control>t", Command::NewTab),
                line("", tr("New window"), "<Control>n", Command::NewWindow),
                line("", tr("Reopen closed tab"), "", Command::ReopenTab),
                line("", tr("Save as…"), "<Control><Shift>s", Command::SaveAs),
                line("print", tr("Print…"), "<Control>p", Command::Print),
            ],
            vec![
                line("search", tr("Find"), "<Control>f", Command::Find),
                line("", tr("Find and replace"), "<Control>h", Command::Replace),
                line("", tr("Go to line"), "<Control>l", Command::GoToLine),
            ],
            vec![
                line(on(win.wrap), tr("Wrap lines"), "", Command::Wrap),
                line(
                    on(win.numbers),
                    tr("Line numbers"),
                    "",
                    Command::LineNumbers,
                ),
                line(
                    on(self.settings.flag("restore", true)),
                    tr("Reopen files on start"),
                    "",
                    Command::Restore,
                ),
                line("plus", tr("Zoom in"), "<Control>Plus", Command::ZoomIn),
                line("minus", tr("Zoom out"), "<Control>Minus", Command::ZoomOut),
                line("", tr("Actual size"), "<Control>0", Command::ZoomReset),
            ],
            vec![
                line(
                    "",
                    tr("Command palette"),
                    "<Control><Shift>p",
                    Command::Palette,
                ),
                line("keyboard", tr("Keyboard shortcuts"), "", Command::Shortcuts),
                line("info", tr("About"), "", Command::About),
            ],
        ]
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect, window: usize) -> Option<Command> {
        let menu = self.menu(window);
        let doc = self.windows[window].doc();
        let title = doc.shown_name();
        let folder = doc.folder().as_deref().map(tidy).unwrap_or_default();
        let finding = doc.find.is_some();
        let (mut start, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            row,
            &title,
            &folder,
            |ui| {
                for (label, command) in [(tr("Open"), Command::Open), (tr("Save"), Command::Save)] {
                    let text = ui::RichText::new(label).font(look.medium(13.0));
                    if ui.button(text).clicked() {
                        start = Some(command);
                    }
                }
                if widgets::icon_button(ui, look, "plus", tr("New tab")).clicked() {
                    start = Some(Command::NewTab);
                }
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
                let name = if finding {
                    tr("Close find")
                } else {
                    tr("Find")
                };
                if widgets::icon_button(ui, look, "search", name).clicked() {
                    chosen = Some(Command::Find);
                }
            },
        );
        start.or(chosen)
    }

    /// The strip of tabs, shown when there is more than one.
    fn tab_strip(&mut self, ui: &mut Ui, look: &Look, area: Rect, window: usize) {
        let win = &mut self.windows[window];
        let names: Vec<String> = win.docs.iter().map(|doc| doc.shown_name()).collect();
        let mut strip = ui.new_child(UiBuilder::new().id_salt(("strip", win.id)).max_rect(area));
        let pressed = widgets::tabs(&mut strip, look, area, &names, win.active, tr("Close tab"));
        let close = pressed.close.and_then(|at| win.docs.get(at)).map(|d| d.id);
        if let Some(at) = pressed.show {
            win.show_tab(at);
        }
        if let Some(doc) = close {
            self.close_tab(doc);
        }
    }

    fn find_bar(&mut self, ui: &mut Ui, look: &Look, area: Rect, window: usize) {
        let win = &mut self.windows[window];
        let id = win.id;
        let doc = win.doc();
        let doc_id = doc.id;
        window::island(ui, look, area);
        let inner = area.shrink(6.0);
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(("find", id, doc_id))
                .max_rect(inner),
        );
        let ui = &mut child;
        let mut close = false;
        let (mut step, mut replace, mut everywhere) = (None, false, false);
        let Some(find) = &mut doc.find else { return };
        let focus = std::mem::take(&mut find.focus);
        ui.horizontal(|ui| {
            ui.set_height(48.0);
            let before = (find.query.clone(), find.match_case);
            let field = ui
                .allocate_ui(
                    vec2((ui.available_width() - 300.0).max(120.0), 48.0),
                    |ui| forms::field(ui, look, &mut find.query, tr("Find"), 1),
                )
                .inner;
            if focus {
                field.request_focus();
            }
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                let back = ui.input(|i| i.modifiers.shift);
                step = Some((!back, false));
                field.request_focus();
            }
            if (before.0, before.1) != (find.query.clone(), find.match_case) {
                step = Some((true, true));
            }
            let count = match find.matches.len() {
                _ if find.query.is_empty() => String::new(),
                0 => tr("No matches").to_string(),
                1 => format!("1 {}", tr("match")),
                n => format!("{n} {}", tr("matches")),
            };
            ui.label(ui::RichText::new(count).color(look.quiet()));
            let case = ui.selectable_label(find.match_case, "Aa");
            let label = tr("Match case");
            case.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, find.match_case, label));
            if case.clicked() {
                find.match_case = !find.match_case;
                step = Some((true, true));
            }
            if widgets::icon_button(ui, look, "chevron-left", tr("Previous match")).clicked() {
                step = Some((false, false));
            }
            if widgets::icon_button(ui, look, "chevron-right", tr("Next match")).clicked() {
                step = Some((true, false));
            }
            if widgets::icon_button(ui, look, "close", tr("Close find")).clicked() {
                close = true;
            }
        });
        if find.replacing {
            ui.horizontal(|ui| {
                ui.set_height(48.0);
                let field = ui
                    .allocate_ui(
                        vec2((ui.available_width() - 240.0).max(120.0), 48.0),
                        |ui| forms::field(ui, look, &mut find.replacement, tr("Replace with"), 1),
                    )
                    .inner;
                replace = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                replace |= ui.button(tr("Replace")).clicked();
                everywhere = ui.button(tr("Replace all")).clicked();
            });
        }
        if let Some((forward, from_start)) = step {
            doc.step(forward, from_start);
        }
        if replace {
            doc.replace_one();
        }
        if everywhere {
            if let Some(find) = &doc.find {
                let (query, case, with) = (
                    find.query.clone(),
                    find.match_case,
                    find.replacement.clone(),
                );
                doc.buffer.replace_all(&query, case, &with);
            }
        }
        doc.search();
        if close {
            doc.find = None;
            win.focus = true;
        }
    }

    fn status(&mut self, ui: &mut Ui, look: &Look, area: Rect, window: usize) -> Option<Command> {
        let doc = self.windows[window].doc();
        let head = doc.buffer.selection().head;
        let line = doc.buffer.line_of(head);
        let column =
            editor_core::layout::column(&doc.buffer.line(line), head - doc.buffer.line_start(line));
        let position = format!(
            "{} {}, {} {}",
            tr("Line"),
            line + 1,
            tr("Column"),
            column + 1
        );
        let painter = ui.painter();
        let font = look.regular(11.5);
        painter.text(
            pos2(area.left() + 8.0, area.center().y),
            Align2::LEFT_CENTER,
            &position,
            font.clone(),
            look.quiet(),
        );
        let position_rect =
            Rect::from_min_size(area.min + vec2(8.0, 0.0), vec2(180.0, area.height()));
        ui.interact(
            position_rect,
            Id::unique(("position", window)),
            Sense::hover(),
        )
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, position.as_str()));
        let name = doc.language.unwrap_or_else(|| tr("Plain text"));
        let galley = painter.layout_no_wrap(name.to_string(), font.clone(), look.quiet());
        let rect = Rect::from_min_max(
            pos2(area.right() - galley.size().x - 16.0, area.top()),
            area.max,
        );
        let response = ui.interact(rect, Id::unique(("language", window)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
        if response.hovered() {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(6), row_fill(look, 1.0, false));
        }
        let top = area.center().y - galley.size().y / 2.0;
        ui.painter()
            .galley(pos2(rect.left() + 8.0, top), galley, look.quiet());
        let encoding = format!(
            "UTF-8{} · {}",
            if doc.bom { " BOM" } else { "" },
            doc.ending.label()
        );
        ui.painter().text(
            pos2(rect.left() - 12.0, area.center().y),
            Align2::RIGHT_CENTER,
            encoding,
            font,
            look.quiet(),
        );
        response.clicked().then_some(Command::Language)
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, shell: &mut Shell, window: usize) {
        let ctx = ui.ctx().clone();
        let mut command = None;
        if !self.windows[window].busy() {
            command = accel::first(&ctx, KEYS);
            // Some systems also send the letter of a shortcut as typed: it is not to be.
            if command.is_some() {
                ui.input_mut(|i| i.events.retain(|e| !matches!(e, ui::Event::Text(_))));
            }
            let win = &mut self.windows[window];
            if win.doc().find.is_some()
                && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
            {
                win.doc().find = None;
                win.focus = true;
            }
        }
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let clicked = self.header(ui, look, header, window);
        command = command.or(clicked);

        let mut area = content;
        if self.windows[window].docs.len() > 1 {
            let strip = Rect::from_min_size(area.min, vec2(area.width(), TABS));
            self.tab_strip(ui, look, strip, window);
            area.min.y += TABS;
        }
        // The tab strip may have closed the last tab, and the window with it.
        if window >= self.windows.len() {
            return;
        }
        if let Some(find) = &self.windows[window].doc().find {
            let height = if find.replacing { 112.0 } else { 60.0 };
            let bar = Rect::from_min_size(area.min, vec2(area.width(), height));
            self.find_bar(ui, look, bar, window);
            area.min.y += height + 4.0;
        }
        let status = Rect::from_min_max(pos2(area.left(), area.bottom() - STATUS), area.max);
        area.max.y = status.top() - 2.0;
        let clicked = self.status(ui, look, status, window);
        command = command.or(clicked);

        let win = &mut self.windows[window];
        let focus = std::mem::take(&mut win.focus) && !win.busy();
        let (size, wrap, numbers, id) = (win.size, win.wrap, win.numbers, win.id);
        let doc = win.doc();
        if doc.colouring.as_ref().map(Colouring::dark) != Some(look.mode.is_dark()) {
            doc.colouring = doc
                .language
                .and_then(|l| Colouring::new(l, look.mode.is_dark()));
        }
        doc.search();
        let options = Options {
            wrap,
            numbers,
            size: SIZES[size],
            tabs: doc.language == Some("Makefile"),
        };
        let marks = doc.find.as_ref().map_or(&[][..], |f| &f.matches);
        window::island(ui, look, area);
        let mut text = ui.new_child(
            UiBuilder::new()
                .id_salt(("text", id, doc.id))
                .max_rect(area.shrink(4.0)),
        );
        if doc.loading {
            text.centered_and_justified(|ui| {
                ui.label(ui::RichText::new(tr("Opening…")).color(look.quiet()));
            });
        } else {
            let out = doc.view.show(
                Id::unique(("editor text", doc.id)),
                &mut text,
                look,
                &mut doc.buffer,
                &mut doc.colouring,
                options,
                marks,
                focus,
            );
            if out.changed {
                ctx.request_repaint();
            }
        }
        window::edges(ui);
        self.sheets(&ctx, shell, window);
        if let Some(command) = command {
            self.run(window, command, shell);
        }
    }

    fn sheets(&mut self, ctx: &ui::Context, shell: &mut Shell, window: usize) {
        let Some(win) = self.windows.get_mut(window) else {
            return;
        };
        let look = &shell.look;
        if let Some(Answer::Text(Line, typed)) = win.dialogs.show(ctx, look, tr) {
            if let Ok(line) = typed.trim().parse::<u32>() {
                win.doc().jump(line);
                win.focus = true;
            }
        }
        let Some(mut sheet) = win.sheet.take() else {
            return;
        };
        let id = Id::unique(("editor sheet", win.id));
        match &mut sheet {
            Sheet::Unsaved { doc, after } => {
                let (doc, after) = (*doc, *after);
                let name = win
                    .position(doc)
                    .map(|at| win.docs[at].name())
                    .unwrap_or_default();
                let heading = if spanish() {
                    format!("¿Guardar los cambios de «{name}»?")
                } else {
                    format!("Save changes to “{name}”?")
                };
                let body = tr("Your changes will be lost if you close without saving.");
                let choices = [tr("Cancel"), tr("Discard"), tr("Save")];
                match question(ctx, look, id, &heading, body, choices) {
                    None => win.sheet = Some(sheet),
                    Some(1) => self.discard(doc, after),
                    Some(2) => self.save(doc, after, &shell.desktop),
                    Some(_) => self.quitting = false,
                }
            }
            Sheet::Conflict { doc, path, after } => {
                let (doc, path, after) = (*doc, path.clone(), *after);
                let body = tr(
                    "Another program changed it after it was opened here. Saving replaces what it wrote.",
                );
                let choices = [tr("Cancel"), tr("Save as…"), tr("Overwrite")];
                let heading = tr("The file changed on disk");
                match question(ctx, look, id, heading, body, choices) {
                    None => win.sheet = Some(sheet),
                    Some(1) => self.save_as(doc, after, &shell.desktop),
                    Some(2) => self.write(doc, path, true, after),
                    Some(_) => self.quitting = false,
                }
            }
            Sheet::Pick {
                languages,
                query,
                chosen,
            } => {
                let languages = *languages;
                let names: Vec<String> = if languages {
                    std::iter::once(tr("Plain text"))
                        .chain(highlight::languages())
                        .map(str::to_string)
                        .collect()
                } else {
                    COMMANDS.iter().map(|(n, _)| tr(n).to_string()).collect()
                };
                match dialogs::palette(ctx, look, id, tr("Search"), query, chosen, &names) {
                    Picked::Open => win.sheet = Some(sheet),
                    Picked::Left => win.focus = true,
                    Picked::One(at) if languages => {
                        let language = at
                            .checked_sub(1)
                            .and_then(|i| highlight::languages().get(i).copied());
                        win.doc().set_language(language);
                        win.focus = true;
                    }
                    Picked::One(at) => {
                        win.focus = true;
                        let command = COMMANDS[at].1;
                        self.run(window, command, shell);
                    }
                }
            }
        }
        // A card just closed is still on screen until another frame is drawn.
        if self.windows.get(window).is_some_and(|w| w.sheet.is_none()) {
            ctx.request_repaint();
        }
    }

    /// Files dropped on a window open in it.
    pub(super) fn drops(&mut self, ctx: &ui::Context, window: usize) {
        let dropped: Vec<PathBuf> = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .map(|f| f.path().to_path_buf())
                .filter(|p| p.is_absolute())
                .collect()
        });
        for path in dropped {
            self.open_path(window, path, None);
        }
    }

    /// The windows besides the first, each a window of the desktop's.
    pub(super) fn others(&mut self, ctx: &ui::Context, shell: &mut Shell) {
        let others: Vec<u64> = self.windows.iter().skip(1).map(|w| w.id).collect();
        for id in others {
            let Some(at) = self.window(id) else { continue };
            let title = self.windows[at].doc().shown_name();
            let builder = ViewportBuilder::default()
                .with_app_id(crate::APP_ID)
                .with_title(title)
                .with_inner_size(crate::SIZE)
                .with_min_inner_size(crate::MIN_SIZE)
                .with_decorations(false)
                .with_transparent(true);
            let viewport = ViewportId::from_hash_of(("editor window", id));
            ctx.show_viewport_immediate(viewport, builder, |ui, class| {
                // Only a desktop without windows of its own would embed it.
                if class == ViewportClass::EmbeddedWindow {
                    return;
                }
                let Some(at) = self.window(id) else { return };
                if ui.input(|i| i.viewport().focused == Some(true)) {
                    self.front = id;
                }
                if ui.input(|i| i.viewport().close_requested()) {
                    ui.ctx().send_viewport_cmd(ViewportCommand::CancelClose);
                    self.close_window(at);
                }
                if let Some(at) = self.window(id) {
                    self.drops(&ui.ctx().clone(), at);
                    self.draw(ui, shell, at);
                }
            });
        }
    }
}

/// A question with three answers; `choices` are cancel, the other way and the usual one.
fn question(
    ctx: &ui::Context,
    look: &Look,
    id: Id,
    heading: &str,
    body: &str,
    choices: [&str; 3],
) -> Option<usize> {
    let mut answer = None;
    let left = dialogs::sheet(ctx, look, id, 420.0, |ui| {
        dialogs::heading(ui, look, heading);
        ui.add(ui::Label::new(ui::RichText::new(body).color(look.quiet())).wrap());
        ui.add_space(14.0);
        let shared = look.shared();
        use nodalix_nui::ndl::creator::{primary_button, secondary_button};
        ui.horizontal(|ui| {
            if secondary_button(ui, &shared, choices[0], true).clicked() {
                answer = Some(0);
            }
            ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                if primary_button(ui, &shared, choices[2], true).clicked() {
                    answer = Some(2);
                }
                if secondary_button(ui, &shared, choices[1], true).clicked() {
                    answer = Some(1);
                }
            });
        });
    });
    answer.or(left.then_some(0))
}

/// A folder as the header shows it: `~` for the home folder.
fn tidy(path: &Path) -> String {
    let text = path.to_string_lossy().into_owned();
    match std::env::var("HOME") {
        Ok(home) if !home.is_empty() => match text.strip_prefix(&home) {
            Some("") => "~".to_string(),
            Some(rest) if rest.starts_with('/') => format!("~{rest}"),
            _ => text,
        },
        _ => text,
    }
}
