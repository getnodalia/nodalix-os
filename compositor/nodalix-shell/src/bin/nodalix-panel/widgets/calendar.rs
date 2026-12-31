// SPDX-License-Identifier: GPL-3.0-or-later
//! Send only the selected date to Calendar. No accounts or events are read
//! by the desktop and a secondary click opens an unsaved draft.
use super::*;
use chrono::Days;

const LETTERS: [&str; 7] = ["L", "M", "X", "J", "V", "S", "D"];

fn day_action(ui: &Ui, palette: &Palette, area: Rect, day: NaiveDate) -> Option<Vec<String>> {
    let hit = ui.interact(area, ui.scope_id().with(("date", day)), Sense::click());
    if hit.hovered() {
        let tint = color(palette.accent_default).gamma_multiply(0.13);
        ui.painter().rect_filled(area.shrink(1.), 8., tint);
    }
    let flag = if hit.secondary_clicked() {
        "--new-event"
    } else if hit.clicked() {
        "--day"
    } else {
        return None;
    };
    let date = day.format("%Y%m%d").to_string();
    Some(vec!["nodalix-calendar".into(), flag.into(), date])
}

fn heading(ui: &Ui, palette: &Palette, r: Rect, today: NaiveDate) -> NaiveDate {
    let id = ui.scope_id().with("calendar-month");
    let current = dates::month_from(today, 0);
    let viewed = ui.ctx().data(|d| d.get_temp::<NaiveDate>(id));
    let mut month = viewed.unwrap_or(current);
    for (offset, by) in [(84., -1), (51., 0), (18., 1)] {
        let center = r.right_top() + vec2(-offset, 18.);
        let width = if by == 0 { 38. } else { 28. };
        let button = Rect::from_center_size(center, vec2(width, 28.));
        if hit(ui, palette, button, ("calendar-nav", by)) {
            month = if by == 0 {
                current
            } else {
                dates::month_from(month, by)
            };
            ui.ctx().data_mut(|d| {
                if month == current {
                    d.remove::<NaiveDate>(id);
                } else {
                    d.insert_temp(id, month);
                }
            });
            ui.ctx().request_repaint();
        }
        let painter = ui.painter();
        if by == 0 {
            painter.text(
                center,
                Align2::CENTER_CENTER,
                "Hoy",
                FontId::proportional(12.),
                color(palette.accent_text),
            );
        } else {
            let dx = by as f32 * 2.;
            let stroke = Stroke::new(1.6, color(palette.text_primary));
            let tip = center + vec2(dx, 0.);
            painter.line_segment([center + vec2(-dx, -4.), tip], stroke);
            painter.line_segment([tip, center + vec2(-dx, 4.)], stroke);
        }
    }
    tiles::line(
        ui,
        r.min + vec2(15., 18.),
        r.width() - 118.,
        &dates::month_name(month),
        14.,
        color(palette.text_primary),
    );
    month
}

fn month(ui: &Ui, palette: &Palette, r: Rect, today: NaiveDate) -> Option<Vec<String>> {
    let (first, title) = if r.height() >= 184. {
        (heading(ui, palette, r, today), 32.)
    } else {
        (dates::month_from(today, 0), 0.)
    };
    let offset = first.weekday().num_days_from_monday() as usize;
    let days = || first.iter_days().take_while(|d| d.month() == first.month());
    let rows = (offset + days().count()).div_ceil(7);
    let step = (r.height() - 32. - title) / rows as f32;
    let width = r.width() / 7.;
    let x = |i: usize| r.left() + width * (i as f32 + 0.5);
    let painter = ui.painter();
    for (i, day) in LETTERS.into_iter().enumerate() {
        painter.text(
            pos2(x(i), r.top() + title + 13.),
            Align2::CENTER_CENTER,
            day,
            FontId::proportional(11.),
            color(palette.text_secondary),
        );
    }
    let mut result = None;
    for (i, day) in days().enumerate() {
        let slot = i + offset;
        let y = r.top() + title + 25. + step * ((slot / 7) as f32 + 0.5);
        let at = pos2(x(slot % 7), y);
        let rect = Rect::from_center_size(at, vec2(width, step));
        result = day_action(ui, palette, rect, day).or(result);
        let ink = if day == today {
            painter.circle_filled(at, step.min(25.) / 2., color(palette.accent_default));
            palette.surface_panel
        } else if slot % 7 >= 5 {
            palette.text_secondary
        } else {
            palette.text_primary
        };
        painter.text(
            at,
            Align2::CENTER_CENTER,
            day.day().to_string(),
            FontId::proportional(13.),
            color(ink),
        );
    }
    result
}

