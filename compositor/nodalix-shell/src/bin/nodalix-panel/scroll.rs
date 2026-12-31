// SPDX-License-Identifier: GPL-3.0-or-later
//! One accumulator per surface and target. Do not repeat a swipe on redraw.
use egui::{Event, Id, Ui};

#[derive(Clone, Copy, Default)]
pub(super) struct Scroll {
    distance: f32,
    last: f64,
    ready: f64,
}

impl Scroll {
    pub(super) fn page(&mut self, current: usize, count: usize, delta: f32, now: f64) -> usize {
        if count == 0 || now < self.ready || delta == 0. || !delta.is_finite() {
            return current;
        }
        if now - self.last > 0.3 || self.distance.signum() != delta.signum() {
            self.distance = 0.;
        }
        self.last = now;
        self.distance += delta;
        // A single Wayland mouse detent may be as little as 10 points.
        if self.distance.abs() < 10. {
            return current;
        }
        self.ready = now + 0.22;
        self.distance = 0.;
        if delta < 0. {
            (current + 1).min(count - 1)
        } else {
            current.saturating_sub(1)
        }
    }

    pub(super) fn read(ui: &Ui, id: Id, current: usize, count: usize) -> usize {
        let (now, dy) = ui.input(|input| {
            let dy = input
                .events
                .iter()
                .filter_map(|event| match event {
                    Event::MouseWheel {
                        delta, modifiers, ..
                    } if modifiers.is_none() && delta.y.abs() > delta.x.abs() => Some(delta.y),
                    _ => None,
                })
                .sum::<f32>();
            (input.time, dy)
        });
        if dy == 0. {
            return current;
        }
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Self>(id)
                .page(current, count, dy, now)
        })
    }
}
