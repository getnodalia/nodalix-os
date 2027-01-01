// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop position follows the same pair of surfaces as the compositor.
//! No periodic redraw or polling while a notice is stationary.

use std::time::{Duration, Instant};

use nodalia_theme::{Rgba, motion};
use smithay::{
    backend::renderer::gles::GlesRenderer,
    output::Output,
    reexports::calloop::{
        RegistrationToken,
        timer::{TimeoutAction, Timer},
    },
    utils::Rectangle,
};

use crate::{State, anim, binds::Modifier, render::Frame};

#[derive(Default)]
pub struct Indicator {
    timer: Option<RegistrationToken>,
    leaving: Option<Instant>,
    entered: Option<Instant>,
    overflow: bool,
}

const DOTS: usize = 7;

fn position(active: usize, parked: Option<(usize, f64)>) -> f64 {
    let a = active as f64;
    parked.map_or(a, |(other, p)| a + (other as f64 - a) * p.clamp(0., 1.))
}

/// Slide the strip under the selection for long runs of desktops. The tip
/// never disappears beyond either end, even on a direct numbered jump.
fn rail(count: usize, position: f64) -> (usize, f64) {
    let n = count.min(DOTS);
    let span = n.saturating_sub(1) as f64;
    let start = (position - span / 2.).clamp(0., (count - n) as f64);
    (n, position - start)
}

fn caption(number: usize, can_return: bool) -> String {
    if can_return {
        format!("No cabe aquí · Se abre en el escritorio {number}   ·   Super + 0 para volver")
    } else {
        format!("No cabe aquí · Se abre en el escritorio {number}")
    }
}

impl State {
    pub fn hide_workspace_indicator(&mut self) {
        if let Some(timer) = std::mem::take(&mut self.workspace_indicator).timer {
            self.loop_handle.remove(timer);
        }
    }

    pub fn indicate_workspace(&mut self, overflow: bool) {
        let visible = self.workspace_indicator.timer.is_some()
            || self.animations.frame.workspace_progress().is_some();
        self.hide_workspace_indicator();
        let hold = Duration::from_millis(if overflow { 3000 } else { 650 });
        let result = self
            .loop_handle
            .insert_source(Timer::from_duration(hold), |_, _, state| {
                state.queue_redraw();
                if state.workspace_indicator.leaving.is_none()
                    && let Some(since) = state.animations.begin(motion::FEEDBACK)
                {
                    state.workspace_indicator.leaving = Some(since);
                    return TimeoutAction::ToDuration(Duration::from_millis(
                        motion::FEEDBACK.duration_ms.into(),
                    ));
                }
                state.workspace_indicator = Indicator::default();
                TimeoutAction::Drop
            });
        match result {
            Ok(timer) => {
                self.workspace_indicator = Indicator {
                    timer: Some(timer),
                    overflow,
                    entered: if visible && !overflow {
                        None
                    } else {
                        self.animations.begin(motion::FEEDBACK)
                    },
                    leaving: None,
                };
            }
            Err(error) => tracing::warn!(%error, "could not schedule desktop indicator"),
        }
    }

    pub fn workspace_indicator_elements(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
    ) -> Vec<Frame> {
        let mut elements = Vec::new();
        let frame = &self.animations.frame;
        let parked = frame
            .workspace_progress()
            .and_then(|(key, p)| Some((self.workspaces.index_for_key(key)?, p)));
        let hud = &self.workspace_indicator;
        if hud.timer.is_none() && parked.is_none() {
            return elements;
        }
        let usable = self.usable_area(output);
        if usable.width < 160 || usable.height < 120 {
            return elements;
        }
        let fade = |t| anim::progress(t, frame.at, motion::FEEDBACK).unwrap_or(1.);
        let alpha = if hud.timer.is_none() {
            // Moving away from the origin reveals the strip, reversing hides it.
            parked.map_or(0., |(_, p)| (p * 7.).min(1.))
        } else {
            hud.entered.map_or(1., fade) * (1. - hud.leaving.map_or(0., fade))
        };
        let active = self.workspaces.active();
        let at = position(active, parked);
        let (dots, tip) = rail(self.workspaces.count(), at);
        let label = hud.overflow.then(|| {
            caption(
                active + 1,
                self.modifier == Modifier::Super
                    && self.workspaces.previous().is_some()
                    && usable.width >= 520,
            )
        });
        let w = if label.is_some() {
            494_f64.min(f64::from(usable.width - 24))
        } else {
            36. + dots as f64 * 20.
        };
        let h = if label.is_some() { 62. } else { 36. };
        let x = f64::from(usable.x) + (f64::from(usable.width) - w) / 2.;
        let y = f64::from(usable.y) + 22. - 8. * (1. - alpha);
        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let white = Rgba {
            r: 255,
            g: 255,
            b: 255,
            a: 255,
        };
        let dark = Rgba {
            r: 20,
            g: 23,
            b: 31,
            a: 255,
        };
        if let Some(text) = label {
            elements.extend(self.name_picture(
                renderer,
                output,
                &text,
                rect(x + 12., y + 29., w - 24., 24.),
                white,
                alpha,
            ));
        }
        let start = x + w / 2. - dots.saturating_sub(1) as f64 * 10.;
        let mid = y + 18.;
        elements.extend(self.card_picture(
            renderer,
            output,
            rect(start + tip * 20. - 8., mid - 3., 16., 6.),
            3.,
            white,
            alpha,
        ));
        for i in 0..dots {
            elements.extend(self.card_picture(
                renderer,
                output,
                rect(start + i as f64 * 20. - 3., mid - 3., 6., 6.),
                3.,
                white,
                alpha * 0.4,
            ));
        }
        elements.extend(self.card_picture(
            renderer,
            output,
            rect(x, y, w, h),
            18.,
            dark,
            alpha * 0.92,
        ));
        elements.extend(self.card_picture(
            renderer,
            output,
            rect(x - 1., y - 1., w + 2., h + 2.),
            19.,
            white,
            alpha * 0.2,
        ));
        elements
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_preserves_the_visible_position_in_both_directions() {
        for (from, to) in [(0, 1), (2, 1), (8, 0)] {
            for p in [0., 0.25, 0.75, 1.] {
                assert_eq!(
                    position(from, Some((to, p))),
                    position(to, Some((from, 1. - p)))
                );
            }
        }
        assert_eq!(position(3, None), 3.);
    }

    #[test]
    fn strip_is_bounded_and_only_real_shortcuts_are_advertised() {
        assert_eq!(rail(2, 0.5), (2, 0.5));
        assert_eq!(rail(300, 299.), (7, 6.));
        assert_eq!(rail(300, 30.), (7, 3.));
        assert!(caption(2, true).contains("Super + 0"));
        assert!(!caption(2, false).contains("Super"));
    }
}
