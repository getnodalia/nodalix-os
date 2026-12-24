//! The day and week views: a column per day, hours down the side.

use calendario_core::{places, OnDay, SHORTEST};
use nodalix_base::dates::{long_date, weekday_short};
use nodalix_base::format_time;
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, CornerRadius, Rect, Role, Sense, Stroke, Ui, UiBuilder, WidgetInfo,
};
use nodalix_pim::date::Date;
use nodalix_pim::event::Occurrence;

use crate::month::{capitalised, chip, line_of, title_of, Ask, Shown};

/// The height of an hour.
pub const HOUR: f32 = 48.0;
/// The width of the hour labels.
const SIDE: f32 = 52.0;
/// Dragged events land on quarters of an hour.
const STEP: f32 = 15.0;

fn y_of(minute: u16) -> f32 {
    f32::from(minute) * HOUR / 60.0
}

/// How far a drag moves an event, in minutes: whole columns and quarters of an hour.
fn carried(delta: ui::Vec2, column: f32) -> i64 {
    let days = (delta.x / column).round() as i64;
    let minutes = (delta.y / HOUR * 60.0 / STEP).round() as i64 * STEP as i64;
    days * 1440 + minutes
}

/// The time and the place, under the title.
fn details_of(occurrence: &Occurrence, start_minute: u16) -> String {
    let time = format_time(start_minute);
    if occurrence.location.is_empty() {
        time
    } else {
        format!("{time} · {}", occurrence.location)
    }
}

/// How far a dragged widget has been carried, and whether it was just let go.
fn carry(ui: &Ui, response: &ui::Response) -> Option<(ui::Vec2, bool)> {
    let id = response.id.with("carried from");
    if response.dragged() {
        let origin = ui.input(|i| i.pointer.press_origin())?;
        ui.data_mut(|d| d.insert_temp(id, origin));
    } else if !response.drag_stopped() {
        return None;
    }
    let origin = ui.data(|d| d.get_temp::<ui::Pos2>(id))?;
    let pointer = response.interact_pointer_pos()?;
    Some((pointer - origin, response.drag_stopped()))
}

/// `scroll` is where to put the hours, the first time they are shown; `minute` is now.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    days: &[Date],
    shown: &Shown,
    scroll: Option<f32>,
    minute: u16,
) -> Option<Ask> {
    let mut ask = None;
    let column = (area.width() - SIDE) / days.len().max(1) as f32;
    let left = |n: usize| area.left() + SIDE + column * n as f32;
    let line = Stroke::new(1.0, look.color(look.palette.border_subtle));

    // The days' names, which open the day.
    for (n, &day) in days.iter().enumerate() {
        let rect = Rect::from_min_size(pos2(left(n), area.top()), vec2(column, 30.0));
        let response = ui.interact(rect, ui.scope_id().with(("heading", n)), Sense::click());
        let label = long_date(day.month, day.day, day.weekday());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
        let name = capitalised(&weekday_short(day.weekday()));
        let name = line_of(ui, &name, look.medium(12.0), look.quiet(), column);
        let wide = name.size().x + 28.0;
        let x = rect.center().x - wide / 2.0;
        ui.painter().galley(
            pos2(x, rect.center().y - name.size().y / 2.0),
            name,
            look.quiet(),
        );
        let at = pos2(x + wide - 11.0, rect.center().y);
        let mut ink = look.ink();
        if day == shown.today {
            ui.painter()
                .circle_filled(at, 11.0, look.color(look.palette.accent_default));
            ink = look.color(look.palette.text_on_accent);
        }
        ui.painter()
            .text(at, Align2::CENTER_CENTER, day.day, look.medium(12.5), ink);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(8),
                focus_ring(look),
                ui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            ask = Some(Ask::ShowDay(day));
        }
    }

    // What lasts all day, across the top.
    let row = look.size(18.0);
    let mut deepest = 0;
    for (n, &day) in days.iter().enumerate() {
        let banners = shown
            .occurrences
            .iter()
            .filter(|o| o.is_banner() && o.touches(day));
        for (at, occurrence) in banners.enumerate() {
            let rect = Rect::from_min_size(
                pos2(left(n) + 2.0, area.top() + 32.0 + (row + 2.0) * at as f32),
                vec2(column - 4.0, row),
            );
            let id = ui.scope_id().with(("banner", n, at));
            if chip(ui, look, rect, id, occurrence, shown.color(occurrence)).clicked() {
                ask = Some(Ask::Open(Box::new(occurrence.clone())));
            }
            deepest = deepest.max(at + 1);
        }
    }

    let top = area.top() + 34.0 + (row + 2.0) * deepest as f32;
    let hours = Rect::from_min_max(pos2(area.left(), top), area.max);
    ui.painter().hline(area.x_range(), top, line);
    let mut child = ui.new_child(UiBuilder::new().id_salt("hours").max_rect(hours));
    let mut scroller = ui::ScrollArea::vertical().auto_shrink(false);
    if let Some(offset) = scroll {
        scroller = scroller.vertical_scroll_offset(offset);
    }
    scroller.show(&mut child, |ui| {
        let (body, _) = ui.allocate_exact_size(vec2(area.width(), 24.0 * HOUR), Sense::hover());
        for hour in 0..24u16 {
            let y = body.top() + y_of(hour * 60);
            ui.painter()
                .hline(body.left() + SIDE..=body.right(), y, line);
            if hour > 0 {
                ui.painter().text(
                    pos2(body.left() + SIDE - 8.0, y),
                    Align2::RIGHT_CENTER,
                    format_time(hour * 60),
                    look.regular(10.5),
                    look.faint(),
                );
            }
        }
        for (n, &day) in days.iter().enumerate() {
            let x = body.left() + SIDE + column * n as f32;
            let rect = Rect::from_min_size(pos2(x, body.top()), vec2(column, 24.0 * HOUR));
            ui.painter().vline(x, rect.y_range(), line);
            if let Some(found) = day_column(ui, look, rect, n, day, shown) {
                ask = Some(found);
            }
            if day == shown.today {
                let y = body.top() + y_of(minute);
                let now = look.color(look.palette.status_danger_fg);
                ui.painter().hline(rect.x_range(), y, Stroke::new(2.0, now));
                ui.painter().circle_filled(pos2(x + 3.0, y), 3.5, now);
            }
        }
    });
    ask
}