pub(super) fn show(ui: &Ui, palette: &Palette, r: Rect, today: NaiveDate) -> Option<Vec<String>> {
    if r.height() >= 157. {
        return month(ui, palette, r, today);
    }
    let painter = ui.painter();
    let current = today.weekday().num_days_from_monday() as usize;
    let start = today
        .checked_sub_days(Days::new(current as u64))
        .unwrap_or(today);
    let top = Rect::from_min_max(r.min, pos2(r.right(), r.center().y - 2.));
    let mut action = hit(ui, palette, top, "week").then(|| vec!["nodalix-calendar".into()]);
    let width = r.width() / 7.;
    for (i, (day, letter)) in start.iter_days().zip(LETTERS).enumerate() {
        let center = pos2(r.left() + (i as f32 + 0.5) * width, r.center().y);
        let cell = Rect::from_min_max(
            pos2(center.x - width / 2., top.bottom()),
            pos2(center.x + width / 2., r.bottom()),
        );
        action = day_action(ui, palette, cell, day).or(action);
        let selected = current == i;
        if selected {
            painter.rect_filled(
                Rect::from_center_size(center, vec2(34., 56.)),
                17.,
                color(palette.accent_default),
            );
        }
        let number = if selected {
            palette.surface_panel
        } else {
            palette.text_primary
        };
        let caption = if selected {
            number
        } else {
            palette.text_secondary
        };
        painter.text(
            center - vec2(0., 11.),
            Align2::CENTER_CENTER,
            letter,
            FontId::proportional(11.),
            color(caption),
        );
        painter.text(
            center + vec2(0., 10.),
            Align2::CENTER_CENTER,
            day.day().to_string(),
            FontId::proportional(15.),
            color(number),
        );
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Context, Event, Modifiers, PointerButton, RawInput};

    fn command(flag: &str, day: &str) -> Vec<String> {
        vec!["nodalix-calendar".into(), flag.into(), day.into()]
    }

    #[test]
    fn month_turns_the_year_and_draft_uses_the_visible_date() {
        use PointerButton::{Primary, Secondary};
        let ctx = Context::default();
        let palette = theme::install(&ctx, nodalia_theme::Mode::Dark, None);
        let r = Rect::from_min_size(Pos2::ZERO, vec2(280., 212.));
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let click = |x, y, button| {
            let pos = pos2(x, y);
            let mut action = None;
            for pressed in [None, Some(true), Some(false)] {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let input = RawInput {
                    events,
                    screen_rect: Some(r),
                    ..Default::default()
                };
                let mut frame = ctx.run_ui(input, |ui| {
                    action = show(ui, &palette, r, today);
                });
                frame.textures_delta.clear();
            }
            action
        };
        assert_eq!(click(262., 18., Primary), None);
        assert_eq!(click(20., 72., Primary), None);
        let draft = command("--new-event", "20270101");
        assert_eq!(click(180., 72., Secondary), Some(draft));
        assert_eq!(click(229., 18., Primary), None);
        let first = command("--day", "20261201");
        assert_eq!(click(60., 72., Primary), Some(first));
        assert_eq!(click(196., 18., Primary), None);
        let sunday = command("--day", "20261101");
        assert_eq!(click(260., 69., Primary), Some(sunday));
    }

    #[test]
    fn compact_week_opens_a_day_across_the_year_boundary() {
        let mut board = Board::default();
        let click = super::super::tests::screen(688.);
        let new_year = command("--day", "20270101");
        assert_eq!(click(&mut board, 220., 183.), Some(new_year));
    }
}
