// SPDX-License-Identifier: GPL-3.0-or-later
//! Search and notification text use NodUI's retained tree. Keep the query in
//! this menu only, and the trees only for rows that are actually on screen.

use std::collections::HashMap;

use chrono::NaiveDateTime;
use egui::{Key, Modifiers, Rect, Ui, UiBuilder, vec2};
use nodalia_theme::{Palette, Rgba};
use nodui_core::{
    field::{FieldColors, TextField},
    geometry::Point,
    reactive::Signal,
    scene::{Color, Stroke, TextStyle},
    view::{Align, FrameStyle, column_with, empty, frame, styled_text},
};
use nodui_egui::Host;

use super::{Past, model};

fn color(c: Rgba) -> Color {
    Color::rgba(c.r, c.g, c.b, c.a)
}

/// Search Spanish text with and without accents, keeping ñ distinct from n.
fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .filter_map(|ch| match ch {
            'á' => Some('a'),
            'é' => Some('e'),
            'í' => Some('i'),
            'ó' => Some('o'),
            'ú' | 'ü' => Some('u'),
            '\u{301}' | '\u{308}' => None,
            _ => Some(ch),
        })
        .collect()
}

#[derive(Clone, Copy, PartialEq)]
struct Colors {
    text: Color,
    secondary: Color,
    subtle: Color,
    accent: Color,
    fill: Color,
}

impl From<&Palette> for Colors {
    fn from(p: &Palette) -> Self {
        Self {
            text: color(p.text_primary),
            secondary: color(p.text_secondary),
            subtle: color(p.text_tertiary),
            accent: color(p.accent_default),
            fill: color(p.control_bg),
        }
    }
}

struct Row {
    host: Host,
    source: Signal<String>,
    title: Signal<String>,
    body: Signal<String>,
}

impl Row {
    fn new(ink: &Signal<Colors>) -> Self {
        let source = Signal::new(String::new());
        let title = Signal::new(String::new());
        let body = Signal::new(String::new());
        let [a, b, c] = [ink.clone(), ink.clone(), ink.clone()];
        let host = Host::new(column_with(
            3.0,
            Align::Stretch,
            [
                styled_text(source.clone(), TextStyle::new(11.0).one_line(), move || {
                    a.get().subtle
                }),
                styled_text(title.clone(), TextStyle::new(14.0).one_line(), move || {
                    b.get().text
                }),
                styled_text(body.clone(), TextStyle::new(12.0).one_line(), move || {
                    c.get().secondary
                }),
            ],
        ));
        Self {
            host,
            source,
            title,
            body,
        }
    }

    fn show(&mut self, ui: &mut Ui, area: Rect, notice: &Past, now: NaiveDateTime) {
        let ago = model::ago(now, notice.at);
        self.source.set(if notice.app.is_empty() {
            ago
        } else {
            format!("{} · {ago}", notice.app)
        });
        if self.title.with(|title| title != &notice.summary) {
            self.title.set(notice.summary.clone());
        }
        self.body.set(notice.body.replace(['\n', '\r'], " "));
        // The parent owns the open and dismiss actions, including keyboard focus.
        let mut panel = ui.new_child(
            UiBuilder::new()
                .id_salt(("notice", notice.id))
                .max_rect(area),
        );
        panel.set_clip_rect(area.intersect(ui.clip_rect()));
        panel.disable();
        panel.set_opacity(ui.opacity());
        self.host.show(&mut panel, area.size());
    }
}

pub(super) struct History {
    field: Host,
    query: Signal<String>,
    ink: Signal<Colors>,
    focus: Option<egui::Id>,
    request_focus: bool,
    rows: HashMap<u32, Row>,
    selected: Option<u32>,
    last_query: String,
}

impl Default for History {
    fn default() -> Self {
        let query = Signal::new(String::new());
        let ink = Signal::new(Colors::from(
            &nodalia_theme::Mode::Light.palette_with(nodalia_theme::Accent::Nodalix),
        ));
        let colors = ink.clone();
        let background = ink.clone();
        let field = TextField::new(query.clone())
            .label("Buscar avisos")
            .hint("Buscar avisos")
            .limit(128)
            .style(TextStyle::new(13.0))
            .padding(Point::new(10.0, 3.0))
            .colors(move || {
                let c = colors.get();
                FieldColors {
                    text: c.text,
                    hint: c.secondary,
                    caret: c.accent,
                    selection: Color { a: 65, ..c.accent },
                }
            })
            .view_with(move |state| {
                frame(
                    Point::ZERO,
                    move || {
                        let c = background.get();
                        FrameStyle {
                            fill: c.fill,
                            radius: 9.0,
                            stroke: if state.focused.get() {
                                Stroke {
                                    width: 1.5,
                                    color: c.accent,
                                }
                            } else {
                                Stroke::default()
                            },
                        }
                    },
                    empty(),
                )
            });
        Self {
            field: Host::new(field),
            query,
            ink,
            focus: None,
            request_focus: false,
            rows: HashMap::new(),
            selected: None,
            last_query: String::new(),
        }
    }
}

impl History {
    pub fn searching(&self) -> bool {
        self.query.with(|s| !s.is_empty())
    }

    pub fn focus(&mut self) {
        self.request_focus = true;
    }