fn day_column(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    n: usize,
    day: Date,
    shown: &Shown,
) -> Option<Ask> {
    let mut ask = None;
    let response = ui.interact(rect, ui.scope_id().with(("column", n)), Sense::click());
    let label = format!("{} 0–24", long_date(day.month, day.day, day.weekday()));
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &label));
    if response.double_clicked() {
        // To the half hour that was clicked.
        if let Some(at) = response.interact_pointer_pos() {
            let halves = ((at.y - rect.top()).max(0.0) / HOUR * 2.0) as u16;
            ask = Some(Ask::New(day, Some(halves.min(47) * 30)));
        }
    } else if response.clicked() {
        ask = Some(Ask::Select(day));
    }

    let timed: Vec<&Occurrence> = shown
        .occurrences
        .iter()
        .filter(|o| !o.is_banner() && o.touches(day))
        .collect();
    let spans: Vec<(u16, u16)> = timed.iter().map(|o| o.minutes(day)).collect();
    for (at, ((occurrence, place), &(from, to))) in
        timed.iter().zip(places(&spans)).zip(&spans).enumerate()
    {
        let each = (rect.width() - 4.0) / place.columns.max(1) as f32;
        let to = to.max(from + SHORTEST).min(1440);
        let block = Rect::from_min_size(
            pos2(
                rect.left() + 2.0 + each * place.column as f32,
                rect.top() + y_of(from),
            ),
            vec2((each - 1.0).max(8.0), y_of(to) - y_of(from) - 1.0),
        );
        let writable = shown.writable(occurrence);
        let sense = if writable {
            Sense::click_and_drag()
        } else {
            Sense::click()
        };
        let response = ui.interact(block, ui.scope_id().with(("block", n, at)), sense);
        let title = title_of(occurrence);
        let spoken = format!(
            "{} {title}",
            details_of(occurrence, occurrence.start_minute)
        );
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &spoken));
        if response.clicked() {
            ask = Some(Ask::Open(Box::new((*occurrence).clone())));
        }
        let mut drawn = block;
        // While it is carried, it says the time it would start at.
        let mut at_time = occurrence.start_minute;
        if let Some((delta, dropped)) = carry(ui, &response).filter(|_| writable) {
            let minutes = carried(delta, rect.width());
            at_time = (i64::from(at_time) + minutes).rem_euclid(1440) as u16;
            drawn = block.translate(vec2(
                (minutes + 720).div_euclid(1440) as f32 * rect.width(),
                ((minutes + 720).rem_euclid(1440) - 720) as f32 / 60.0 * HOUR,
            ));
            if dropped && minutes != 0 {
                ask = Some(Ask::Move(Box::new((*occurrence).clone()), minutes));
            }
        }
        let color = shown.color(occurrence);
        let hover = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered() || response.dragged());
        let painter = if drawn == block {
            ui.painter().with_clip_rect(drawn.intersect(ui.clip_rect()))
        } else {
            ui.ctx().layer_painter(ui::LayerId::new(
                ui::Order::Foreground,
                ui::Id::unique("carried event"),
            ))
        };
        let round = CornerRadius::same(6);
        painter.rect_filled(drawn, round, look.color(look.palette.surface_panel));
        painter.rect_filled(drawn, round, color.gamma_multiply(0.24 + 0.1 * hover));
        let bar = Rect::from_min_size(drawn.min + vec2(2.0, 3.0), vec2(3.0, drawn.height() - 6.0));
        painter.rect_filled(bar, CornerRadius::same(2), color);
        if response.has_focus() {
            painter.rect_stroke(drawn, round, focus_ring(look), ui::StrokeKind::Inside);
        }
        let details = details_of(occurrence, at_time);
        let width = drawn.width() - 12.0;
        let name = line_of(ui, &title, look.medium(12.0), look.ink(), width);
        let below = drawn.top() + 2.0 + name.size().y;
        painter.galley(
            pos2(drawn.left() + 9.0, drawn.top() + 2.0),
            name,
            look.ink(),
        );
        // Short blocks only have room for the title.
        if to - from >= 45 {
            let line = line_of(ui, &details, look.regular(11.0), look.quiet(), width);
            painter.galley(pos2(drawn.left() + 9.0, below), line, look.quiet());
        }
    }
    ask
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drags_land_on_days_and_quarters() {
        assert_eq!(carried(vec2(0.0, 2.0), 100.0), 0);
        assert_eq!(carried(vec2(0.0, HOUR), 100.0), 60);
        assert_eq!(carried(vec2(0.0, -HOUR / 3.0), 100.0), -15);
        assert_eq!(carried(vec2(210.0, HOUR / 4.0), 100.0), 2 * 1440 + 15);
    }
}
