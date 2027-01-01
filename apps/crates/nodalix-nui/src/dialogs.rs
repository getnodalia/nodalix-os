//! The windows every app has the same way: a notice, a question, a line of text to type, a
//! choice from a list, the shortcut list and About. One at a time, over the window.

use eframe::egui::{
    self, vec2, Context, CornerRadius, Frame, Id, Key, Margin, Modifiers, RichText, Sense, Ui,
};
use nodalia_theme::{about, creator};
use nodalix_base::{Section, Tr};

use crate::theme::Look;
use crate::{accel, forms, widgets};

/// A dialog on screen. `T` says what it was asked for.
pub enum Dialog<T> {
    Notice {
        heading: String,
        body: String,
    },
    /// A yes-or-no question before something is lost.
    Confirm {
        heading: String,
        body: String,
        accept: String,
        ask: T,
    },
    /// A line of text to type.
    Text {
        heading: String,
        text: String,
        accept: String,
        ask: T,
    },
    /// One of a list.
    Choose {
        heading: String,
        choices: Vec<String>,
        chosen: usize,
        accept: String,
        ask: T,
    },
    Shortcuts(&'static [Section]),
    About {
        name: String,
        comments: String,
        version: &'static str,
        icon: &'static str,
    },
}

/// What a dialog answered with.
#[derive(Debug, PartialEq, Eq)]
pub enum Answer<T> {
    Yes(T),
    Text(T, String),
    Chosen(T, usize),
}

/// The dialog open, if any.
pub struct Dialogs<T> {
    open: Option<Dialog<T>>,
    /// Counts dialogs, so that each one starts fresh.
    turn: u64,
}

impl<T> Default for Dialogs<T> {
    fn default() -> Self {
        Self {
            open: None,
            turn: 0,
        }
    }
}

impl<T: Copy> Dialogs<T> {
    pub fn present(&mut self, dialog: Dialog<T>) {
        self.turn += 1;
        self.open = Some(dialog);
    }

    pub fn notice(&mut self, heading: impl Into<String>, body: impl Into<String>) {
        self.present(Dialog::Notice {
            heading: heading.into(),
            body: body.into(),
        });
    }

    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Takes the open dialog away without an answer.
    pub fn dismiss(&mut self) {
        self.open = None;
    }

    /// Draws the open dialog and returns its answer when it has one.
    pub fn show(&mut self, ctx: &Context, look: &Look, tr: Tr) -> Option<Answer<T>> {
        let dialog = self.open.as_mut()?;
        let id = Id::unique(("nodalix-dialog", self.turn));
        let narrow = !matches!(dialog, Dialog::Shortcuts(_) | Dialog::About { .. });
        let width: f32 = if narrow { 380.0 } else { 460.0 };
        let mut answer = None;
        let mut close = false;
        if sheet(ctx, look, id, width, |ui| {
            draw(ui, look, tr, dialog, &mut answer, &mut close);
        }) {
            close = true;
        }
        if close || answer.is_some() {
            self.open = None;
            // The card is still on screen until another frame is drawn.
            ctx.request_repaint();
        }
        answer
    }
}

/// A card over the window, dimmed behind, for a dialog of the app's own. `true` when the person
/// asked to leave it, with Escape or a click outside.
pub fn sheet(ctx: &Context, look: &Look, id: Id, width: f32, add: impl FnOnce(&mut Ui)) -> bool {
    let appear = ctx.animate_bool_responsive(id.with("appear"), true);
    let frame = Frame::NONE
        .fill(look.color(look.palette.surface_overlay))
        .corner_radius(CornerRadius::same(20))
        .shadow(egui::Shadow {
            offset: [0, 6],
            blur: 24,
            spread: 0,
            color: look.color(look.palette.elevation_overlay.color),
        })
        .inner_margin(Margin::same(20));
    egui::Modal::new(id)
        .frame(frame)
        .backdrop_color(
            look.color(look.palette.scrim_default)
                .gamma_multiply(appear),
        )
        .show(ctx, |ui| {
            ui.set_opacity(appear);
            ui.set_width(sheet_width(width, ctx.content_rect().width()));
            add(ui);
        })
        .should_close()
}

pub fn heading(ui: &mut Ui, look: &Look, text: &str) {
    ui.label(
        RichText::new(text)
            .font(look.strong(16.0))
            .color(look.ink()),
    );
    ui.add_space(6.0);
}

/// The buttons at the foot, the main one last. Enter presses it.
fn buttons(ui: &mut Ui, look: &Look, tr: Tr, accept: &str, ready: bool, close: &mut bool) -> bool {
    let shared = look.shared();
    let mut yes = false;
    ui.add_space(16.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        yes = creator::primary_button(ui, &shared, accept, ready).clicked();
        if creator::secondary_button(ui, &shared, tr("Cancel"), true).clicked() {
            *close = true;
        }
    });
    let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    yes || (ready && enter)
}

