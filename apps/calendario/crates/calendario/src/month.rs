//! The month view: six weeks of days with what happens on each.

use calendario_core::{month_grid, OnDay};
use nodalix_base::dates::{long_date, weekday_short};
use nodalix_base::format_time;
use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Id, Rect, Response, Role, Sense, Stroke, Ui,
    WidgetInfo,
};
use nodalix_nui::widgets;
use nodalix_pim::date::Date;
use nodalix_pim::eds::Snapshot;
use nodalix_pim::event::Occurrence;

use crate::i18n::tr;

/// What a view asks of the window.
pub enum Ask {
    Open(Box<Occurrence>),
    /// A new event on a day, at a time or for the whole day.
    New(Date, Option<u16>),
    /// A click on a day.
    Select(Date),
    ShowDay(Date),
    /// An event dragged elsewhere, by so many minutes.
    Move(Box<Occurrence>, i64),
}

/// What the views draw from.
pub struct Shown<'a> {
    pub occurrences: &'a [Occurrence],
    pub today: Date,
    pub selected: Date,
    pub calendars: &'a Snapshot,
}

impl Shown<'_> {
    pub fn color(&self, occurrence: &Occurrence) -> Color32 {
        widgets::hex(
            self.calendars
                .source(&occurrence.calendar)
                .map_or("#62a0ea", |s| s.color.as_str()),
        )
    }

    pub fn writable(&self, occurrence: &Occurrence) -> bool {
        self.calendars.writable.contains(&occurrence.calendar)
    }
}

pub fn title_of(occurrence: &Occurrence) -> String {
    if occurrence.summary.is_empty() {
        tr("Untitled event").to_string()
    } else {
        occurrence.summary.clone()
    }
}

pub fn capitalised(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(letters).collect()
    })
}

/// One line of text cut to a width.
pub fn line_of(ui: &Ui, text: &str, font: ui::FontId, ink: Color32, width: f32) -> Galley {
    let mut job = ui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
    job.wrap = ui::text::TextWrapping::truncate_at_width(width.max(1.0));
    ui.painter().layout_job(job)
}

pub type Galley = std::sync::Arc<ui::Galley>;

/// One event as a line: in a tinted bar if it lasts, else with its time.
pub fn chip(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id: Id,
    occurrence: &Occurrence,
    color: Color32,
) -> Response {
    let response = ui.interact(rect, id, Sense::click_and_drag());
    let title = title_of(occurrence);
    let banner = occurrence.is_banner();
    let text = if banner {
        title.clone()
    } else {
        format!("{} {title}", format_time(occurrence.start_minute))
    };
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered());
    let round = CornerRadius::same(4);
    let fill = if banner {
        color.gamma_multiply(0.24 + 0.1 * hover)
    } else {
        look.ink().gamma_multiply(0.07 * hover)
    };
    ui.painter().rect_filled(rect, round, fill);
    let bar = Rect::from_min_size(rect.min + vec2(1.0, 2.0), vec2(3.0, rect.height() - 4.0));
    ui.painter().rect_filled(bar, CornerRadius::same(2), color);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, round, focus_ring(look), ui::StrokeKind::Inside);
    }
    let galley = line_of(
        ui,
        &text,
        look.regular(11.5),
        look.ink(),
        rect.width() - 10.0,
    );
    ui.painter().galley(
        pos2(rect.left() + 7.0, rect.center().y - galley.size().y / 2.0),
        galley,
        look.ink(),
    );
    response.on_hover_text(text)
}

