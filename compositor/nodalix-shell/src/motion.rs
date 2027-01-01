// SPDX-License-Identifier: GPL-3.0-or-later
//! Interruptible movement for spatial highlights and level indicators.
//! Only a changing target needs frames. The first value, a disabled
//! animation and a settled transition are drawn exactly at the target.

use egui::Ui;
use std::ops::{Add, Mul, Sub};

#[derive(Default)]
pub struct Glide<T> {
    from: T,
    to: Option<T>,
    drawn: T,
    start: f64,
}

impl<T> Glide<T>
where
    T: Default + Copy + PartialEq + Add<Output = T> + Sub<Output = T> + Mul<f32, Output = T>,
{
    pub fn sample(&mut self, target: T, time: f64, duration: f32) -> (T, bool) {
        if self.to != Some(target) {
            self.from = if self.to.is_some() {
                self.drawn
            } else {
                target
            };
            self.to = Some(target);
            self.start = time;
        }
        let dt = (time - self.start).max(0.) as f32;
        let span = duration.clamp(0.10, 0.18);
        let moving = duration > 0. && self.from != target && dt < span;
        self.drawn = if moving {
            self.from + (target - self.from) * (1. - (1. - dt / span).powi(3))
        } else {
            self.from = target;
            target
        };
        (self.drawn, moving)
    }

    pub fn at(&mut self, ui: &Ui, target: T) -> T {
        let (point, moving) = self.sample(
            target,
            ui.input(|i| i.time),
            ui.ctx().global_style().animation_time,
        );
        if moving {
            ui.ctx().request_repaint();
        }
        point
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::vec2;

    #[test]
    fn reversals_begin_at_the_displayed_position_and_stop_requesting_frames() {
        for hz in [60, 90, 120, 144, 240] {
            let mut glide = Glide::default();
            let a = vec2(0., 120.);
            let b = vec2(128., 0.);
            assert_eq!(glide.sample(a, 0., 0.16), (a, false));
            let mut last = a;
            for step in 0..=hz / 12 {
                let (v, moving) = glide.sample(b, step as f64 / hz as f64, 0.16);
                assert!(moving && v.x >= last.x && v.y <= last.y);
                last = v;
            }
            assert!(last != a && last != b);
            assert_eq!(glide.sample(a, 0.09, 0.16), (last, true));
            assert_eq!(glide.sample(a, 0.30, 0.16), (a, false));
            assert_eq!(glide.sample(b, 1., 0.), (b, false));
            assert_eq!(glide.sample(b, 1.01, 0.16), (b, false));
        }
    }
}
