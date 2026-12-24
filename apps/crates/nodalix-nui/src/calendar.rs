//! Choosing a day: a button that says the date and opens its month.

use eframe::egui::{self, vec2, CornerRadius, Response, Role, Sense, Ui, WidgetInfo};
use nodalix_base::dates::{month_name, weekday_short};
use nodalix_base::translate;

use crate::theme::Look;
use crate::widgets;

const ES: &[(&str, &str)] = &[
    ("Previous month", "Mes anterior"),
    ("Next month", "Mes siguiente"),
];

/// A day as (year, month from 1, day from 1).
pub type Day = (i32, u8, u8);

fn length(year: i32, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ if (year % 4 == 0 && year % 100 != 0) || year % 400 == 0 => 29,
        _ => 28,
    }
}

/// 0 is Monday (Sakamoto's rule).
fn weekday(year: i32, month: u8, day: u8) -> u8 {
    const SHIFT: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let y = year - i32::from(month < 3);
    let sunday_first =
        (y + y / 4 - y / 100 + y / 400 + SHIFT[usize::from(month - 1)] + i32::from(day)) % 7;
    ((sunday_first + 6) % 7) as u8
}

fn step((year, month): (i32, u8), by: i32) -> (i32, u8) {
    let total = year * 12 + i32::from(month) - 1 + by;
    (total.div_euclid(12), total.rem_euclid(12) as u8 + 1)
}

/// The button; `text` is what it says. `true` when another day was chosen.
pub fn date_button(ui: &mut Ui, look: &Look, text: &str, day: &mut Day) -> bool {
    let button = ui.button(egui::RichText::new(text).font(look.medium(13.0)));
    let shown = button.id.with("month");
    if button.clicked() {
        ui.data_mut(|d| d.remove::<(i32, u8)>(shown));
    }
    let mut changed = false;
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(4.0)
        .show(|ui| {
            let mut month = ui
                .data(|d| d.get_temp::<(i32, u8)>(shown))
                .unwrap_or((day.0, day.1));
            changed = grid(ui, look, &mut month, day);
            ui.data_mut(|d| d.insert_temp(shown, month));
            if changed {
                ui.close();
            }
        });
    changed
}

fn grid(ui: &mut Ui, look: &Look, month: &mut (i32, u8), day: &mut Day) -> bool {
    const CELL: f32 = 32.0;
    ui.set_width(CELL * 7.0);
    ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
    ui.horizontal(|ui| {
        let back = translate("Previous month", ES);
        if widgets::icon_button(ui, look, "chevron-left", back).clicked() {
            *month = step(*month, -1);
        }
        let title = format!("{} {}", month_name(month.1), month.0);
        let room = vec2(CELL * 7.0 - 68.0, 34.0);
        ui.allocate_ui_with_layout(room, egui::Layout::top_down(egui::Align::Center), |ui| {
            ui.add_space(8.0);
            ui.label(egui::RichText::new(title).font(look.strong(13.0)));
        });
        let on = translate("Next month", ES);
        if widgets::icon_button(ui, look, "chevron-right", on).clicked() {
            *month = step(*month, 1);
        }
    });
    let (row, _) = ui.allocate_exact_size(vec2(CELL * 7.0, 20.0), Sense::hover());
    for column in 0..7u8 {
        ui.painter().text(
            row.left_center() + vec2(CELL * (f32::from(column) + 0.5), 0.0),
            egui::Align2::CENTER_CENTER,
            weekday_short(column),
            look.regular(10.5),
            look.faint(),
        );
    }
    let (year, number) = *month;
    let first = weekday(year, number, 1);
    let days = length(year, number);
    let rows = (first + days).div_ceil(7);
    let (area, _) =
        ui.allocate_exact_size(vec2(CELL * 7.0, CELL * f32::from(rows)), Sense::hover());
    let mut changed = false;
    for date in 1..=days {
        let place = first + date - 1;
        let rect = egui::Rect::from_min_size(
            area.min + vec2(f32::from(place % 7), f32::from(place / 7)) * CELL,
            vec2(CELL, CELL),
        );
        let response: Response = ui.interact(rect, ui.scope_id().with(date), Sense::click());
        let chosen = *day == (year, number, date);
        let label = format!("{date} {}", month_name(number));
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &label));
        let fill = if chosen {
            look.color(look.palette.accent_default)
        } else if response.hovered() || response.has_focus() {
            look.color(look.palette.control_bg_hover)
        } else {
            egui::Color32::TRANSPARENT
        };
        ui.painter()
            .rect_filled(rect.shrink(1.0), CornerRadius::same(8), fill);
        let ink = if chosen {
            look.color(look.palette.text_on_accent)
        } else {
            look.ink()
        };
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            date,
            look.regular(12.5),
            ink,
        );
        if response.clicked() {
            *day = (year, number, date);
            changed = true;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_start_on_their_weekday_and_have_their_days() {
        // 2026-12-21 is a Monday, 2027-01-01 a Friday, 2028 is a leap year.
        assert_eq!(weekday(2026, 12, 21), 0);
        assert_eq!(weekday(2027, 1, 1), 4);
        assert_eq!(length(2028, 2), 29);
        assert_eq!(length(2027, 2), 28);
        assert_eq!(step((2027, 1), -1), (2026, 12));
        assert_eq!(step((2027, 12), 1), (2028, 1));
    }
}
