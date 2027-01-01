// SPDX-License-Identifier: GPL-3.0-or-later
//! Retained NodUI level display for the media keys and quick settings.
//! The layer shell owns the glass and device artwork. The same tree stays
//! mounted across changes of device, value, colours and output scale.

use egui::{Rect, Ui, UiBuilder};
use nodalia_theme::{Palette, Rgba};
use nodui_core::{
    geometry::{Rect as Bounds, Size},
    reactive::Signal,
    scene::{Color, TextStyle},
    view::{Align, canvas, column_with, row_with, sized, styled_text},
};
use nodui_egui::Host;

#[derive(Clone, Copy, PartialEq)]
struct Bar {
    amount: f32,
    track: Color,
    fill: Color,
}

pub struct Meter {
    label: Signal<&'static str>,
    value: Signal<String>,
    ink: Signal<Color>,
    bar: Signal<Bar>,
    host: Host,
    glide: crate::motion::Glide<f32>,
    displayed: Option<(bool, u8)>,
}

impl Default for Meter {
    fn default() -> Self {
        let label = Signal::new("");
        let value = Signal::new(String::new());
        let ink = Signal::new(Color::BLACK);
        let bar = Signal::new(Bar {
            amount: 0.0,
            track: Color::TRANSPARENT,
            fill: Color::TRANSPARENT,
        });
        let style = TextStyle::new(13.0).one_line();
        let legend = row_with(
            6.0,
            Align::Center,
            [
                styled_text(label.clone(), style, ink.clone()).flex(1.0),
                styled_text(value.clone(), style, ink.clone()),
            ],
        );
        let state = bar.clone();
        let gauge = canvas("Nivel", Size::ZERO, move |p, size| {
            let b = state.get();
            let radius = size.height / 2.0;
            let rect = |width| Bounds::new(0.0, 0.0, width, size.height);
            p.fill(rect(size.width), radius, b.track);
            if b.amount > 0.0 {
                let width = size.width * b.amount;
                p.fill(rect(width), radius.min(width / 2.0), b.fill);
            }
        });
        let host = Host::new(column_with(
            4.0,
            Align::Stretch,
            [legend, sized(None, Some(7.0), gauge)],
        ));
        Self {
            label,
            value,
            ink,
            bar,
            host,
            glide: Default::default(),
            displayed: None,
        }
    }
}

fn color(ink: Rgba) -> Color {
    Color::rgba(ink.r, ink.g, ink.b, ink.a)
}

impl Meter {
    pub fn show(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        palette: &Palette,
        label: &'static str,
        level: f32,
        muted: bool,
    ) {
        let amount = if muted || !level.is_finite() {
            0.0
        } else {
            level.clamp(0.0, 1.0)
        };
        let target = (muted, crate::signs::percent(amount));
        if self.displayed != Some(target) {
            self.value.set(if muted {
                "Silenciado".to_owned()
            } else {
                format!("{} %", target.1)
            });
            self.displayed = Some(target);
        }
        // Never glide from a different device, or show an old level
        // after muting. Keep the exact numerical readout instantaneous.
        if self.label.get() != label || muted || !level.is_finite() {
            self.glide = Default::default();
        }
        self.label.set(label);
        let amount = self.glide.at(ui, amount);
        self.ink.set(color(palette.text_primary));
        self.bar.set(Bar {
            amount,
            track: Color {
                a: 43,
                ..color(palette.text_primary)
            },
            fill: color(palette.accent_default),
        });

        // Host also supports interactive panels. This one must never become
        // a tab stop or intercept a click on the microphone control.
        let mut panel = ui.new_child(UiBuilder::new().id_salt("level").max_rect(area));
        panel.set_clip_rect(ui.clip_rect().intersect(area));
        panel.disable();
        panel.set_opacity(ui.opacity());
        self.host.show(&mut panel, area.size());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Pos2, RawInput, vec2};
    use nodalia_theme::{Accent, Mode};

    fn frame(
        meter: &mut Meter,
        ctx: &Context,
        mode: Mode,
        label: &'static str,
        level: f32,
        muted: bool,
    ) {
        let palette = mode.palette_with(Accent::Nodalix);
        let mut output = ctx.run_ui(RawInput::default(), |ui| {
            let area = Rect::from_min_size(Pos2::ZERO, vec2(200.0, 28.0));
            meter.show(ui, area, &palette, label, level, muted);
        });
        output.textures_delta.clear();
    }

    #[test]
    fn one_tree_follows_the_device_theme_and_mute_without_taking_focus() {
        let mut meter = Meter::default();
        let ctx = Context::default();
        frame(&mut meter, &ctx, Mode::Light, "Volumen", 0.425, false);
        assert!(meter.host.core().dump().contains("43 %"));
        let nodes = meter.host.core().len();
        let light = meter.ink.get();
        frame(&mut meter, &ctx, Mode::Dark, "Micrófono", 0.8, true);
        let tree = meter.host.core().dump();
        assert!(
            tree.contains("Micrófono") && tree.contains("Silenciado"),
            "{tree}"
        );
        assert!(!tree.contains("43 %"));
        assert_ne!(meter.ink.get(), light);
        assert_eq!(meter.bar.get().amount, 0.0);
        assert_eq!(meter.host.core().len(), nodes);
        assert_eq!(meter.host.work().built, 0);
        assert_eq!(meter.host.core().focus(), None);
        frame(&mut meter, &ctx, Mode::Dark, "Micrófono", 0.8, true);
        let work = meter.host.work();
        assert_eq!((work.built, work.laid_out, work.painted), (0, 0, 0));
    }

    #[test]
    fn the_number_leads_the_gauge_but_changing_device_and_muting_are_immediate() {
        let mut meter = Meter::default();
        let ctx = Context::default();
        ctx.global_style_mut(|s| s.animation_time = 0.16);
        frame(&mut meter, &ctx, Mode::Dark, "Volumen", 0.2, false);
        frame(&mut meter, &ctx, Mode::Dark, "Volumen", 0.8, false);
        frame(&mut meter, &ctx, Mode::Dark, "Volumen", 0.8, false);
        assert_eq!(meter.value.get(), "80 %");
        assert!((0.2..0.8).contains(&meter.bar.get().amount));
        frame(&mut meter, &ctx, Mode::Dark, "Volumen", 0.8, true);
        assert_eq!(meter.bar.get().amount, 0.);
        frame(&mut meter, &ctx, Mode::Dark, "Brillo", 0.6, false);
        assert_eq!(meter.bar.get().amount, 0.6);
        ctx.global_style_mut(|s| s.animation_time = 0.);
        frame(&mut meter, &ctx, Mode::Dark, "Brillo", 1., false);
        assert_eq!(meter.bar.get().amount, 1.);
    }

    #[test]
    fn a_silent_device_is_distinct_from_zero_and_the_gauge_stays_inside() {
        let mut meter = Meter::default();
        let ctx = Context::default();
        for (level, expected) in [
            (0.0, "0 %"),
            (1.3, "100 %"),
            (-0.3, "0 %"),
            (f32::NAN, "0 %"),
        ] {
            frame(
                &mut meter,
                &ctx,
                Mode::Light,
                "Luz del teclado",
                level,
                false,
            );
            assert_eq!(meter.value.get(), expected);
            assert!((0.0..=1.0).contains(&meter.bar.get().amount));
        }
    }
}
