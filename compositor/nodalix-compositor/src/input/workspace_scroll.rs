// SPDX-License-Identifier: GPL-3.0-or-later
//! One workspace at a time, even when both axes move or a swipe has momentum.

use crate::{overview::Press, switcher::Wheel};

/// Continuous sources need not send a stop. Use the event clock, with no timer
/// to wake an idle compositor. Libinput can also send timestamps out of order.
const PAUSE_US: u64 = 250_000;

#[derive(Debug, Default)]
pub(crate) struct WorkspaceScroll {
    wheel: Wheel,
    last: Option<u64>,
    axis: Option<(bool, usize)>,
    swiped: bool,
}

impl WorkspaceScroll {
    /// Arrays are [vertical, horizontal]. Prefer v120 when a physical wheel
    /// reports both units, so a single detent never counts twice.
    pub(super) fn advance(
        &mut self,
        now: u64,
        ticks: [f64; 2],
        pixels: [f64; 2],
        held: bool,
    ) -> Option<Press> {
        let discrete = ticks != [0.0; 2];
        let delta = if discrete { ticks } else { pixels };
        if delta == [0.0; 2] || !delta.into_iter().all(f64::is_finite) {
            *self = Self::default();
            return None;
        }
        if self
            .last
            .is_some_and(|last| now < last || now - last >= PAUSE_US)
        {
            *self = Self::default();
        }
        self.last = Some(now);
        if discrete {
            self.swiped = false;
        }
        if held || self.swiped {
            self.wheel = Wheel::default();
            self.axis = None;
            self.swiped = !discrete;
            return None;
        }
        // Keep a finger gesture on its initial dominant axis even if the
        // other axis briefly becomes stronger while moving diagonally.
        let axis = match self.axis {
            Some((false, index)) if !discrete && delta[index] != 0.0 => index,
            _ => usize::from(delta[1].abs() > delta[0].abs()),
        };
        if self.axis != Some((discrete, axis)) {
            self.wheel = Wheel::default();
            self.axis = Some((discrete, axis));
        }
        let steps = self
            .wheel
            .advance(discrete.then_some(ticks[axis]), Some(pixels[axis]));
        if steps == 0 {
            return None;
        }
        self.swiped = !discrete;
        Some(if steps > 0 {
            Press::NextWorkspace
        } else {
            Press::PreviousWorkspace
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Press::{NextWorkspace, PreviousWorkspace};

    const ZERO: [f64; 2] = [0.0; 2];

    #[test]
    fn fractions_take_one_detent_and_never_blend_axes_or_units() {
        let mut s = WorkspaceScroll::default();
        for i in 0..119 {
            assert_eq!(s.advance(i, [1., 0.], [1., 0.], false), None);
        }
        assert_eq!(
            s.advance(119, [1., 0.], [1., 0.], false),
            Some(NextWorkspace)
        );
        assert_eq!(s.advance(120, [-100., 0.], ZERO, false), None);
        assert_eq!(s.advance(121, [0., -60.], ZERO, false), None);
        assert_eq!(
            s.advance(122, [0., -60.], ZERO, false),
            Some(PreviousWorkspace)
        );
        assert_eq!(s.advance(123, [0., 80.], ZERO, false), None);
        assert_eq!(s.advance(124, ZERO, [0., 30.], false), None);
        assert_eq!(s.advance(125, ZERO, [0., -30.], false), None);
        assert_eq!(
            s.advance(126, ZERO, [0., -18.], false),
            Some(PreviousWorkspace)
        );
    }

    #[test]
    fn diagonal_swipe_and_momentum_have_one_destination_until_stop_or_pause() {
        let mut s = WorkspaceScroll::default();
        assert_eq!(s.advance(0, [40., 0.], ZERO, false), None);
        assert_eq!(s.advance(1, ZERO, [-5., 25.], false), None);
        assert_eq!(s.advance(2, ZERO, [-26., 23.], false), Some(NextWorkspace));
        assert_eq!(s.advance(3, ZERO, [0., 220.], false), None);
        assert_eq!(s.advance(4, ZERO, [90., 0.], false), None);
        assert_eq!(s.advance(5, ZERO, ZERO, false), None);
        assert_eq!(
            s.advance(6, ZERO, [-80., 0.], false),
            Some(PreviousWorkspace)
        );
        assert_eq!(
            s.advance(6 + PAUSE_US, ZERO, [50., 0.], false),
            Some(NextWorkspace)
        );
    }

    #[test]
    fn a_drag_cancels_the_remainder_and_its_momentum_cannot_change_workspaces() {
        let mut s = WorkspaceScroll::default();
        assert_eq!(s.advance(1, [110., 0.], ZERO, false), None);
        assert_eq!(s.advance(2, [120., 0.], ZERO, true), None);
        assert_eq!(s.advance(3, [20., 0.], ZERO, false), None);
        assert_eq!(s.advance(4, ZERO, [80., 0.], true), None);
        assert_eq!(s.advance(5, ZERO, [80., 0.], false), None);
        assert_eq!(
            s.advance(6, [-120., 0.], ZERO, false),
            Some(PreviousWorkspace)
        );
    }

    #[test]
    fn bad_or_stale_samples_do_not_complete_the_next_step() {
        let mut s = WorkspaceScroll::default();
        for now in [10, 9, 9 + PAUSE_US] {
            assert_eq!(s.advance(now, [70., 0.], ZERO, false), None);
        }
        assert_eq!(s.advance(10 + PAUSE_US, [f64::NAN, 0.], ZERO, false), None);
        assert_eq!(s.advance(11 + PAUSE_US, [70., 0.], ZERO, false), None);
    }
}
