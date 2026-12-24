// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar looks like: the open windows on the left, the date and time in the middle.

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};

/// The height of the bar, in logical pixels.
pub const HEIGHT: u32 = 32;

const WINDOW_WIDTH: f32 = 180.0;
const GAP: f32 = 4.0;
const MARK: f32 = 8.0;
const MARK_GAP: f32 = 8.0;
const ACTIVE_MARK: f32 = 24.0;
const APPS_WIDTH: f32 = 100.0;
const STATUS_WIDTH: f32 = 96.0;

/// One open window, as the bar shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub id: u32,
    pub name: String,
    pub active: bool,
}

/// What the person clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The button of the application view.
    Apps,
    Window(u32),
    Workspace(usize),
    /// The sound, the battery and the rest, at the right end.
    Quick,
    /// The date and time.
    Clock,
}

/// The button that opens the application view, at the start of the bar.
fn apps_button(ui: &Ui, palette: &Palette, font: FontId) -> bool {
    let whole = ui.max_rect();
    let area = Rect::from_min_size(
        pos2(whole.left() + 8.0, whole.top() + 4.0),
        vec2(APPS_WIDTH, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("apps"), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(area, 6.0, color(palette.control_bg_hover));
    }
    ui.painter().text(
        area.center(),
        Align2::CENTER_CENTER,
        "Aplicaciones",
        font,
        color(palette.text_primary),
    );
    response.clicked()
}

/// The marks of the workspaces: a dot each, longer for the one on screen. Returns where they
/// end and the one clicked.
fn marks(ui: &Ui, palette: &Palette, left: f32, active: &[bool]) -> (f32, Option<usize>) {
    let whole = ui.max_rect();
    let mut left = left;
    let mut clicked = None;
    for (position, &on) in active.iter().enumerate() {
        let width = if on { ACTIVE_MARK } else { MARK };
        // The whole height answers, so a small dot is not hard to hit.
        let area = Rect::from_min_size(
            pos2(left, whole.top()),
            vec2(width + MARK_GAP, whole.height()),
        );
        let response = ui.interact(
            area,
            ui.scope_id().with(("workspace", position)),
            Sense::click(),
        );
        let ink = if on {
            palette.text_primary
        } else if response.hovered() {
            palette.text_secondary
        } else {
            palette.text_tertiary
        };
        let mark = Rect::from_center_size(area.center(), vec2(width, MARK));
        ui.painter().rect_filled(mark, MARK / 2.0, color(ink));
        if response.clicked() {
            clicked = Some(position);
        }
        left += width + MARK_GAP;
    }
    (left, clicked)
}

/// How wide each window's button is when `count` of them share `room`.
fn button_width(room: f32, count: usize) -> f32 {
    if count == 0 {
        return 0.0;
    }
    let count = count as f32;
    ((room - GAP * (count - 1.0)) / count).clamp(0.0, WINDOW_WIDTH)
}

/// Draws the bar and returns what the person clicked, if anything.
pub fn draw(
    ui: &mut Ui,
    palette: &Palette,
    workspaces: &[bool],
    windows: &[Entry],
    time: &str,
    battery: Option<(u8, bool)>,
) -> Option<Click> {
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    // Lets the blurred wallpaper through, which the engine draws behind the bar.
    painter.rect_filled(
        whole,
        0.0,
        color(palette.surface_panel).gamma_multiply(0.78),
    );
    painter.hline(
        whole.x_range(),
        whole.bottom() - 0.5,
        Stroke::new(1.0, color(palette.border_subtle)),
    );

    let font = FontId::proportional(13.0);
    let clock = painter.layout_no_wrap(time.to_owned(), font.clone(), color(palette.text_primary));
    let clock_left = whole.center().x - clock.size().x / 2.0;
    let date = Rect::from_center_size(whole.center(), vec2(clock.size().x + 24.0, 24.0));
    let date_pressed = ui.interact(date, ui.scope_id().with("clock"), Sense::click());
    if date_pressed.hovered() {
        painter.rect_filled(date, 6.0, color(palette.control_bg_hover));
    }
    painter.galley(
        pos2(clock_left, whole.center().y - clock.size().y / 2.0),
        clock,
        color(palette.text_primary),
    );

    let apps = apps_button(ui, palette, font.clone());
    let after = whole.left() + 8.0 + APPS_WIDTH + 12.0;
    let (mut left, workspace) = marks(ui, palette, after, workspaces);
    if !workspaces.is_empty() {
        left += 12.0;
    }
    let width = button_width(clock_left - left - 16.0, windows.len());
    let mut clicked = workspace.map(Click::Workspace);
    if apps {
        clicked = Some(Click::Apps);
    }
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
            clicked = Some(Click::Window(window.id));
        }
    }
    if date_pressed.clicked() {
        clicked = Some(Click::Clock);
    }
    if status(ui, palette, battery) {
        clicked = Some(Click::Quick);
    }
    clicked
}

