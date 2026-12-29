// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Nodalix sessions have no Mutter DisplayConfig service.
mod store;

use crate::{
    app::{Cx, Page},
    bg::{Bg, Live},
    i18n::tr,
    kit,
};
use ajustes_core::screen_profile::Align;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, Rect, Sense, Stroke, Ui, WidgetInfo};
use store::Editor;

pub fn active() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").as_deref() == Ok("Nodalix")
}

enum Reply {
    Loaded(Option<Editor>),
    Saved(Result<Editor, std::io::Error>),
}

pub struct Native {
    answers: Live<Option<Reply>>,
    editor: Option<Editor>,
    pending: bool,
    message: Option<&'static str>,
    selected: usize,
}

impl Native {
    pub fn new(bg: &Bg) -> Self {
        let mut page = Self {
            answers: Live::new(bg, None),
            editor: None,
            pending: false,
            message: None,
            selected: 0,
        };
        page.refresh();
        page
    }
    fn refresh(&mut self) {
        self.pending = true;
        self.message = None;
        self.answers.run(|answers| async move {
            let result = Editor::load().ok();
            answers.set(|slot| *slot = Some(Reply::Loaded(result)));
        });
    }
    fn receive(&mut self) {
        let Some(answer) = self.answers.get().take() else {
            return;
        };
        self.pending = false;
        match answer {
            Reply::Loaded(editor) => {
                self.selected = 0;
                self.editor = editor;
            }
            Reply::Saved(Ok(editor)) => {
                self.editor = Some(editor);
                self.message = Some(tr("Saved for your next sign-in"));
            }
            Reply::Saved(Err(error)) => {
                self.message = Some(if error.kind() == std::io::ErrorKind::AlreadyExists {
                    tr("The file changed. Revert your edits and reload before saving.")
                } else {
                    tr("Could not save the screen layout")
                });
            }
        }
    }
}

impl Page for Native {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        self.receive();
        let look = cx.look;
        if self.pending {
            kit::spinner(ui, look);
            return;
        }
        let Some(editor) = &mut self.editor else {
            kit::banner(
                ui,
                look,
                tr("Could not read the screens or screens.conf. No changes were made."),
            );
            if kit::button(ui, look, tr("Reload")).clicked() {
                self.refresh();
            }
            return;
        };
        controls(ui, look, editor, &mut self.selected);
        if editor.dirty() && self.message == Some(tr("Saved for your next sign-in")) {
            self.message = None;
        }
        if let Some(text) = self.message {
            kit::banner(ui, look, text);
        }
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if editor.dirty() {
                if kit::primary(ui, look, tr("Save layout")).clicked() {
                    let mut copy = editor.clone();
                    self.pending = true;
                    self.answers.run(move |answers| async move {
                        let result = copy.save().map(|()| copy);
                        answers.set(|slot| *slot = Some(Reply::Saved(result)));
                    });
                }
                if kit::button(ui, look, tr("Revert")).clicked() {
                    let name = editor.draft.ports[self.selected].0.clone();
                    editor.undo();
                    self.selected = editor.draft.rank(&name);
                    self.message = None;
                }
            } else {
                reload = kit::button(ui, look, tr("Reload")).clicked();
            }
        });
        if reload {
            self.refresh();
        }
    }
}

fn controls(ui: &mut Ui, look: &Look, editor: &mut Editor, selected: &mut usize) {
    if editor.draft.ports.is_empty() {
        kit::quiet(ui, look, tr("No screens detected"));
        return;
    }
    kit::group(
        ui,
        look,
        tr("Arrangement"),
        if editor.draft.ports.iter().any(|(_, scale)| scale.is_none()) {
            tr("Changes take effect next time you sign in. The preview estimates automatic scaling.")
        } else {
            tr("Changes take effect next time you sign in.")
        },
        |rows| {
            preview(rows.next(), look, editor, selected);
            rows.row("monitor", tr("Layout"), "", |ui| {
                let items = [tr("Side by side"), tr("Stacked")];
                if let Some(i) = kit::pick(
                    ui,
                    look,
                    "orientation",
                    tr("Layout"),
                    &items,
                    Some(usize::from(editor.draft.vertical)),
                    174.,
                ) {
                    editor.draft.vertical = i == 1;
                }
            });
            rows.row("", tr("Alignment"), "", |ui| {
                let items = if editor.draft.vertical {
                    [tr("Left"), tr("Centered"), tr("Right")]
                } else {
                    [tr("Top"), tr("Centered"), tr("Bottom")]
                };
                let align = [Align::Start, Align::Center, Align::End];
                let current = align.iter().position(|v| *v == editor.draft.align);
                if let Some(i) =
                    kit::pick(ui, look, "align", tr("Alignment"), &items, current, 174.)
                {
                    editor.draft.align = align[i];
                }
            });
        },
    );
    kit::group(ui, look, tr("Selected screen"), "", |rows| {
        let names: Vec<_> = editor
            .draft
            .ports
            .iter()
            .enumerate()
            .map(|(i, (port, _))| format!("{} · {port}", i + 1))
            .collect();
        let labels: Vec<_> = names.iter().map(String::as_str).collect();
        let resolution = editor
            .size(*selected)
            .map(|(w, h)| format!("{w} × {h}"))
            .unwrap_or_else(|| tr("Disconnected").to_owned());
        rows.row("monitor", tr("Connector"), &resolution, |ui| {
            if let Some(i) = kit::pick(
                ui,
                look,
                "connector",
                tr("Connector"),
                &labels,
                Some(*selected),
                174.,
            ) {
                *selected = i;
            }
        });
        if names.len() > 1 {
            rows.row("", tr("Position"), "", |ui| {
                let names: Vec<_> = (1..=names.len()).map(|i| i.to_string()).collect();
                let labels: Vec<_> = names.iter().map(String::as_str).collect();
                if let Some(to) = kit::pick(
                    ui,
                    look,
                    "order",
                    tr("Position"),
                    &labels,
                    Some(*selected),
                    174.,
                ) {
                    let port = editor.draft.ports.remove(*selected);
                    editor.draft.ports.insert(to, port);
                    *selected = to;
                }
            });
        }
        rows.row("", tr("Scale"), "", |ui| {
            let scale = &mut editor.draft.ports[*selected].1;
            let mut values: Vec<_> = std::iter::once(None)
                .chain((2..=16).map(|v| Some(f64::from(v) / 4.)))
                .collect();
            if !values.contains(scale) {
                values.push(*scale);
            }
            let names: Vec<_> = values
                .iter()
                .map(|v| {
                    v.map_or_else(
                        || tr("Automatic").to_string(),
                        |n| format!("{} %", (n * 10000.).round() / 100.),
                    )
                })
                .collect();
            let labels: Vec<_> = names.iter().map(String::as_str).collect();
            if let Some(i) = kit::pick(
                ui,
                look,
                "scale",
                tr("Scale"),
                &labels,
                values.iter().position(|v| v == scale),
                174.,
            ) {
                *scale = values[i];
            }
        });
    });
}