    pub fn focused(&self, ui: &Ui) -> bool {
        self.focus.is_some_and(|id| ui.memory(|m| m.has_focus(id)))
    }

    pub fn reset(&mut self) {
        self.query.set(String::new());
        self.selected = None;
    }

    pub fn hide(&mut self, ui: &Ui) {
        if let Some(id) = self.focus.take() {
            ui.memory_mut(|m| m.surrender_focus(id));
        }
        self.rows.clear();
        self.request_focus = false;
    }

    pub fn filter<'a>(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        palette: &Palette,
        past: &'a [Past],
    ) -> Results<'a> {
        self.ink.set(Colors::from(palette));
        let mut field = ui.new_child(UiBuilder::new().id_salt("find-notice").max_rect(area));
        field.set_clip_rect(area.intersect(ui.clip_rect()));
        let focused = self.focused(ui);
        let pressed =
            |key| focused && ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let down = pressed(Key::ArrowDown);
        let up = pressed(Key::ArrowUp);
        let preview = focused && ui.input_mut(|i| i.consume_key(Modifiers::CTRL, Key::Enter));
        let enter = pressed(Key::Enter);
        let requested = std::mem::take(&mut self.request_focus);
        if requested {
            // Host allocates the first and only widget in this child. Give it
            // focus before show so the first keystroke after Ctrl+F is kept.
            let id = field.next_auto_id();
            field.memory_mut(|m| m.request_focus(id));
        }
        let response = self.field.show(&mut field, area.size());
        self.focus = Some(response.id);

        let query = self.query.with(|s| folded(s));
        let changed = query != self.last_query;
        self.last_query = query;
        let words: Vec<_> = self.last_query.split_whitespace().collect();
        let items: Vec<_> = past
            .iter()
            .filter(|notice| {
                if words.is_empty() {
                    return true;
                }
                let haystack = folded(&format!(
                    "{} {} {}",
                    notice.app, notice.summary, notice.body
                ));
                words.iter().all(|word| haystack.contains(word))
            })
            .collect();

        let previous = self.selected;
        let current = items.iter().position(|n| Some(n.id) == previous);
        let index = if changed {
            0
        } else {
            let at = current.unwrap_or(0);
            if down {
                (at + 1).min(items.len().saturating_sub(1))
            } else if up {
                at.saturating_sub(1)
            } else {
                at
            }
        };
        self.selected = items.get(index).map(|n| n.id);
        let highlighted = self.focused(ui).then_some(self.selected).flatten();
        // A dismissal can race Enter. Don't redirect the key to a different
        // notice until the replacement has been shown.
        let disappeared = previous.is_some() && current.is_none() && !changed;
        let chosen = items.get(index).copied().filter(|_| !disappeared);
        Results {
            items,
            highlighted,
            reveal: changed
                || down
                || up
                || disappeared
                || requested
                || (focused && previous != self.selected),
            activate: chosen.filter(|n| enter && n.opens).map(|n| n.id),
            preview: chosen
                .filter(|n| preview || (enter && !n.opens))
                .map(|n| n.id),
        }
    }

    pub fn paint(&mut self, ui: &mut Ui, row: Rect, notice: &Past, now: NaiveDateTime) {
        let area = Rect::from_min_max(row.min + vec2(12.0, 8.0), row.max - vec2(34.0, 4.0));
        self.rows
            .entry(notice.id)
            .or_insert_with(|| Row::new(&self.ink))
            .show(ui, area, notice, now);
    }

    pub fn keep(&mut self, visible: &[u32]) {
        self.rows.retain(|id, _| visible.contains(id));
    }
}

pub(super) struct Results<'a> {
    pub items: Vec<&'a Past>,
    pub highlighted: Option<u32>,
    pub reveal: bool,
    pub activate: Option<u32>,
    pub preview: Option<u32>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use nodalia_theme::{Accent, Mode};

    #[test]
    fn visible_rows_idle_update_in_place_and_are_evicted_offscreen() {
        let ctx = egui::Context::default();
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 29)
            .unwrap()
            .and_hms_opt(12, 0, 0)
            .unwrap();
        let mut history = History::default();
        let mut notice = Past {
            id: 8,
            opens: true,
            app: "Correo".into(),
            summary: "Mensaje".into(),
            body: "Texto".into(),
            at: now,
        };
        let draw = |history: &mut History, notice: &Past, mode: Mode| {
            let mut output = ctx.run_ui(Default::default(), |ui| {
                history
                    .ink
                    .set(Colors::from(&mode.palette_with(Accent::Nodalix)));
                let row = Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 68.));
                history.paint(ui, row, notice, now);
            });
            output.textures_delta.clear();
            history.rows[&notice.id].host.work()
        };
        draw(&mut history, &notice, Mode::Light);
        assert_eq!(draw(&mut history, &notice, Mode::Light), Default::default());
        notice.summary = "Mensaje nuevo".into();
        let update = draw(&mut history, &notice, Mode::Light);
        assert_eq!(update.built, 0);
        assert!(update.painted > 0);
        let theme = draw(&mut history, &notice, Mode::Dark);
        assert!(theme.painted > 0);
        assert_eq!(theme.measured, 0);
        assert_eq!(draw(&mut history, &notice, Mode::Dark), Default::default());
        history.keep(&[9]);
        assert!(history.rows.is_empty());
    }
}
