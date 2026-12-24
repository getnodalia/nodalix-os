// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar looks like: the open windows on the left, the date and time in the middle.

use std::sync::Arc;

use egui::{
    Align2, Color32, FontData, FontDefinitions, FontFamily, FontId, Rect, Sense, Stroke, Ui, pos2,
    vec2,
};
use nodalia_theme::{
    Accent, Density, Mode, Palette,
    for_egui::{self, Appearance, color},
};

/// The height of the bar, in logical pixels.
pub const HEIGHT: u32 = 32;

const WINDOW_WIDTH: f32 = 180.0;
const GAP: f32 = 4.0;

/// One open window, as the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub name: String,
    pub active: bool,
}

/// Sets the Nodalia look and the system font on a new context.
pub fn install(ctx: &egui::Context, mode: Mode, font: Option<Vec<u8>>) -> Palette {
    if let Some(font) = font {
        let mut fonts = FontDefinitions::default();
        fonts
            .font_data
            .insert("sans".into(), Arc::new(FontData::from_owned(font)));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "sans".into());
        ctx.set_fonts(fonts);
    }
    for_egui::apply(
        ctx,
        &Appearance {
            mode,
            accent: Accent::Nodalix,
            density: Density::REGULAR,
            reduced_motion: false,
        },
    );
    mode.palette_with(Accent::Nodalix)
}

/// How wide each window's button is when `count` of them share `room`.
fn button_width(room: f32, count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let count = count as f32;
    ((room - GAP * (count - 1.0)) / count).clamp(0.0, WINDOW_WIDTH)
}

/// Draws the bar and returns the window the person clicked, if any.
pub fn draw(ui: &mut Ui, palette: &Palette, windows: &[Entry], time: &str) -> Option<u32> {
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    painter.rect_filled(whole, 0.0, color(palette.surface_panel));
    painter.hline(
        whole.x_range(),
        whole.bottom() - 0.5,
        Stroke::new(1.0, color(palette.border_subtle)),
    );

    let font = FontId::proportional(13.0);
    let clock = painter.layout_no_wrap(time.to_owned(), font.clone(), color(palette.text_primary));
    let clock_left = whole.center().x - clock.size().x / 2.0;
    painter.galley(
        pos2(clock_left, whole.center().y - clock.size().y / 2.0),
        clock,
        color(palette.text_primary),
    );

    let room = clock_left - whole.left() - 24.0;
    let width = button_width(room, windows.len());
    let mut clicked = None;
    let mut left = whole.left() + 8.0;
    for window in windows {
        let area = Rect::from_min_size(pos2(left, whole.top() + 4.0), vec2(width, 24.0));
        left += width + GAP;
        let response = ui.interact(area, ui.scope_id().with(window.id), Sense::click());
        let fill = if window.active {
            color(palette.control_bg_pressed)
        } else if response.hovered() {
            color(palette.control_bg_hover)
        } else {
            Color32::TRANSPARENT
        };
        painter.rect_filled(area, 6.0, fill);
        let ink = if window.active {
            color(palette.text_primary)
        } else {
            color(palette.text_secondary)
        };
        painter.with_clip_rect(area.shrink2(vec2(8.0, 0.0))).text(
            pos2(area.left() + 8.0, area.center().y),
            Align2::LEFT_CENTER,
            &window.name,
            font.clone(),
            ink,
        );
        if response.clicked() {
            clicked = Some(window.id);
        }
    }
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};

    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Option<u32> {
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let windows = [
            Entry {
                id: 7,
                name: "Archivador".into(),
                active: true,
            },
            Entry {
                id: 9,
                name: "Terminal".into(),
                active: false,
            },
        ];
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32))),
            events,
            ..RawInput::default()
        };
        let mut clicked = None;
        let mut frame = ctx.run_ui(input, |ui| {
            clicked = draw(ui, &palette, &windows, "jue 24 dic  07:05");
        });
        // Nothing uploads the textures here.
        frame.textures_delta.clear();
        clicked
    }

    #[test]
    fn a_click_picks_the_window_under_the_pointer() {
        let ctx = egui::Context::default();
        install(&ctx, Mode::Dark, None);
        // The second button starts after the first one and its gap.
        let at = pos2(8.0 + WINDOW_WIDTH + GAP + 20.0, 16.0);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(at)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        assert_eq!(frame(&ctx, vec![button(false)]), Some(9));
    }

    #[test]
    fn many_windows_share_the_room_left_of_the_clock() {
        assert_eq!(button_width(1000.0, 0), 0.0);
        assert_eq!(button_width(1000.0, 2), WINDOW_WIDTH);
        let narrow = button_width(400.0, 8);
        assert!(narrow > 0.0 && narrow * 8.0 + GAP * 7.0 <= 400.0);
    }
}
