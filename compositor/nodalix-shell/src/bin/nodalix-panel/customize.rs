// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard input belongs to this transient overlay, never the desktop or lock.
use egui::{Color32, Rect, RichText, Ui, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{
    host::{self, App, Surface},
    spaces::{Book, PRESETS},
    theme,
    toolkit::{
        reexports::client::protocol::wl_seat,
        shell::wlr_layer::{Anchor, KeyboardInteractivity, Layer},
    },
};

struct Editor {
    workspace: usize,
    before: Book,
    draft: Book,
    selected: usize,
    name: String,
    template: usize,
    lock: bool,
    confirm: bool,
    error: &'static str,
}

impl Editor {
    fn new(workspace: usize, book: Book) -> Self {
        let id = book.assigned(workspace).id;
        let selected = book
            .modes
            .iter()
            .position(|m| m.id == id)
            .unwrap_or_default();
        Self {
            workspace,
            before: book.clone(),
            draft: book,
            selected,
            name: String::new(),
            template: 1,
            lock: false,
            confirm: false,
            error: "",
        }
    }

    fn modes(&mut self, ui: &mut Ui, muted: Color32) {
        ui.label(RichText::new(format!("Modo del escritorio {}", self.workspace + 1)).color(muted));
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            for (i, mode) in self.draft.modes.iter().enumerate() {
                if ui
                    .selectable_label(i == self.selected, &mode.name)
                    .clicked()
                {
                    self.selected = i;
                    self.confirm = false;
                    self.error = "";
                }
            }
        });
        ui.add_space(12.);
        let mode = &mut self.draft.modes[self.selected];
        ui.checkbox(&mut mode.private_dock, "Dock propio para este modo");
        ui.label(
            RichText::new(
                "Fija y ordena las apps en el dock. Al volver al compartido se conserva tu lista.",
            )
            .size(12.)
            .color(muted),
        );
        if self.selected >= 3 {
            ui.add_space(6.);
            let id = mode.id;
            let caption = if self.confirm {
                "Confirmar eliminación"
            } else {
                "Eliminar modo"
            };
            if ui.button(caption).clicked() {
                if self.confirm {
                    self.draft.remove(id);
                    self.selected = 0;
                }
                self.confirm = !self.confirm;
            }
        }
        ui.add_space(14.);
        ui.separator();
        ui.add_space(10.);
        ui.label(RichText::new("Crear un modo").size(16.).strong());
        ui.horizontal_wrapped(|ui| {
            ui.label("Partir de");
            for (i, name) in PRESETS.iter().enumerate() {
                ui.selectable_value(&mut self.template, i, *name);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let add = ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Estudio, Música…")
                    .char_limit(24)
                    .desired_width(200.),
            );
            if ui.button("Crear").clicked()
                || (add.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                if self.draft.create(&self.name, self.template).is_some() {
                    self.selected = self.draft.modes.len() - 1;
                    self.name.clear();
                    self.confirm = false;
                    self.error = "";
                } else {
                    self.error = "Elige un nombre distinto y no vacío. Máximo 32 modos.";
                }
            }
        });
        ui.add_space(8.);
        ui.label(
            RichText::new(
                "Usa el editor de widgets para elegir las tarjetas, su tamaño y su posición.",
            )
            .size(12.)
            .color(muted),
        );
    }

    fn lock(&mut self, ui: &mut Ui, palette: &Palette) {
        let l = &mut self.draft.lock;
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 102.), egui::Sense::hover());
        ui.painter().add(theme::material(
            ui.ctx(),
            r,
            18,
            palette.surface_sunken,
            theme::Finish::Widget,
            1.,
        ));
        let now = chrono::Local::now();
        let ink = color(palette.text_primary);
        ui.painter().text(
            r.center() - vec2(0., 13.),
            egui::Align2::CENTER_CENTER,
            now.format("%H:%M"),
            egui::FontId::proportional(if l.compact { 26. } else { 42. }),
            ink,
        );
        let mut labels = Vec::new();
        if l.weather {
            labels.push("Tiempo")
        }
        if l.battery {
            labels.push("Batería")
        }
        if l.utc {
            labels.push("UTC")
        }
        ui.painter().text(
            r.center() + vec2(0., 26.),
            egui::Align2::CENTER_CENTER,
            labels.join("  ·  "),
            egui::FontId::proportional(13.),
            ink,
        );
        ui.add_space(8.);
        ui.checkbox(&mut l.compact, "Reloj compacto");
        ui.checkbox(&mut l.hide_name, "Ocultar mi nombre y mi inicial");
        ui.checkbox(&mut l.weather, "Tiempo de la ciudad elegida en Tiempo");
        ui.checkbox(&mut l.battery, "Carga de la batería");
        ui.checkbox(&mut l.utc, "Segundo reloj en UTC");
        ui.add_space(8.);
        ui.add(
            egui::TextEdit::singleline(&mut l.message)
                .char_limit(64)
                .hint_text("Mensaje opcional en el bloqueo")
                .desired_width(f32::INFINITY),
        );
        ui.label(
            RichText::new("Estos datos se verán sin desbloquear el equipo.")
                .size(12.)
                .color(color(palette.text_secondary)),
        );
    }

    fn draw(&mut self, ui: &mut Ui, palette: &Palette) -> bool {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            return false;
        }
        let area = ui.max_rect();
        let size = (area.size() - vec2(24., 24.))
            .min(vec2(478., 548.))
            .max(vec2(1., 1.));
        let card = Rect::from_center_size(area.center(), size);
        let painter = ui.painter();
        painter.rect_filled(area, 0., Color32::from_black_alpha(65));
        painter.add(theme::card(ui.ctx(), card, palette));
        let mut open = true;
        ui.scope_builder(egui::UiBuilder::new().max_rect(card.shrink(22.)), |ui| {
            ui.set_width((card.width() - 44.).max(1.));
            ui.spacing_mut().item_spacing = vec2(7., 7.);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(
                    &mut self.lock,
                    false,
                    RichText::new("Escritorios").size(17.),
                );
                ui.selectable_value(&mut self.lock, true, RichText::new("Bloqueo").size(17.));
            });
            ui.add_space(8.);
            let height = (ui.available_height() - 77.).max(40.);
            egui::ScrollArea::vertical()
                .id_salt(("editor", self.lock))
                .max_height(height)
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    if self.lock {
                        self.lock(ui, palette)
                    } else {
                        self.modes(ui, color(palette.text_secondary))
                    }
                });
            if !self.error.is_empty() {
                ui.label(
                    RichText::new(self.error)
                        .size(12.)
                        .color(color(palette.accent_text)),
                );
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Guardar").clicked() {
                    self.draft
                        .assignments
                        .insert(self.workspace, self.draft.modes[self.selected].id);
                    if !Book::load().is_ok_and(|book| book == self.before) {
                        self.error = "La configuración cambió. Vuelve a abrir el editor.";
                    } else if crate::desktop::save("spaces.json", &self.draft.encode()).is_err() {
                        self.error = "No se ha podido guardar la configuración.";
                    } else {
                        open = false
                    }
                }
                if ui.button("Cancelar").clicked() {
                    open = false
                }
            });
        });
        open
    }
}