/// The button of quick settings: the sound's sign and, on a laptop, the battery.
fn status(ui: &Ui, palette: &Palette, battery: Option<(u8, bool)>) -> bool {
    let whole = ui.max_rect();
    let width = if battery.is_some() {
        STATUS_WIDTH
    } else {
        40.0
    };
    let area = Rect::from_min_size(
        pos2(whole.right() - 8.0 - width, whole.top() + 4.0),
        vec2(width, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("status"), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(area, 6.0, color(palette.control_bg_hover));
    }
    let ink = color(palette.text_primary);
    let centre = pos2(area.left() + 20.0, area.center().y);
    let at = |x: f32, y: f32| centre + vec2(x, y);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            at(-7.0, -2.5),
            at(-3.5, -2.5),
            at(0.5, -6.0),
            at(0.5, 6.0),
            at(-3.5, 2.5),
            at(-7.0, 2.5),
        ],
        ink,
        Stroke::NONE,
    ));
    let line = Stroke::new(1.5, ink);
    ui.painter()
        .line_segment([at(3.5, -2.5), at(3.5, 2.5)], line);
    ui.painter()
        .line_segment([at(6.5, -5.0), at(6.5, 5.0)], line);
    if let Some((percent, charging)) = battery {
        let says = format!("{}{percent} %", if charging { "+ " } else { "" });
        ui.painter().text(
            pos2(area.right() - 8.0, area.center().y),
            Align2::RIGHT_CENTER,
            says,
            FontId::proportional(13.0),
            ink,
        );
    }
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};
    use nodalix_shell::theme::install;

    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Option<Click> {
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
            clicked = draw(
                ui,
                &palette,
                &[true, false],
                &windows,
                "jue 24 dic  07:05",
                Some((80, false)),
            );
        });
        // Nothing uploads the textures here.
        frame.textures_delta.clear();
        clicked
    }

    fn click(at: Pos2) -> Option<Click> {
        let ctx = egui::Context::default();
        install(&ctx, Mode::Dark, None);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(at)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        frame(&ctx, vec![button(false)])
    }

    /// Where the windows start, after two workspace marks.
    const FIRST_MARK: f32 = 8.0 + APPS_WIDTH + 12.0;
    const FIRST_WINDOW: f32 = FIRST_MARK + ACTIVE_MARK + MARK_GAP + MARK + MARK_GAP + 12.0;

    #[test]
    fn a_click_on_the_status_opens_quick_settings() {
        assert_eq!(click(pos2(1280.0 - 30.0, 16.0)), Some(Click::Quick));
    }

    #[test]
    fn a_click_picks_the_window_under_the_pointer() {
        // The second button starts after the first one and its gap.
        let at = pos2(FIRST_WINDOW + WINDOW_WIDTH + GAP + 20.0, 16.0);
        assert_eq!(click(at), Some(Click::Window(9)));
    }

    #[test]
    fn a_click_on_a_mark_picks_its_workspace() {
        // The second mark, clicked above its dot: the whole height of the bar answers.
        let at = pos2(FIRST_MARK + ACTIVE_MARK + MARK_GAP + 4.0, 4.0);
        assert_eq!(click(at), Some(Click::Workspace(1)));
    }

    #[test]
    fn the_first_button_opens_the_applications() {
        assert_eq!(click(pos2(30.0, 16.0)), Some(Click::Apps));
    }

    #[test]
    fn many_windows_share_the_room_left_of_the_clock() {
        assert_eq!(button_width(1000.0, 0), 0.0);
        assert_eq!(button_width(1000.0, 2), WINDOW_WIDTH);
        let narrow = button_width(400.0, 8);
        assert!(narrow > 0.0 && narrow * 8.0 + GAP * 7.0 <= 400.0);
    }
}
