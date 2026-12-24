//! The small month in the sidebar, to jump to a day.

use calendario_core::month_grid;
use nodalix_base::dates::{long_date, month_name, weekday_short};
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{self, pos2, vec2, Align2, CornerRadius, Rect, Role, Sense, Ui, WidgetInfo};
use nodalix_nui::widgets;
use nodalix_pim::date::Date;

use crate::i18n::tr;
use crate::month::capitalised;

/// The height of the whole small month for a width.
pub fn height(width: f32) -> f32 {
    34.0 + 18.0 + 6.0 * (width / 7.0).min(30.0)
}

/// `chosen` is the day the window is on. Returns the day to go to: the one clicked, or the same
/// day a month away from the arrows.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    chosen: Date,
    today: Date,
    first_weekday: u8,
) -> Option<Date> {
    let mut picked = None;
    let each = area.width() / 7.0;
    let tall = each.min(30.0);
    ui.painter().text(
        pos2(area.left() + 6.0, area.top() + 17.0),
        Align2::LEFT_CENTER,
        format!("{} {}", capitalised(&month_name(chosen.month)), chosen.year),
        look.strong(13.0),
        look.ink(),
    );
    let mut arrows = ui.new_child(
        ui::UiBuilder::new()
            .id_salt("mini-arrows")
            .max_rect(Rect::from_min_size(area.min, vec2(area.width(), 34.0)))
            .layout(ui::Layout::right_to_left(ui::Align::Center)),
    );
    arrows.spacing_mut().item_spacing.x = 0.0;
    if widgets::icon_button(&mut arrows, look, "chevron-right", tr("Next month")).clicked() {
        picked = Some(chosen.plus_months(1));
    }
    if widgets::icon_button(&mut arrows, look, "chevron-left", tr("Previous month")).clicked() {
        picked = Some(chosen.plus_months(-1));
    }
    for n in 0..7u8 {
        let name: String = weekday_short((first_weekday + n) % 7)
            .chars()
            .take(2)
            .collect();
        ui.painter().text(
            pos2(area.left() + each * (f32::from(n) + 0.5), area.top() + 43.0),
            Align2::CENTER_CENTER,
            name,
            look.regular(10.5),
            look.faint(),
        );
    }
    for (index, day) in month_grid(chosen, first_weekday).into_iter().enumerate() {
        let cell = Rect::from_min_size(
            pos2(
                area.left() + each * (index % 7) as f32,
                area.top() + 52.0 + tall * (index / 7) as f32,
            ),
            vec2(each, tall),
        );
        let response = ui.interact(cell, ui.scope_id().with(("mini", index)), Sense::click());
        let label = long_date(day.month, day.day, day.weekday());
        let on = day == chosen;
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, on, &label));
        let dot = Rect::from_center_size(cell.center(), vec2(tall - 2.0, tall - 2.0));
        let round = CornerRadius::same(((tall - 2.0) / 2.0) as u8);
        let accent = look.color(look.palette.accent_default);
        let mut ink = if day.month == chosen.month {
            look.ink()
        } else {
            look.faint()
        };
        if day == today {
            ui.painter().rect_filled(dot, round, accent);
            ink = look.color(look.palette.text_on_accent);
        } else if on {
            ui.painter()
                .rect_filled(dot, round, accent.gamma_multiply(0.22));
        } else if response.hovered() {
            ui.painter()
                .rect_filled(dot, round, look.color(look.palette.control_bg_hover));
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(dot, round, focus_ring(look), ui::StrokeKind::Inside);
        }
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            day.day,
            look.regular(11.5),
            ink,
        );
        if response.clicked() {
            picked = Some(day);
        }
    }
    picked
}