impl App for Editor {
    fn ui(&mut self, ui: &mut Ui, palette: &Palette, _: Option<&wl_seat::WlSeat>) -> bool {
        self.draw(ui, palette)
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let workspace = std::env::args()
        .nth(2)
        .and_then(|v| v.parse().ok())
        .unwrap_or_default();
    let editor = Editor::new(workspace, Book::load()?);
    host::run(
        Surface {
            namespace: "spaces",
            layer: Layer::Overlay,
            anchor: Anchor::LEFT | Anchor::RIGHT | Anchor::TOP | Anchor::BOTTOM,
            width: 0,
            height: 0,
            margin_bottom: 0,
            exclusive_zone: 0,
            keyboard: KeyboardInteractivity::Exclusive,
        },
        |_, _| editor,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn editor_draws_both_tabs_on_a_small_display_without_committing() {
        let ctx = egui::Context::default();
        let palette = theme::install(&ctx, nodalia_theme::Mode::Dark, None);
        let mut editor = Editor::new(0, Book::default());
        for lock in [false, true] {
            editor.lock = lock;
            let mut frame = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(410., 420.))),
                    ..Default::default()
                },
                |ui| {
                    assert!(editor.draw(ui, &palette));
                },
            );
            // No renderer is attached to this in-memory context.
            frame.textures_delta.clear();
            assert!(!frame.shapes.is_empty());
        }
        assert_eq!(editor.before, editor.draft);
    }
}