fn draw<T: Copy>(
    ui: &mut Ui,
    look: &Look,
    tr: Tr,
    dialog: &mut Dialog<T>,
    answer: &mut Option<Answer<T>>,
    close: &mut bool,
) {
    let shared = look.shared();
    match dialog {
        Dialog::Notice { heading: h, body } => {
            heading(ui, look, h);
            ui.label(RichText::new(body.as_str()).color(look.quiet()));
            ui.add_space(16.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if creator::primary_button(ui, &shared, tr("OK"), true).clicked() {
                    *close = true;
                }
            });
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                *close = true;
            }
        }
        Dialog::Confirm {
            heading: h,
            body,
            accept,
            ask,
        } => {
            heading(ui, look, h);
            ui.label(RichText::new(body.as_str()).color(look.quiet()));
            if buttons(ui, look, tr, accept, true, close) {
                *answer = Some(Answer::Yes(*ask));
            }
        }
        Dialog::Text {
            heading: h,
            text,
            accept,
            ask,
        } => {
            heading(ui, look, h);
            let field = creator::field_frame(&shared)
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.add(
                        egui::TextEdit::singleline(text)
                            .frame(Frame::NONE)
                            .margin(Margin::ZERO)
                            .min_size(egui::vec2(0.0, 20.0))
                            .align(egui::Align2::LEFT_CENTER)
                            .desired_width(f32::INFINITY),
                    )
                })
                .inner;
            ui.ctx()
                .accesskit_node_builder(field.id, |node| node.set_label(h.as_str()));
            if ui.memory(|m| m.focused().is_none()) {
                field.request_focus();
            }
            let typed = text.trim().to_string();
            // Enter leaves a one-line field, so it is read here as well.
            let entered = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            let pressed = buttons(ui, look, tr, accept, !typed.is_empty(), close);
            if pressed || (entered && !typed.is_empty()) {
                *answer = Some(Answer::Text(*ask, typed));
            }
        }
        Dialog::Choose {
            heading: h,
            choices,
            chosen,
            accept,
            ask,
        } => {
            heading(ui, look, h);
            egui::ScrollArea::vertical()
                .max_height(260.0)
                .show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    for (at, choice) in choices.iter().enumerate() {
                        if widgets::row(ui, look, "folder", choice, "", at == *chosen).clicked() {
                            *chosen = at;
                        }
                    }
                });
            ui.input_mut(|i| {
                if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                    *chosen = (*chosen + 1).min(choices.len().saturating_sub(1));
                }
                if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                    *chosen = chosen.saturating_sub(1);
                }
            });
            if buttons(ui, look, tr, accept, true, close) {
                *answer = Some(Answer::Chosen(*ask, *chosen));
            }
        }
        Dialog::Shortcuts(sections) => {
            if about::heading(
                ui,
                &shared,
                tr("Keyboard shortcuts"),
                Id::unique("close-shortcuts"),
            )
            .closed
            {
                *close = true;
            }
            let height = ui.ctx().content_rect().height() * 0.65;
            egui::ScrollArea::vertical()
                .max_height(height)
                .min_scrolled_height(height)
                .show(ui, |ui| {
                    // The scroll bar floats over the edge: the keys keep clear of it.
                    let clear = Margin {
                        right: 14,
                        ..Margin::ZERO
                    };
                    Frame::NONE.inner_margin(clear).show(ui, |ui| {
                        for (title, items) in *sections {
                            ui.add_space(12.0);
                            ui.label(
                                RichText::new(tr(title))
                                    .font(look.strong(12.0))
                                    .color(look.quiet()),
                            );
                            for (name, keys) in *items {
                                shortcut_row(ui, look, tr(name), keys);
                            }
                        }
                    });
                });
        }
        Dialog::About {
            name,
            comments,
            version,
            icon,
        } => {
            if about::heading(ui, &shared, tr("About"), Id::unique("close-about")).closed {
                *close = true;
            }
            let info = about::Info {
                name,
                version,
                tagline: comments,
                suite: "Nodalix",
                links: &[],
                footer: "GPL-3.0-or-later",
            };
            let ink = look.color(look.palette.text_on_accent);
            let fill = look.color(look.palette.accent_default);
            about::page(ui, &shared, &info, |ui, rect| {
                ui.painter().rect_filled(rect, CornerRadius::same(22), fill);
                widgets::icon(ui, rect.shrink(22.0), icon, ink);
            });
        }
    }
}

