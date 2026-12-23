//! Drawing the window: the folders, the list of notes and the note.

use std::path::PathBuf;

use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::ui::{self, pos2, vec2, Align2, CornerRadius, Rect, Sense, Ui, UiBuilder};
use nodalix_nui::{widgets, window, Shell};

use crate::app::{Command, Notes, Row, Shelf};
use crate::editor::Around;
use crate::i18n::tr;

const SIDEBAR: f32 = 196.0;
const LIST: f32 = 284.0;
const ROW: f32 = 58.0;
/// The widest a line of a note is: longer ones tire the eyes.
const COLUMN: f32 = 720.0;
const FADE: f64 = 0.16;

/// A child `Ui` that fills `rect` from the top.
fn pane(ui: &mut Ui, id: &str, rect: Rect) -> Ui {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(rect)
            .layout(ui::Layout::top_down(ui::Align::Min)),
    );
    child.set_clip_rect(rect);
    child
}

impl Notes {
    pub fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let (header, content) = window::frame(ui, &shell.look);
        self.header(ui, shell, header);

        // The folders slide away, and give their room to the note in a narrow window.
        let wanted = self.sidebar && content.width() >= 760.0;
        let shown = ui
            .ctx()
            .animate_bool_responsive(ui::Id::unique("sidebar"), wanted);
        let side = SIDEBAR * shell.look.system.text_scale.min(1.3);
        let taken = (side + window::GAP) * shown;
        if shown > 0.0 {
            let rect = Rect::from_min_size(
                pos2(
                    content.left() - (side + window::GAP) * (1.0 - shown),
                    content.top(),
                ),
                vec2(side, content.height()),
            );
            let mut child = pane(ui, "folders", rect.intersect(content));
            self.folders(&mut child, shell);
        }
        let list_width = LIST.min(content.width() * 0.4);
        let list = Rect::from_min_size(
            pos2(content.left() + taken, content.top()),
            vec2(list_width, content.height()),
        );
        window::island(ui, &shell.look, list);
        let mut child = pane(ui, "list", list.shrink(6.0));
        self.list(&mut child, shell);

