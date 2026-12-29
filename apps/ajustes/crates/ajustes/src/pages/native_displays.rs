// SPDX-License-Identifier: GPL-3.0-or-later
//! Native Nodalix sessions have no Mutter DisplayConfig service.
mod live;
mod store;
mod watch;

use live::{Kept, Preview};
use nodalix_nui::dialogs::{heading, sheet};
use std::time::{Duration, Instant};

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
use watch::Watch;

pub fn active() -> bool {
    std::env::var("XDG_CURRENT_DESKTOP").as_deref() == Ok("Nodalix")
}

enum Reply {
    Loaded(Option<(Editor, Option<Watch>)>),
    Ready(std::io::Result<Preview>),
    Kept(std::io::Result<Kept>),
}

enum Pending {
    Idle,
    Loading,
    Starting,
    Keeping,
}

pub struct Native {
    answers: Live<Option<Reply>>,
    editor: Option<Editor>,
    pending: Pending,
    watch: Option<Watch>,
    reload: bool,
    trial: Option<Preview>,
    message: Option<&'static str>,
    selected: usize,
}

impl Native {
    pub fn new(bg: &Bg) -> Self {
        let mut page = Self {
            answers: Live::new(bg, None),
            editor: None,
            pending: Pending::Idle,
            watch: None,
            reload: false,
            trial: None,
            message: None,
            selected: 0,
        };
        page.refresh();
        page
    }
    fn refresh(&mut self) {
        self.watch = None;
        self.reload = false;
        self.pending = Pending::Loading;
        self.message = None;
        self.answers.run(|answers| async move {
            let result = Editor::load(&answers.bg).ok();
            answers.set(|slot| *slot = Some(Reply::Loaded(result)));
        });
    }
    fn receive(&mut self) {
        let Some(answer) = self.answers.get().take() else {
            return;
        };
        self.pending = Pending::Idle;
        match answer {
            Reply::Loaded(Some((fresh, watch))) => {
                self.watch = watch;
                if let Some(editor) = &mut self.editor {
                    self.message = match editor.reconnect(fresh, &mut self.selected) {
                        Ok(true) => Some(tr(
                            "An unavailable display mode was reset. Other edits were kept.",
                        )),
                        Ok(false) => None,
                        Err(_) => Some(tr(
                            "Could not refresh the screens. Your edits are still here.",
                        )),
                    };
                } else {
                    self.selected = fresh.selection(None);
                    self.editor = Some(fresh);
                }
            }
            Reply::Loaded(None) => {
                if self.editor.as_ref().is_some_and(Editor::dirty) {
                    self.message = Some(tr(
                        "Could not refresh the screens. Your edits are still here.",
                    ));
                } else {
                    self.editor = None;
                }
            }
            Reply::Ready(Ok(trial)) => {
                self.trial = Some(trial);
                self.message = None;
            }
            Reply::Kept(Ok(Kept::Saved(editor))) => {
                self.editor = Some(editor);
                self.message = None;
                self.answers.bg.toast(tr("Screen layout applied and saved"));
            }
            Reply::Kept(Ok(Kept::SessionOnly)) => {
                self.message = Some(tr(
                    "Applied for this session only. The profile could not be saved.",
                ));
            }
            Reply::Ready(Err(error)) | Reply::Kept(Err(error)) => {
                self.message = Some(if error.kind() == std::io::ErrorKind::AlreadyExists {
                    tr("The file changed. Revert your edits and reload before saving.")
                } else {
                    tr("The display change was not confirmed. Check the screens and try again.")
                });
            }
        }
    }

    fn abandon(&mut self) {
        if matches!(self.pending, Pending::Loading | Pending::Starting) {
            // A reply already in flight must close its connection even if the page is cached.
            self.answers = Live::new(&self.answers.bg, None);
            self.pending = Pending::Idle;
        }
        if self.trial.take().is_some() {
            if let Some(editor) = &mut self.editor {
                revert(editor, &mut self.selected);
            }
            self.message = None;
        }
    }
}

fn revert(editor: &mut Editor, selected: &mut usize) {
    let name = editor.draft.ports.get(*selected).map(|p| p.0.clone());
    editor.undo();
    *selected = editor.selection(name.as_deref());
}

enum Decision {
    Keep,
    Revert,
    Interrupted,
}