fn preview(ui: &mut Ui, look: &Look, editor: &Editor, selected: &mut usize) {
    let layout = editor.layout();
    if layout.is_empty() {
        kit::quiet(ui, look, tr("No screens detected"));
        return;
    }
    let width = layout
        .iter()
        .map(|(_, (x, _), (w, _))| x + w)
        .max()
        .unwrap_or(1) as f32;
    let height = layout
        .iter()
        .map(|(_, (_, y), (_, h))| y + h)
        .max()
        .unwrap_or(1) as f32;
    let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), 168.), Sense::hover());
    let k = ((area.width() - 40.) / width)
        .min((area.height() - 36.) / height)
        .max(0.);
    let origin = area.center() - vec2(width, height) * k * 0.5;
    for (i, (x, y), (w, h)) in layout {
        let area = Rect::from_min_size(
            origin + vec2(x as f32, y as f32) * k,
            vec2(w as f32, h as f32) * k,
        );
        let port = &editor.draft.ports[i].0;
        let response = ui.interact(area, ui.scope_id().with(("preview", port)), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(ui::Role::Button, true, port));
        if response.clicked() {
            *selected = i;
        }
        let active = i == *selected;
        let ink = if active {
            look.color(look.palette.accent_default)
        } else {
            look.quiet()
        };
        let rect = area.shrink(2.0_f32.min(area.width().min(area.height()) * 0.2));
        let paint = ui.painter_at(area);
        paint.rect_filled(
            rect,
            8,
            ink.gamma_multiply(if active || response.hovered() {
                0.16
            } else {
                0.07
            }),
        );
        paint.rect_stroke(
            rect,
            8,
            Stroke::new(
                if active || response.has_focus() {
                    2.2
                } else {
                    1.
                },
                ink,
            ),
            ui::StrokeKind::Inside,
        );
        let large = rect.width() > 106. && rect.height() > 72.;
        if rect.width() > 18. && rect.height() > 20. {
            paint.text(
                rect.center() - vec2(0., if large { 9. } else { 0. }),
                ui::Align2::CENTER_CENTER,
                (i + 1).to_string(),
                look.strong(if large { 28. } else { 15. }),
                look.ink(),
            );
        }
        if large {
            paint.text(
                rect.center() + vec2(0., 17.),
                ui::Align2::CENTER_CENTER,
                port,
                look.medium(12.),
                look.ink(),
            );
        }
        response.on_hover_text(port);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn choosing_the_second_monitor_only_changes_the_inspector() {
        let ctx = ui::Context::default();
        let shell = nodalix_nui::Shell::detached(ctx.clone());
        let editor = Editor::example();
        let mut selected = 0;
        let mut frame = |events| {
            let input = ui::RawInput {
                screen_rect: Some(Rect::from_min_size(ui::Pos2::ZERO, vec2(440., 190.))),
                events,
                ..Default::default()
            };
            let mut frame =
                ctx.run_ui(input, |ui| preview(ui, &shell.look, &editor, &mut selected));
            frame.textures_delta.clear();
        };
        frame(vec![]);
        let pos = ui::pos2(300., 86.);
        for pressed in [true, false] {
            frame(vec![
                ui::Event::PointerMoved(pos),
                ui::Event::PointerButton {
                    pos,
                    button: ui::PointerButton::Primary,
                    pressed,
                    modifiers: ui::Modifiers::NONE,
                },
            ]);
        }
        assert_eq!(selected, 1);
        assert!(!editor.dirty());
    }
}