        let note = Rect::from_min_max(pos2(list.right() + window::GAP, content.top()), content.max);
        window::island(ui, &shell.look, note);
        let mut child = pane(ui, "note", note);
        self.note(&mut child, shell, note);
        window::edges(ui);
    }

    fn header(&mut self, ui: &mut Ui, shell: &mut Shell, row: Rect) {
        // The note says its own name, so the header says where one is.
        let title = match &self.shelf {
            Shelf::All => tr("Notes").to_string(),
            Shelf::Folder(folder) => folder.clone(),
        };
        let menu = self.menu();
        let has_note = self.open.is_some();
        let can_go_back = !self.history.is_empty();
        let mut start = None;
        let mut end = None;
        let look = &shell.look;
        window::header(
            ui,
            look,
            row,
            &title,
            "",
            |ui| {
                if widgets::icon_button(ui, look, "sidebar", tr("Sidebar")).clicked() {
                    start = Some(Command::Sidebar);
                }
                if widgets::icon_button(ui, look, "new-item", tr("New note")).clicked() {
                    start = Some(Command::New);
                }
                if can_go_back
                    && widgets::icon_button(ui, look, "chevron-left", tr("Back")).clicked()
                {
                    start = Some(Command::Back);
                }
            },
            |ui| {
                end = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
                ui.add_enabled_ui(has_note, |ui| {
                    if widgets::icon_button(ui, look, "delete", tr("Delete note")).clicked() {
                        end = Some(Command::Delete);
                    }
                });
            },
        );
        if let Some(command) = start.or(end) {
            self.run(shell, ui, command);
        }
    }

    fn folders(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        ui.spacing_mut().item_spacing.y = 2.0;
        let mut picked = None;
        let mut new_folder = false;
        ui::ScrollArea::vertical().show(ui, |ui| {
            let all = self.shelf == Shelf::All;
            let count = self.notes.len().to_string();
            if widgets::row(ui, look, "note", tr("All notes"), &count, all).clicked() {
                picked = Some(Shelf::All);
            }
            for folder in &self.folders {
                let shelf = Shelf::Folder(folder.clone());
                let count = self.notes.iter().filter(|n| n.folder == *folder).count();
                if widgets::row(
                    ui,
                    look,
                    "folder",
                    folder,
                    &count.to_string(),
                    self.shelf == shelf,
                )
                .clicked()
                {
                    picked = Some(shelf);
                }
            }
            ui.add_space(6.0);
            if widgets::row(ui, look, "plus", tr("New folder"), "", false).clicked() {
                new_folder = true;
            }
        });
        if new_folder {
            self.run(shell, ui, Command::NewFolder);
        }
        if let Some(shelf) = picked {
            self.shelf = shelf;
            self.refresh_rows();
        }
    }

    fn list(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let look = &shell.look;
        let search = ui::Id::unique("search");
        let before = self.query.clone();
        search_field(ui, look, search, &mut self.query);
        if std::mem::take(&mut self.focus_search) {
            ui.memory_mut(|m| m.request_focus(search));
        }
        if before != self.query {
            self.refresh_rows();
        }
        ui.add_space(6.0);

        if self.rows.is_empty() {
            if self.scanned {
                let text = if self.query.trim().is_empty() {
                    tr("No notes here yet.")
                } else {
                    tr("No note has those words.")
                };
                let rect = ui.available_rect_before_wrap();
                widgets::empty(ui, look, rect, "search", text);
            }
            return;
        }
        let mut picked = self.arrows(ui);
        let current = self.open.as_ref().map(|o| o.path.clone());
        let selected = current
            .as_ref()
            .and_then(|c| self.rows.iter().position(|r| r.path == *c));
        let height = look.size(ROW);
        let follow = std::mem::take(&mut self.show_selected);
        ui.spacing_mut().item_spacing.y = 2.0;
        ui::ScrollArea::vertical()
            .id_salt("notes")
            .auto_shrink([false, false])
            // Only the rows in view are made, so thousands of notes stay quick.
            .show_rows(ui, height, self.rows.len(), |ui, range| {
                if let Some(at) = selected.filter(|_| follow) {
                    let top =
                        ui.max_rect().top() + (at as f32 - range.start as f32) * (height + 2.0);
                    let rect = Rect::from_min_size(
                        pos2(ui.max_rect().left(), top),
                        vec2(ui.max_rect().width(), height),
                    );
                    ui.scroll_to_rect(rect, None);
                }
                for at in range {
                    let Some(row) = self.rows.get(at) else {
                        continue;
                    };
                    if note_row(ui, look, row, selected == Some(at), height).clicked() {
                        picked = Some(row.path.clone());
                    }
                }
            });
        if let Some(path) = picked {
            self.choose(shell, &path);
        }
    }

    /// Up and down move through the list when the keyboard is in no field.
    fn arrows(&self, ui: &Ui) -> Option<PathBuf> {
        if self.dialogs.is_open() || ui.memory(|m| m.focused().is_some()) {
            return None;
        }
        let step: isize = ui.input_mut(|i| {
            if i.consume_key(ui::Modifiers::NONE, ui::Key::ArrowDown) {
                1
            } else if i.consume_key(ui::Modifiers::NONE, ui::Key::ArrowUp) {
                -1
            } else {
                0
            }
        });
        if step == 0 {
            return None;
        }
        let current = self
            .open
            .as_ref()
            .and_then(|o| self.rows.iter().position(|r| r.path == o.path));
        let next = current.map_or(0, |at| at.saturating_add_signed(step));
        self.rows.get(next).map(|r| r.path.clone())
    }

    fn note(&mut self, ui: &mut Ui, shell: &mut Shell, rect: Rect) {
        if self.open.is_none() {
            widgets::empty(
                ui,
                &shell.look,
                rect,
                "note",
                tr("Choose a note, or write a new one."),
            );
            return;
        }
        let id = self.editor_id();
        let stamp = self.stamp().unwrap_or_default();
        let dir = self.note_dir();
        let now = ui.input(|i| i.time);
        let fade = if shell.look.system.reduced_motion {
            1.0
        } else {
            ((now - self.opened_at) / FADE).clamp(0.0, 1.0)
        };
        if fade < 1.0 {
            ui.ctx().request_repaint();
        }
        ui.set_opacity(0.25 + 0.75 * fade as f32);
        let mut edited = None;
        let mut below = false;
        let mut linked = None;
        ui::ScrollArea::vertical()
            .id_salt(("scroll", self.opened))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let width = ui.available_width();
                let column = (width - 64.0).clamp(120.0, COLUMN);
                ui.horizontal(|ui| {
                    ui.add_space((width - column) / 2.0);
                    ui.vertical(|ui| {
                        ui.set_width(column);
                        ui.add_space(10.0);
                        ui.vertical_centered(|ui| {
                            ui.label(
                                ui::RichText::new(&stamp)
                                    .font(shell.look.regular(12.0))
                                    .color(shell.look.faint()),
                            );
                        });
                        ui.add_space(10.0);
                        // Leaves room for the date above and the click area below without
                        // scrolling; with notes that link here listed below, the text takes
                        // only its own room.
                        let height = if self.backlinks.is_empty() {
                            (rect.height() - 128.0).max(120.0)
                        } else {
                            120.0
                        };
                        let around = Around {
                            height,
                            names: &self.names,
                            dir: &dir,
                        };
                        edited =
                            Some(
                                self.editor
                                    .show(ui, &shell.look, id, &mut self.text, around),
                            );
                        let rest = ui.allocate_response(vec2(column, 48.0), Sense::click());
                        below = rest.clicked();
                        linked = backlinks(ui, &shell.look, &self.backlinks);
                    });
                });
            });
        if below {
            let end = self.text.chars().count();
            crate::editor::select(ui, id, end, end);
        }
        if std::mem::take(&mut self.focus_editor) {
            ui.memory_mut(|m| m.request_focus(id));
        }
        if let Some(error) = self.editor.board.failed.take() {
            self.dialogs.notice(tr("Can't save the drawing"), error);
        }
        if let Some(edited) = edited {
            if edited.changed {
                self.edited();
            }
            if edited.lost_focus {
                self.flush();
            }
            if let Some(image) = edited.pasted {
                self.paste_picture(ui.ctx(), &image);
            }
            if let Some(target) = edited.follow {
                self.follow(shell, &target);
            }
        }
        if let Some(path) = linked {
            self.go(shell, &path);
        }
    }
}