fn confirm(ctx: &ui::Context, look: &Look, trial: &mut Preview) -> Option<Decision> {
    let now = Instant::now();
    let Some(left) = trial.remaining(now) else {
        // The trial socket may close before the rescan event reaches the UI.
        return Some(if trial.expired(now) {
            Decision::Revert
        } else {
            Decision::Interrupted
        });
    };
    let mut answer = None;
    let closed = sheet(
        ctx,
        look,
        ui::Id::unique("native display trial"),
        420.,
        |ui| {
            heading(ui, look, tr("Keep these display settings?"));
            kit::quiet(
                ui,
                look,
                &tr("The previous settings come back in %d seconds")
                    .replace("%d", &left.to_string()),
            );
            ui.add_space(12.);
            kit::bar(
                ui,
                look,
                left as f64 / ajustes_core::screen_profile::PREVIEW.as_secs_f64(),
                ui.available_width(),
            );
            ui.add_space(16.);
            ui.horizontal_wrapped(|ui| {
                if kit::button(ui, look, tr("Revert settings")).clicked() {
                    answer = Some(Decision::Revert);
                }
                if kit::primary(ui, look, tr("Keep changes")).clicked() {
                    answer = Some(Decision::Keep);
                }
            });
        },
    );
    ctx.request_repaint_after(Duration::from_millis(200));
    if closed {
        Some(Decision::Revert)
    } else {
        answer
    }
}

