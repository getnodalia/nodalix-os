// SPDX-License-Identifier: GPL-3.0-or-later
//! What the window looks like: header and tabs, search bar, terminals, menu and cards.

use nodalia_theme::about;
use nodalix_base::spanish;
use nodalix_nui::dialogs::{self, Picked};
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, CornerRadius, Id, Key, Modifiers, Rect, Sense, Ui, UiBuilder,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, forms, window, Shell};
use terminal_core::links;
use terminal_core::panes;
use terminal_core::session::Search;
use terminal_core::settings::{MAX_FONT, MAX_SCROLLBACK, MIN_FONT};
use terminal_core::{Appearance, CursorShape};

use super::{pane_id, Command, Menu, Sheet, Terminal, COMMANDS};
use crate::i18n::tr;
use crate::view::{self, Options};

const FIND: f32 = 60.0;
/// The room between two panes, where their divider is.
const SPLIT: f32 = 8.0;

fn line(
    icon: &'static str,
    name: &'static str,
    keys: &str,
    action: Command,
) -> MenuLine<'static, Command> {
    MenuLine {
        icon,
        label: tr(name),
        shortcut: accel::label(keys, spanish()),
        action,
    }
}

impl Terminal {
    pub(super) fn draw(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let (header, mut content) = window::frame(ui, &shell.look);
        if let Some(command) = self.header(ui, &shell.look, header) {
            self.run(command, shell);
        }
        if self.find.is_some() {
            let bar = Rect::from_min_size(content.min, vec2(content.width(), FIND));
            self.find_bar(ui, &shell.look, bar);
            content.min.y += FIND + window::GAP;
        }
        self.panes(ui, shell, content);
        self.context_menu(ui, shell);
        self.cards(ui, shell);
        window::edges(ui);
    }