/// The notes that link to the open one; returns the one clicked.
fn backlinks(ui: &mut Ui, look: &Look, from: &[(PathBuf, String)]) -> Option<PathBuf> {
    if from.is_empty() {
        return None;
    }
    let mut clicked = None;
    ui.separator();
    ui.add_space(6.0);
    ui.label(
        ui::RichText::new(tr("Linked from"))
            .font(look.medium(12.0))
            .color(look.quiet()),
    );
    ui.add_space(2.0);
    for (path, title) in from {
        if widgets::row(ui, look, "note", title, "", false).clicked() {
            clicked = Some(path.clone());
        }
    }
    ui.add_space(16.0);
    clicked
}

fn search_field(ui: &mut Ui, look: &Look, id: ui::Id, query: &mut String) {
    nodalix_nui::ndl::creator::field_frame(&look.shared())
        .inner_margin(ui::Margin::symmetric(9, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (glyph, _) = ui.allocate_exact_size(vec2(14.0, 18.0), Sense::hover());
                let glyph = Rect::from_center_size(glyph.center(), vec2(14.0, 14.0));
                widgets::icon(ui, glyph, "search", look.quiet());
                ui.add(
                    ui::TextEdit::singleline(query)
                        .id(id)
                        .frame(ui::Frame::NONE)
                        .margin(ui::Margin::ZERO)
                        .min_size(vec2(0.0, 18.0))
                        .align(ui::Align2::LEFT_CENTER)
                        .hint_text(tr("Search notes"))
                        .desired_width(f32::INFINITY),
                );
            });
        });
}

/// One note of the list: its title, when it changed and its first words.
fn note_row(ui: &mut Ui, look: &Look, row: &Row, selected: bool, height: f32) -> ui::Response {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    response.widget_info(|| {
        ui::WidgetInfo::selected(ui::Role::Button, true, selected, row.title.as_str())
    });
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
    ui.painter()
        .rect_filled(rect, CornerRadius::same(9), row_fill(look, hover, selected));
    let inner = rect.shrink2(vec2(11.0, 9.0));
    let pin = if row.pinned { 18.0 } else { 0.0 };
    let line = |text: &str, font, ink, width: f32| {
        let mut job = ui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = ui::text::TextWrapping::truncate_at_width(width.max(20.0));
        ui.painter().layout_job(job)
    };
    let title = line(
        &row.title,
        look.medium(14.0),
        look.ink(),
        inner.width() - pin,
    );
    ui.painter().galley(inner.left_top(), title, look.ink());
    let meta = line(&row.meta, look.regular(12.0), look.quiet(), inner.width());
    let at = Align2::LEFT_BOTTOM.anchor_size(inner.left_bottom(), meta.size());
    ui.painter().galley(at.min, meta, look.quiet());
    if row.pinned {
        let glyph = Rect::from_min_size(
            pos2(inner.right() - 13.0, inner.top() + 2.0),
            vec2(13.0, 13.0),
        );
        widgets::icon(ui, glyph, "pin", look.quiet());
    }
    response
}