/// The month holding `month`, with weeks starting on `first_weekday`.
pub fn show(
    ui: &mut Ui,
    look: &Look,
    area: Rect,
    month: Date,
    first_weekday: u8,
    shown: &Shown,
) -> Option<Ask> {
    let mut ask = None;
    let head = 22.0;
    let width = area.width() / 7.0;
    let height = (area.height() - head) / 6.0;
    let grid = month_grid(month, first_weekday);
    for n in 0..7u8 {
        ui.painter().text(
            pos2(
                area.left() + width * f32::from(n + 1) - 8.0,
                area.top() + head / 2.0,
            ),
            Align2::RIGHT_CENTER,
            capitalised(&weekday_short((first_weekday + n) % 7)),
            look.medium(11.5),
            look.quiet(),
        );
    }
    let cell_at = |index: usize| {
        Rect::from_min_size(
            pos2(
                area.left() + width * (index % 7) as f32,
                area.top() + head + height * (index / 7) as f32,
            ),
            vec2(width, height),
        )
    };
    let line = Stroke::new(1.0, look.color(look.palette.border_subtle));
    let row = look.size(18.0);
    let mut dragged = None;
    for (index, day) in grid.iter().copied().enumerate() {
        let cell = cell_at(index);
        let response = ui.interact(cell, ui.scope_id().with(("day", index)), Sense::click());
        let label = long_date(day.month, day.day, day.weekday());
        let chosen = day == shown.selected;
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &label));
        if chosen {
            ui.painter().rect_filled(
                cell,
                CornerRadius::ZERO,
                look.color(look.palette.accent_default).gamma_multiply(0.10),
            );
        } else if day.month != month.month {
            ui.painter().rect_filled(
                cell,
                CornerRadius::ZERO,
                look.color(look.palette.surface_sunken).gamma_multiply(0.6),
            );
        }
        ui.painter().hline(cell.x_range(), cell.top(), line);
        if index % 7 != 0 {
            ui.painter().vline(cell.left(), cell.y_range(), line);
        }
        let at = pos2(cell.right() - 13.0, cell.top() + 13.0);
        let mut ink = if day.month == month.month {
            look.ink()
        } else {
            look.faint()
        };
        if day == shown.today {
            ui.painter()
                .circle_filled(at, 11.0, look.color(look.palette.accent_default));
            ink = look.color(look.palette.text_on_accent);
        }
        ui.painter()
            .text(at, Align2::CENTER_CENTER, day.day, look.regular(12.0), ink);
        if response.double_clicked() {
            ask = Some(Ask::New(day, None));
        } else if response.clicked() {
            ask = Some(Ask::Select(day));
        }

        let on_day: Vec<&Occurrence> = shown
            .occurrences
            .iter()
            .filter(|o| o.touches(day))
            .collect();
        let fits = (((cell.height() - 27.0) / (row + 2.0)).floor().max(0.0)) as usize;
        // Keep a line for the count when they do not all fit.
        let room = if on_day.len() > fits {
            fits.saturating_sub(1)
        } else {
            fits
        };
        let place = |n: usize| {
            Rect::from_min_size(
                pos2(
                    cell.left() + 3.0,
                    cell.top() + 25.0 + (row + 2.0) * n as f32,
                ),
                vec2(cell.width() - 6.0, row),
            )
        };
        for (n, occurrence) in on_day.iter().take(room).enumerate() {
            let id = ui.scope_id().with(("chip", index, n));
            let response = chip(ui, look, place(n), id, occurrence, shown.color(occurrence));
            if response.clicked() {
                ask = Some(Ask::Open(Box::new((*occurrence).clone())));
            }
            if shown.writable(occurrence) && (response.dragged() || response.drag_stopped()) {
                if let Some(pointer) = response.interact_pointer_pos() {
                    dragged = Some((
                        (*occurrence).clone(),
                        index,
                        pointer,
                        response.drag_stopped(),
                    ));
                }
            }
        }
        if on_day.len() > room {
            let text = format!("+{} {}", on_day.len() - room, tr("more"));
            let spot = place(room);
            let response = ui.interact(spot, ui.scope_id().with(("more", index)), Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &text));
            ui.painter().text(
                pos2(spot.left() + 7.0, spot.center().y),
                Align2::LEFT_CENTER,
                &text,
                look.medium(11.0),
                look.quiet(),
            );
            if response.clicked() {
                ask = Some(Ask::ShowDay(day));
            }
        }
    }
    // An event being carried to another day.
    if let Some((occurrence, from, pointer, dropped)) = dragged {
        let to = (0..grid.len()).find(|&i| cell_at(i).contains(pointer));
        if let Some(to) = to {
            ui.painter().rect_stroke(
                cell_at(to).shrink(1.0),
                CornerRadius::same(6),
                focus_ring(look),
                ui::StrokeKind::Inside,
            );
            if dropped && to != from {
                let days = grid[to].number() - grid[from].number();
                ask = Some(Ask::Move(Box::new(occurrence), days * 1440));
            }
        }
    }
    ask
}