impl Page for Native {
    fn leave(&mut self) {
        self.abandon();
        self.watch = None;
        self.reload = true;
    }
    fn closing(&mut self) {
        self.leave();
    }

    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        self.receive();
        let look = cx.look;
        if matches!(self.pending, Pending::Idle)
            && (self.reload || self.watch.as_ref().is_some_and(Watch::changed))
        {
            self.trial = None;
            self.refresh();
        }
        if !matches!(self.pending, Pending::Idle) {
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
        if let Some(trial) = &mut self.trial {
            ui.add_enabled_ui(false, |ui| controls(ui, look, editor, &mut self.selected));
            match confirm(ui.ctx(), look, trial) {
                Some(Decision::Keep) => {
                    let trial = self.trial.take().unwrap();
                    let copy = editor.clone();
                    self.pending = Pending::Keeping;
                    self.answers.run(move |answers| async move {
                        let result = trial.keep(copy);
                        answers.set(|slot| *slot = Some(Reply::Kept(result)));
                    });
                }
                Some(Decision::Revert) => self.abandon(),
                Some(Decision::Interrupted) => {
                    self.trial = None;
                    self.refresh();
                }
                None => return,
            }
            ui.ctx().request_repaint();
            return;
        }
        controls(ui, look, editor, &mut self.selected);
        if let Some(text) = self.message {
            kit::banner(ui, look, text);
        }
        let mut reload = false;
        ui.horizontal_wrapped(|ui| {
            if editor.dirty() {
                if kit::primary(ui, look, tr("Apply")).clicked() {
                    let copy = editor.clone();
                    self.message = None;
                    self.pending = Pending::Starting;
                    self.answers.run(move |answers| async move {
                        let result = Preview::request(&copy);
                        answers.set(|slot| *slot = Some(Reply::Ready(result)));
                    });
                }
                if kit::button(ui, look, tr("Revert")).clicked() {
                    revert(editor, &mut self.selected);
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

fn resolution_picker(ui: &mut Ui, look: &Look, editor: &mut Editor, index: usize) {
    let (Some(panel), Some(mode)) = (editor.panel(index), editor.timing(index)) else {
        return;
    };
    let mut sizes: Vec<_> = panel
        .choices
        .keys()
        .rev()
        .map(|m| (m.width, m.height))
        .collect();
    sizes.dedup();
    let mut names = vec![tr("Automatic").to_string()];
    names.extend(sizes.iter().map(|(w, h)| format!("{w} × {h}")));
    let labels: Vec<_> = names.iter().map(String::as_str).collect();
    let port = &editor.draft.ports[index].0;
    let selected = match editor.draft.timings.get(port) {
        Some(t) if panel.choices.contains_key(t) => sizes
            .iter()
            .position(|&size| size == (mode.width, mode.height))
            .map(|i| i + 1),
        _ => Some(0),
    };
    if let Some(i) = kit::pick(
        ui,
        look,
        "native-resolution",
        tr("Resolution"),
        &labels,
        selected,
        174.,
    ) {
        let choice = i
            .checked_sub(1)
            .and_then(|i| panel.nearest(sizes[i], mode.refresh));
        editor.set_timing(index, choice);
    }
}

fn decimal(value: f64, spanish: bool) -> String {
    let digits = value.to_string();
    if spanish && value.fract() != 0. {
        digits.replace('.', ",")
    } else {
        digits
    }
}

fn rate_picker(ui: &mut Ui, look: &Look, editor: &mut Editor, index: usize) {
    let (Some(panel), Some(mode)) = (editor.panel(index), editor.timing(index)) else {
        return;
    };
    let rates: Vec<_> = panel
        .choices
        .keys()
        .rev()
        .copied()
        .filter(|t| t.width == mode.width && t.height == mode.height)
        .collect();
    let names: Vec<_> = rates
        .iter()
        .map(|t| {
            format!(
                "{} Hz",
                decimal(f64::from(t.refresh) / 1000., nodalix_base::spanish())
            )
        })
        .collect();
    let labels: Vec<_> = names.iter().map(String::as_str).collect();
    if let Some(i) = kit::pick(
        ui,
        look,
        "native-refresh",
        tr("Refresh rate"),
        &labels,
        rates.iter().position(|t| *t == mode),
        174.,
    ) {
        editor.set_timing(index, Some(rates[i]));
    }
}

fn details(editor: &Editor, index: usize) -> String {
    if let Some(t) = editor.timing(index) {
        format!(
            "{} × {} · {} Hz",
            t.width,
            t.height,
            decimal(f64::from(t.refresh) / 1000., nodalix_base::spanish())
        )
    } else {
        editor
            .size(index)
            .map(|(w, h)| format!("{w} × {h}"))
            .unwrap_or_else(|| tr("Disconnected").to_owned())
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
        if editor.estimates_scale() {
            tr("Apply to try the layout for 20 seconds. The preview estimates automatic scaling.")
        } else {
            tr("Apply to try the layout for 20 seconds.")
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
        let resolution = details(editor, *selected);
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
        if editor.panel(*selected).is_some() {
            rows.row("", tr("Resolution"), "", |ui| {
                resolution_picker(ui, look, editor, *selected);
            });
            rows.row("", tr("Refresh rate"), "", |ui| {
                rate_picker(ui, look, editor, *selected);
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
                        |n| {
                            format!(
                                "{} %",
                                decimal((n * 10000.).round() / 100., nodalix_base::spanish())
                            )
                        },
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

struct DraggedScreen(String);

fn preview(ui: &mut Ui, look: &Look, editor: &mut Editor, selected: &mut usize) {
    let layout = editor.layout();
    let can_move = layout.len() > 1
        && ui.is_enabled()
        && ui.input(|i| {
            i.focused
                && !i
                    .events
                    .iter()
                    .any(|e| matches!(e, ui::Event::WindowFocused(false)))
        });
    if !can_move && ui::DragAndDrop::has_payload_of_type::<DraggedScreen>(ui.ctx()) {
        ui::DragAndDrop::clear_payload(ui.ctx());
    }
    if layout.is_empty() {
        kit::quiet(ui, look, tr("No screens detected"));
        return;
    }
    let mut dropped = None;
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
        let sense = if can_move {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let response = ui.interact(area, ui.scope_id().with(("preview", port)), sense);
        if can_move && response.drag_started_by(ui::PointerButton::Primary) {
            response.dnd_set_drag_payload(DraggedScreen(port.clone()));
        }
        let target = can_move
            && response
                .dnd_hover_payload::<DraggedScreen>()
                .is_some_and(|source| source.0 != *port);
        if target && ui.input(|i| i.pointer.button_released(ui::PointerButton::Primary)) {
            dropped = response
                .dnd_release_payload::<DraggedScreen>()
                .map(|source| (source, i));
        }
        if can_move && response.hovered() {
            ui.ctx().set_cursor_icon(ui::CursorIcon::Grab);
        }
        let label = format!("{} · {port} · {}", i + 1, details(editor, i));
        response.widget_info(|| WidgetInfo::labeled(ui::Role::Button, true, &label));
        if response.clicked() {
            *selected = i;
        }
        let active = i == *selected;
        let ink = if active || target {
            look.color(look.palette.accent_default)
        } else {
            look.quiet()
        };
        let rect = area.shrink(2.0_f32.min(area.width().min(area.height()) * 0.2));
        let paint = ui.painter_at(area);
        paint.rect_filled(
            rect,
            8,
            ink.gamma_multiply(if target {
                0.28
            } else if active || response.hovered() {
                0.16
            } else {
                0.07
            }),
        );
        paint.rect_stroke(
            rect,
            8,
            Stroke::new(
                if target {
                    3.
                } else if active || response.has_focus() {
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
        response.on_hover_text(label);
    }
    if let Some((source, to)) = dropped {
        if let Some(new_index) = editor.move_screen(&source.0, to) {
            *selected = new_index;
            ui.ctx().request_repaint();
        }
    }
    if can_move {
        kit::quiet(
            ui,
            look,
            tr("Drag a screen onto another to change its position."),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_rates_and_custom_scales_use_the_display_language() {
        assert_eq!(decimal(59.94, true), "59,94");
        assert_eq!(decimal(59.941, false), "59.941");
        assert_eq!(decimal(120., true), "120");
        assert_eq!(decimal(112.5, true), "112,5");
    }

    #[test]
    fn leaving_ignores_a_stale_catalog_and_keeps_unapplied_edits() {
        let (bg, _) = Bg::detached(Default::default());
        let mut page = Native::new(&bg);
        let mut editor = Editor::example();
        editor.draft.vertical = true;
        page.editor = Some(editor);
        page.answers
            .set(|slot| *slot = Some(Reply::Loaded(Some((Editor::example(), None)))));
        page.leave();
        page.receive();
        assert!(page.reload);
        assert!(page.editor.unwrap().draft.vertical);
        assert!(matches!(page.pending, Pending::Idle));
    }

    #[test]
    fn dragging_selects_the_moved_monitor_unless_escape_or_focus_loss_cancels() {
        for interrupt in [
            Some(ui::Event::WindowFocused(false)),
            Some(ui::Event::Key {
                key: ui::Key::Escape,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: ui::Modifiers::NONE,
            }),
            None,
        ] {
            let ctx = ui::Context::default();
            let shell = nodalix_nui::Shell::detached(ctx.clone());
            let mut editor = Editor::example();
            let mut selected = 0;
            let mut frame = |events| {
                let input = ui::RawInput {
                    screen_rect: Some(Rect::from_min_size(ui::Pos2::ZERO, vec2(440., 220.))),
                    events,
                    ..Default::default()
                };
                let mut out = ctx.run_ui(input, |ui| {
                    preview(ui, &shell.look, &mut editor, &mut selected)
                });
                out.textures_delta.clear();
            };
            let press = |pos, pressed| ui::Event::PointerButton {
                pos,
                button: ui::PointerButton::Primary,
                pressed,
                modifiers: ui::Modifiers::NONE,
            };
            let from = ui::pos2(95., 86.);
            let to = ui::pos2(300., 86.);
            frame(vec![]);
            frame(vec![ui::Event::PointerMoved(from), press(from, true)]);
            frame(vec![ui::Event::PointerMoved(to)]);
            let cancel = interrupt.is_some();
            if let Some(event) = interrupt {
                frame(vec![event]);
            }
            frame(vec![press(to, false)]);
            assert_eq!(selected, usize::from(!cancel));
            assert_eq!(editor.draft.ports[selected].0, "eDP-1");
            assert_eq!(editor.dirty(), !cancel);
        }
    }

    #[test]
    fn choosing_the_second_monitor_only_changes_the_inspector() {
        let ctx = ui::Context::default();
        let shell = nodalix_nui::Shell::detached(ctx.clone());
        let mut editor = Editor::example();
        let mut selected = 0;
        let mut frame = |events| {
            let input = ui::RawInput {
                screen_rect: Some(Rect::from_min_size(ui::Pos2::ZERO, vec2(440., 190.))),
                events,
                ..Default::default()
            };
            let mut frame = ctx.run_ui(input, |ui| {
                preview(ui, &shell.look, &mut editor, &mut selected)
            });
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