/// What became of a [`palette`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Picked {
    /// Still on screen.
    Open,
    /// Left without choosing.
    Left,
    One(usize),
}

/// A list over the window, narrowed by typing and chosen with the pointer or the arrows and
/// Enter: the command palette. `search` names the field.
pub fn palette(
    ctx: &Context,
    look: &Look,
    id: Id,
    search: &str,
    query: &mut String,
    chosen: &mut usize,
    names: &[String],
) -> Picked {
    let mut picked = Picked::Open;
    let left = sheet(ctx, look, id, 420.0, |ui| {
        let moved = ui.input_mut(|i| {
            let down = i.consume_key(Modifiers::NONE, Key::ArrowDown);
            let up = i.consume_key(Modifiers::NONE, Key::ArrowUp);
            i32::from(down) - i32::from(up)
        });
        let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
        let before = query.clone();
        let field = forms::field(ui, look, query, search, 1);
        // The field takes the keyboard as soon as the card shows.
        if ui.memory(|m| m.focused()) != Some(field.id) {
            field.request_focus();
        }
        if *query != before {
            *chosen = 0;
        }
        let wanted = query.to_lowercase();
        let found: Vec<usize> = (0..names.len())
            .filter(|&at| names[at].to_lowercase().contains(&wanted))
            .collect();
        *chosen = (*chosen as i32 + moved).clamp(0, found.len().saturating_sub(1) as i32) as usize;
        ui.add_space(8.0);
        egui::ScrollArea::vertical()
            .max_height(320.0)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for (row, &at) in found.iter().enumerate() {
                    let response = widgets::row(ui, look, "", &names[at], "", row == *chosen);
                    if row == *chosen && moved != 0 {
                        response.scroll_to_me(None);
                    }
                    if response.clicked() {
                        picked = Picked::One(at);
                    }
                }
            });
        if enter {
            if let Some(&at) = found.get(*chosen) {
                picked = Picked::One(at);
            }
        }
    });
    match picked {
        Picked::Open if left => Picked::Left,
        other => other,
    }
}

/// A question with three answers, such as "save the changes?": the first on the left, which
/// Escape also gives, then the second and the main one on the right. `None` while it is open.
pub fn question(
    ctx: &Context,
    look: &Look,
    id: Id,
    title: &str,
    body: &str,
    choices: [&str; 3],
) -> Option<usize> {
    let mut answer = None;
    let left = sheet(ctx, look, id, 420.0, |ui| {
        heading(ui, look, title);
        ui.add(egui::Label::new(RichText::new(body).color(look.quiet())).wrap());
        ui.add_space(14.0);
        let shared = look.shared();
        ui.horizontal(|ui| {
            if creator::secondary_button(ui, &shared, choices[0], true).clicked() {
                answer = Some(0);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if creator::primary_button(ui, &shared, choices[2], true).clicked() {
                    answer = Some(2);
                }
                if creator::secondary_button(ui, &shared, choices[1], true).clicked() {
                    answer = Some(1);
                }
            });
        });
    });
    answer.or(left.then_some(0))
}

fn shortcut_row(ui: &mut Ui, look: &Look, name: &str, keys: &str) {
    let height = look.size(26.0);
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let pressed = accel::label(keys, nodalix_base::spanish());
    // Painted text says nothing to a screen reader: the row says it.
    let spoken = format!("{name}: {pressed}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::accesskit::Role::Label, true, &spoken));
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        name,
        look.regular(13.5),
        look.ink(),
    );
    ui.painter().text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        pressed,
        look.regular(12.5),
        look.quiet(),
    );
}

fn sheet_width(width: f32, viewport: f32) -> f32 {
    (width - 40.0).min(viewport - 80.0).max(1.0)
}

#[test]
fn sheets_keep_their_gutters_even_on_a_narrow_screen() {
    assert_eq!(sheet_width(420.0, 1024.0), 380.0);
    assert_eq!(sheet_width(420.0, 320.0), 240.0);
    assert_eq!(sheet_width(420.0, 48.0), 1.0);
}
