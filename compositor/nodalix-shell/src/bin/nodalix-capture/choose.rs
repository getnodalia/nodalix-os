// SPDX-License-Identifier: GPL-3.0-or-later
//! What to share: a screen or a window. `xdg-desktop-portal-wlr` runs this with the choices,
//! one a line, and shares the line that is answered.

use std::{cell::RefCell, rc::Rc};

use egui::{Align2, FontId, Rect, Sense, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{
    host::{self, App, Surface},
    toolkit::{
        reexports::client::protocol::wl_seat,
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

const WIDTH: u32 = 460;
const ROW: f32 = 40.0;
const HEAD: f32 = 52.0;
const EDGE: f32 = 8.0;
/// More than these are reached by scrolling.
const ROWS: usize = 8;

/// One thing that can be shared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Choice {
    /// The line as it came, which is what is answered.
    pub line: String,
    pub screen: bool,
    pub name: String,
}

/// Reads a line such as `Monitor: eDP-1 Built-in screen` or `Window: Title (name)`.
pub fn choice(line: &str) -> Option<Choice> {
    let (kind, rest) = line.split_once(": ")?;
    let screen = match kind {
        "Monitor" => true,
        "Window" => false,
        _ => return None,
    };
    let name = if screen {
        rest.split_whitespace().next().unwrap_or_default()
    } else {
        // The window's own name of the list comes last, between brackets.
        rest.rsplit_once(" (").map_or(rest, |(title, _)| title)
    };
    Some(Choice {
        line: line.to_owned(),
        screen,
        name: name.to_owned(),
    })
}

struct Chooser {
    spanish: bool,
    choices: Vec<Choice>,
    marked: usize,
    chosen: Rc<RefCell<Option<String>>>,
}

impl App for Chooser {
    fn ui(&mut self, ui: &mut egui::Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        let whole = ui.max_rect();
        ui.painter().rect(
            whole,
            14.0,
            color(palette.surface_panel),
            egui::Stroke::new(1.0, color(palette.border_default)),
            egui::StrokeKind::Inside,
        );
        let title = if self.spanish { "Compartir" } else { "Share" };
        ui.painter().text(
            pos2(whole.left() + 20.0, whole.top() + HEAD / 2.0),
            Align2::LEFT_CENTER,
            title,
            FontId::proportional(16.0),
            color(palette.text_primary),
        );
        let (up, down, take, leave) = ui.input(|input| {
            (
                input.key_pressed(egui::Key::ArrowUp),
                input.key_pressed(egui::Key::ArrowDown),
                input.key_pressed(egui::Key::Enter),
                input.key_pressed(egui::Key::Escape),
            )
        });
        if leave {
            return false;
        }
        let last = self.choices.len().saturating_sub(1);
        if up {
            self.marked = self.marked.saturating_sub(1);
        }
        if down {
            self.marked = (self.marked + 1).min(last);
        }
        let mut picked = take.then_some(self.marked);
        let list = Rect::from_min_max(
            pos2(whole.left() + EDGE, whole.top() + HEAD),
            whole.max - vec2(EDGE, EDGE),
        );
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(list));
        egui::ScrollArea::vertical().show(&mut inner, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (index, choice) in self.choices.iter().enumerate() {
                let (row, response) =
                    ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
                if response.hovered() && ui.input(|i| i.pointer.delta().length_sq() > 0.0) {
                    self.marked = index;
                }
                if response.clicked() {
                    picked = Some(index);
                }
                if index == self.marked {
                    ui.painter()
                        .rect_filled(row, 8.0, color(palette.control_bg_hover));
                    if up || down {
                        response.scroll_to_me(None);
                    }
                }
                let kind = match (choice.screen, self.spanish) {
                    (true, true) => "Pantalla",
                    (true, false) => "Screen",
                    (false, true) => "Ventana",
                    (false, false) => "Window",
                };
                ui.painter().text(
                    pos2(row.left() + 12.0, row.center().y),
                    Align2::LEFT_CENTER,
                    kind,
                    FontId::proportional(12.0),
                    color(palette.text_secondary),
                );
                ui.painter().with_clip_rect(row).text(
                    pos2(row.left() + 84.0, row.center().y),
                    Align2::LEFT_CENTER,
                    &choice.name,
                    FontId::proportional(14.0),
                    color(palette.text_primary),
                );
            }
        });
        if let Some(choice) = picked.and_then(|index| self.choices.get(index)) {
            *self.chosen.borrow_mut() = Some(choice.line.clone());
            return false;
        }
        true
    }
}

/// Asks which of the lines to share and returns it, or nothing if the person leaves.
pub fn ask(spanish: bool, lines: &str) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let choices: Vec<Choice> = lines.lines().filter_map(choice).collect();
    if choices.is_empty() {
        return Ok(None);
    }
    let rows = choices.len().min(ROWS) as f32;
    let chosen = Rc::new(RefCell::new(None));
    let keep = Rc::clone(&chosen);
    let surface = Surface {
        namespace: "capture",
        layer: Layer::Overlay,
        anchor: Anchor::empty(),
        width: WIDTH,
        height: (HEAD + rows * ROW + EDGE) as u32,
        margin_bottom: 0,
        exclusive_zone: 0,
        keyboard: KeyboardInteractivity::Exclusive,
    };
    host::run(surface, move |_, _| Chooser {
        spanish,
        choices,
        marked: 0,
        chosen: keep,
    })?;
    let line = chosen.borrow_mut().take();
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_portals_lines_are_read() {
        let screen = choice("Monitor: eDP-1 Built-in screen").expect("a screen");
        assert!(screen.screen);
        assert_eq!(screen.name, "eDP-1");
        let window = choice("Window: Notes (draft) (8f3a)").expect("a window");
        assert!(!window.screen);
        assert_eq!(window.name, "Notes (draft)");
        assert_eq!(window.line, "Window: Notes (draft) (8f3a)");
        assert_eq!(choice("something else"), None);
    }
}