    fn header(&mut self, ui: &mut Ui, look: &Look, row: Rect) -> Option<Command> {
        let menu = vec![
            vec![
                line("new-item", "New tab", "<Control><Shift>t", Command::NewTab),
                line(
                    "window",
                    "New window",
                    "<Control><Shift>n",
                    Command::NewWindow,
                ),
            ],
            vec![
                line(
                    "columns",
                    "Split right",
                    "<Control><Shift>o",
                    Command::SplitRight,
                ),
                line(
                    "split-window",
                    "Split down",
                    "<Control><Shift>e",
                    Command::SplitDown,
                ),
                line("fullscreen", "Fullscreen", "F11", Command::Fullscreen),
            ],
            vec![
                line("search", "Find", "<Control><Shift>f", Command::Find),
                line("plus", "Zoom in", "<Control>Plus", Command::ZoomIn),
                line("minus", "Zoom out", "<Control>Minus", Command::ZoomOut),
                line("", "Reset zoom", "<Control>0", Command::ZoomReset),
            ],
            vec![
                line("", "Command palette", "<Control><Shift>p", Command::Palette),
                line(
                    "settings",
                    "Preferences",
                    "<Control>Comma",
                    Command::Preferences,
                ),
                line("keyboard", "Keyboard shortcuts", "", Command::Shortcuts),
                line("info", "About", "", Command::About),
            ],
        ];
        // Where the buttons of each side end, for the tabs to take what is between.
        let (mut from, mut to) = (row.left(), row.right());
        let (mut added, mut chosen) = (None, None);
        window::header(
            ui,
            look,
            row,
            "",
            "",
            |ui| {
                if widgets::icon_button(ui, look, "plus", tr("New tab")).clicked() {
                    added = Some(Command::NewTab);
                }
                from = ui.min_rect().right();
            },
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
                to = ui.min_rect().left();
            },
        );
        let area = Rect::from_min_max(
            pos2(from + 10.0, row.center().y - 18.0),
            pos2((to - 10.0).max(from + 20.0), row.center().y + 18.0),
        );
        let names: Vec<String> = self.tabs.iter().map(super::Tab::title).collect();
        let pressed = widgets::tabs(ui, look, area, &names, self.active, tr("Close tab"));
        let closed = pressed.close.and_then(|at| self.tabs.get(at)).map(|t| t.id);
        if let Some(at) = pressed.show {
            self.show_tab(at);
        }
        if let Some(tab) = closed {
            self.close_tab(tab);
        }
        added.or(chosen)
    }

    fn find_bar(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        if self.find.as_ref().is_some_and(|f| f.typing)
            && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
        {
            self.close_find();
            return;
        }
        window::island(ui, look, area);
        let mut bar = ui.new_child(
            UiBuilder::new()
                .id_salt("find")
                .max_rect(area.shrink(6.0))
                .layout(ui::Layout::left_to_right(ui::Align::Center)),
        );
        let Some(find) = &mut self.find else { return };
        let room = (bar.available_width() - 130.0).max(80.0);
        let field = bar
            .allocate_ui(vec2(room, area.height() - 12.0), |ui| {
                forms::field(ui, look, &mut find.query, tr("Find in the terminal"), 1)
            })
            .inner;
        if std::mem::take(&mut find.focus) {
            field.request_focus();
        }
        let mut step = None;
        if field.lost_focus() && bar.input(|i| i.key_pressed(Key::Enter)) {
            step = Some(bar.input(|i| !i.modifiers.shift));
            field.request_focus();
        }
        find.typing = field.has_focus();
        if find.query != find.search.query {
            find.search = Search::new(&find.query);
            // What was typed last is the nearest upwards.
            step = Some(false);
        }
        if widgets::icon_button(&mut bar, look, "chevron-up", tr("Previous match")).clicked() {
            step = Some(false);
        }
        if widgets::icon_button(&mut bar, look, "chevron-down", tr("Next match")).clicked() {
            step = Some(true);
        }
        let close = widgets::icon_button(&mut bar, look, "close", tr("Close find")).clicked();
        if let Some(down) = step {
            self.find_step(down);
        }
        if close {
            self.close_find();
        }
    }

    fn panes(&mut self, ui: &mut Ui, shell: &mut Shell, area: Rect) {
        let look = &shell.look;
        let free = self.sheet.is_none()
            && !self.dialogs.is_open()
            && self.menu.is_none()
            && !self.find.as_ref().is_some_and(|f| f.typing)
            && !ui::Popup::is_any_open(ui.ctx());
        let options = Options {
            // Points to logical pixels, grown with the system's text size and this window's zoom.
            font: look.size(self.settings.font_size as f32 * 4.0 / 3.0) * self.zoom as f32,
            copy_on_select: self.settings.copy_on_select,
        };
        let background = look.color(look.palette.surface_panel);
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let (places, dividers) = if tab.zoomed {
            (vec![(tab.active, area)], Vec::new())
        } else {
            let whole = panes::Rect {
                x: f64::from(area.left()),
                y: f64::from(area.top()),
                w: f64::from(area.width()),
                h: f64::from(area.height()),
            };
            let (places, dividers) = tab.tree.layout(whole, f64::from(SPLIT));
            let places = places
                .into_iter()
                .map(|(id, r)| (id, on_screen(r)))
                .collect();
            (places, dividers)
        };
        tab.places = places;

        let mut find = self.find.as_mut();
        let (mut pressed, mut menu, mut open) = (None, None, None);
        for (id, rect) in tab.places.clone() {
            let active = id == tab.active;
            let Some(pane) = tab.panes.iter_mut().find(|p| p.id == id) else {
                continue;
            };
            let search = find.as_mut().filter(|_| active).map(|f| &mut f.search);
            let out = view::show(
                ui,
                look,
                rect,
                pane_id(id),
                &mut pane.session,
                &mut pane.view,
                search,
                free && active,
                options,
            );
            if out.pressed {
                pressed = Some(id);
            }
            if let Some((at, link)) = out.menu {
                menu = Some((id, Menu { at, link }));
            }
            open = out.open.or(open);
            // With the space split, the panes without the keyboard are dimmed.
            if !active && tab.places.len() > 1 {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(12),
                    background.gamma_multiply(0.35),
                );
            }
        }
        if let Some(id) = pressed {
            tab.active = id;
            if let Some(find) = find {
                find.typing = false;
            }
        }
        if let Some((id, menu)) = menu {
            tab.active = id;
            self.menu = Some(menu);
        }

        for divider in dividers {
            let line = on_screen(divider.line);
            let id = Id::unique(("terminal-divider", tab.id, &divider.path));
            let response = ui.interact(line.expand(1.0), id, Sense::drag());
            let cursor = if divider.side_by_side {
                ui::CursorIcon::ResizeHorizontal
            } else {
                ui::CursorIcon::ResizeVertical
            };
            if response.hovered() || response.dragged() {
                ui.ctx().set_cursor_icon(cursor);
                let mark = if divider.side_by_side {
                    Rect::from_center_size(line.center(), vec2(2.0, 36.0))
                } else {
                    Rect::from_center_size(line.center(), vec2(36.0, 2.0))
                };
                ui.painter()
                    .rect_filled(mark, CornerRadius::same(1), look.faint());
            }
            if let Some(pos) = response
                .interact_pointer_pos()
                .filter(|_| response.dragged())
            {
                let whole = on_screen(divider.area);
                let to = if divider.side_by_side {
                    (pos.x - whole.left()) / whole.width().max(1.0)
                } else {
                    (pos.y - whole.top()) / whole.height().max(1.0)
                };
                tab.tree.set_ratio(&divider.path, f64::from(to));
            }
        }

        if let Some(url) = open.filter(|u| links::allowed(u)) {
            shell.desktop.open_uri(&url);
        }
    }

    fn context_menu(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let Some(menu) = &self.menu else { return };
        let look = &shell.look;
        let link = menu.link.clone();
        let mut open = true;
        // `None` is a link to open, `Some(None)` a link to copy.
        let mut chosen: Option<Command> = None;
        let (mut open_link, mut copy_link) = (false, false);
        ui::Popup::new(
            Id::unique("terminal-menu"),
            ui.ctx().clone(),
            ui::PopupAnchor::Position(menu.at),
            ui.layer_id(),
        )
        .kind(ui::PopupKind::Menu)
        .open_bool(&mut open)
        .close_behavior(ui::PopupCloseBehavior::CloseOnClick)
        .show(|ui| {
            ui.set_width(look.size(250.0));
            ui.spacing_mut().item_spacing.y = 2.0;
            if link.is_some() {
                open_link =
                    widgets::row(ui, look, "external-link", tr("Open link"), "", false).clicked();
                copy_link = widgets::row(ui, look, "link", tr("Copy link"), "", false).clicked();
                ui.separator();
            }
            let groups = [
                vec![
                    line("copy", "Copy", "<Control><Shift>c", Command::Copy),
                    line("paste", "Paste", "<Control><Shift>v", Command::Paste),
                    line(
                        "select",
                        "Select all",
                        "<Control><Shift>a",
                        Command::SelectAll,
                    ),
                ],
                vec![
                    line(
                        "columns",
                        "Split right",
                        "<Control><Shift>o",
                        Command::SplitRight,
                    ),
                    line(
                        "split-window",
                        "Split down",
                        "<Control><Shift>e",
                        Command::SplitDown,
                    ),
                ],
                vec![
                    line("new-item", "New tab", "<Control><Shift>t", Command::NewTab),
                    line("close", "Close tab", "", Command::CloseTab),
                ],
            ];
            for (at, group) in groups.iter().enumerate() {
                if at > 0 {
                    ui.separator();
                }
                for item in group {
                    if widgets::row(ui, look, item.icon, item.label, &item.shortcut, false)
                        .clicked()
                    {
                        chosen = Some(item.action);
                    }
                }
            }
        });
        if let Some(url) = link {
            if open_link && links::allowed(&url) {
                shell.desktop.open_uri(&url);
            }
            if copy_link {
                ui.ctx().copy_text(url);
            }
        }
        if !open || chosen.is_some() || open_link || copy_link {
            self.menu = None;
        }
        if let Some(command) = chosen {
            self.run(command, shell);
        }
    }

    /// The command palette, the preferences and whatever is being asked.
    fn cards(&mut self, ui: &mut Ui, shell: &mut Shell) {
        let ctx = ui.ctx().clone();
        match self.sheet.take() {
            Some(Sheet::Palette {
                mut query,
                mut chosen,
            }) => {
                let mut names: Vec<String> =
                    COMMANDS.iter().map(|(name, _)| tr(name).into()).collect();
                names.extend(
                    self.tabs
                        .iter()
                        .take(9)
                        .map(|t| format!("{}: {}", tr("Go to tab"), t.title())),
                );
                let picked = dialogs::palette(
                    &ctx,
                    &shell.look,
                    Id::unique("palette"),
                    tr("Search commands"),
                    &mut query,
                    &mut chosen,
                    &names,
                );
                match picked {
                    Picked::Open => self.sheet = Some(Sheet::Palette { query, chosen }),
                    Picked::Left => ctx.request_repaint(),
                    Picked::One(at) => {
                        ctx.request_repaint();
                        let command = match COMMANDS.get(at) {
                            Some((_, command)) => *command,
                            None => Command::Tab(at - COMMANDS.len()),
                        };
                        self.run(command, shell);
                    }
                }
            }
            Some(Sheet::Preferences) => {
                if self.preferences(&ctx, shell) {
                    self.sheet = Some(Sheet::Preferences);
                } else {
                    ctx.request_repaint();
                }
            }
            None => {}
        }
        if let Some(dialogs::Answer::Yes(ask)) = self.dialogs.show(&ctx, &shell.look, tr) {
            self.answer(ask);
        }
    }

    /// Draws the preferences. `false` once they are closed.
    fn preferences(&mut self, ctx: &ui::Context, shell: &mut Shell) -> bool {
        let before = self.settings;
        let settings = &mut self.settings;
        let look = &shell.look;
        let mut closed = false;
        let left = dialogs::sheet(ctx, look, Id::unique("preferences"), 480.0, |ui| {
            let shared = look.shared();
            closed = about::heading(
                ui,
                &shared,
                tr("Preferences"),
                Id::unique("close-preferences"),
            )
            .closed;
            let group = |ui: &mut Ui, name: &str| {
                ui.add_space(10.0);
                ui.label(
                    ui::RichText::new(name)
                        .font(look.strong(12.0))
                        .color(look.quiet()),
                );
            };
            group(ui, tr("Look"));
            forms::row(ui, look, tr("Appearance"), |ui| {
                let names = [tr("Follow the system"), tr("Light"), tr("Dark")];
                let mut at = match settings.appearance {
                    Appearance::System => 0,
                    Appearance::Light => 1,
                    Appearance::Dark => 2,
                };
                if widgets::segmented(ui, look, vec2(300.0, 30.0), &names, &mut at) {
                    settings.appearance = match at {
                        1 => Appearance::Light,
                        2 => Appearance::Dark,
                        _ => Appearance::System,
                    };
                }
            });
            forms::row(ui, look, tr("Font size"), |ui| {
                // Right to left: the last added is the first seen.
                if widgets::icon_button(ui, look, "plus", tr("Larger letters")).clicked() {
                    settings.font_size = (settings.font_size + 1.0).min(MAX_FONT);
                }
                ui.label(
                    ui::RichText::new(format!("{}", settings.font_size))
                        .font(look.regular(13.5))
                        .color(look.ink()),
                );
                if widgets::icon_button(ui, look, "minus", tr("Smaller letters")).clicked() {
                    settings.font_size = (settings.font_size - 1.0).max(MIN_FONT);
                }
            });
            forms::row(ui, look, tr("Cursor"), |ui| {
                let names = [tr("Block"), tr("Beam"), tr("Underline")];
                let mut at = match settings.cursor {
                    CursorShape::Block => 0,
                    CursorShape::Beam => 1,
                    CursorShape::Underline => 2,
                };
                if widgets::segmented(ui, look, vec2(300.0, 30.0), &names, &mut at) {
                    settings.cursor = match at {
                        1 => CursorShape::Beam,
                        2 => CursorShape::Underline,
                        _ => CursorShape::Block,
                    };
                }
            });
            forms::row(ui, look, tr("Blinking cursor"), |ui| {
                widgets::switch(ui, look, &mut settings.cursor_blink, tr("Blinking cursor"));
            });
            group(ui, tr("Behaviour"));
            forms::row(ui, look, tr("Scrollback"), |ui| {
                let drag = ui.add(
                    ui::DragValue::new(&mut settings.scrollback)
                        .range(0..=MAX_SCROLLBACK)
                        .speed(100.0),
                );
                let name = tr("Lines kept above the screen");
                ui.ctx()
                    .accesskit_node_builder(drag.id, |node| node.set_label(name));
                ui.label(ui::RichText::new(name).color(look.quiet()));
            });
            forms::row(ui, look, tr("Copy when selecting"), |ui| {
                widgets::switch(
                    ui,
                    look,
                    &mut settings.copy_on_select,
                    tr("Copy when selecting"),
                );
            });
            ui.label(
                ui::RichText::new(tr("Selecting text copies it, without Ctrl+Shift+C"))
                    .font(look.regular(11.5))
                    .color(look.quiet()),
            );
        });
        if self.settings != before {
            self.apply_settings(shell);
        }
        !(closed || left)
    }
}

fn on_screen(r: panes::Rect) -> Rect {
    Rect::from_min_size(pos2(r.x as f32, r.y as f32), vec2(r.w as f32, r.h as f32))
}
