// SPDX-License-Identifier: GPL-3.0-or-later
//! One focus per monitor. The wave changes only the artwork, never the
//! Wayland input region, paging or the destination of a drag.

#[derive(Default)]
pub(super) struct Wave {
    time: Option<f64>,
    focus: f32,
    height: f32,
    velocity: f32,
    target: f32,
}

impl Wave {
    /// Integrate the previous target up to the event, then retarget. A first
    /// hover after minutes of idle time still starts at rest. The critical
    /// damping solution uses elapsed seconds, independent of frame rate.
    pub fn follow(&mut self, now: f64, pointer: Option<f32>, strength: f32, duration: f32) -> bool {
        if duration <= 0.0 || !duration.is_finite() || !now.is_finite() {
            *self = Self::default();
            return false;
        }
        let dt = self
            .time
            .replace(now)
            .map_or(0.0, |last| (now - last).max(0.0) as f32);
        let omega = 7.0 / duration;
        let delta = self.height - self.target;
        let push = self.velocity + omega * delta;
        let decay = (-omega * dt).exp();
        self.height = self.target + (delta + push * dt) * decay;
        self.velocity = (self.velocity - omega * push * dt) * decay;

        let pointer = pointer.filter(|x| x.is_finite());
        self.target = if pointer.is_some() { strength } else { 0.0 };
        // Follow the pointer much faster than the vertical lift. A dock
        // without a visible wave can start at any position without sweeping.
        let mut travelling = false;
        if let Some(x) = pointer {
            if self.height < 0.001 {
                self.focus = x;
            } else {
                self.focus = x + (self.focus - x) * (-dt * 100.0).exp();
                travelling = (self.focus - x).abs() > 0.05;
                if !travelling {
                    self.focus = x;
                }
            }
        }
        if (self.height - self.target).abs() < 0.001 && self.velocity.abs() < 0.05 {
            self.height = self.target;
            self.velocity = 0.0;
            return travelling;
        }
        true
    }

    /// The two icons on either side of a boundary meet at equal heights.
    pub fn at(&self, center: f32, step: f32) -> f32 {
        let t = (1.0 - (center - self.focus).abs() / (1.8 * step.max(1.0))).max(0.0);
        self.height.clamp(0.0, 1.0) * t * t * (3.0 - 2.0 * t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_wave_is_continuous_across_icons_and_settles_without_polling() {
        let mut wave = Wave::default();
        assert!(!wave.follow(0.0, None, 1.0, 0.14));
        assert!(wave.follow(600.0, Some(50.), 1.0, 0.14));
        assert_eq!(wave.at(50., 40.), 0.0);
        assert!(!wave.follow(601.0, Some(50.), 1.0, 0.14));
        assert_eq!(wave.at(50., 40.), 1.0);
        assert_eq!(wave.at(30., 40.), wave.at(70., 40.));
        assert!(wave.at(30., 40.) > wave.at(10., 40.));
        assert_eq!(wave.at(130., 40.), 0.0);
        assert!(wave.follow(601.0, Some(110.), 1.0, 0.14));
        assert_eq!(wave.at(50., 40.), 1.0);
        assert!(wave.follow(601.01, Some(110.), 1.0, 0.14));
        assert!(wave.focus > 50. && wave.focus < 110.);
        assert!(!wave.follow(602.0, Some(110.), 1.0, 0.14));
        assert!(wave.follow(602.0, None, 1.0, 0.14));
        assert!(!wave.follow(603.0, None, 1.0, 0.14));
        assert_eq!(wave.at(110., 40.), 0.0);
    }

    #[test]
    fn the_same_elapsed_time_gives_the_same_lift_after_a_reversal() {
        let mut values = Vec::new();
        for hz in [30, 60, 90, 120, 144, 240] {
            let mut wave = Wave::default();
            let mut sample = |from: f64, x| {
                for step in 0..=hz / 12 {
                    wave.follow(from + f64::from(step) / f64::from(hz), x, 0.8, 0.16);
                }
                wave.follow(from + 1.0 / 12.0, x, 0.8, 0.16);
                wave.at(90., 56.)
            };
            let peak = sample(0., Some(90.));
            let out = sample(1. / 12., None);
            assert!(0.0 < out && out < peak && peak < 0.8);
            values.push((peak, out));
        }
        for (peak, out) in values.iter().copied() {
            assert!((values[0].0 - peak).abs() < 1e-5);
            assert!((values[0].1 - out).abs() < 1e-5);
        }
    }

    #[test]
    fn reduced_motion_immediately_resets_a_live_wave() {
        let mut wave = Wave::default();
        wave.follow(0., Some(80.), 1., 0.16);
        wave.follow(0.06, Some(80.), 1., 0.16);
        assert!(wave.at(80., 56.) > 0.);
        assert!(!wave.follow(0.06, Some(80.), 1., 0.));
        assert_eq!(wave.at(80., 56.), 0.);
        assert!(wave.follow(3., Some(80.), 0.45, 0.16));
        assert!(!wave.follow(4., Some(80.), 0.45, 0.16));
        assert_eq!(wave.at(80., 56.), 0.45);
    }
}
