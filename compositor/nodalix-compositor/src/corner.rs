// SPDX-License-Identifier: GPL-3.0-or-later
//! The top left corner of each screen, which opens the overview when the person has asked for
//! it in Settings.

use smithay::utils::{Logical, Point};

use crate::{State, binds::Action};

/// How near the corner counts as in it, and how far away lets it count again.
const IN: f64 = 1.0;
const AWAY: f64 = 24.0;

/// Whether the corner has already been answered and the pointer not left it.
#[derive(Default)]
pub struct Corner {
    answered: bool,
}

impl Corner {
    /// The pointer is at this place of its screen; says whether it has just pushed in.
    pub fn moved(&mut self, at: (f64, f64)) -> bool {
        if at.0 > AWAY || at.1 > AWAY {
            self.answered = false;
        }
        let pushed = !self.answered && at.0 < IN && at.1 < IN;
        self.answered |= pushed;
        pushed
    }
}

impl State {
    /// The overview, if the pointer pushed into a screen's corner and that is wanted.
    pub fn hot_corner(&mut self) {
        if !self.prefs.hot_corner {
            return;
        }
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        let at = pointer.current_location();
        let Some((output, area)) = self.space.outputs().find_map(|output| {
            let area = self.space.output_geometry(output)?;
            area.to_f64().contains(at).then(|| (output.clone(), area))
        }) else {
            return;
        };
        let at: Point<f64, Logical> = at - area.loc.to_f64();
        // Not while something is being carried, nor from under a game.
        if self.corner.moved((at.x, at.y))
            && !pointer.is_grabbed()
            && self.fullscreen_on(&output).is_none()
        {
            self.run(Action::Overview);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pushing_into_the_corner_counts_once() {
        let mut corner = Corner::default();
        assert!(!corner.moved((300.0, 200.0)));
        assert!(!corner.moved((3.0, 3.0)));
        assert!(corner.moved((0.0, 0.0)));
        // Staying there, or trembling beside it, is the same push.
        assert!(!corner.moved((0.4, 0.2)));
        assert!(!corner.moved((10.0, 4.0)));
        assert!(!corner.moved((0.0, 0.0)));
        // Once away it can be pushed again.
        assert!(!corner.moved((60.0, 0.0)));
        assert!(corner.moved((0.0, 0.0)));
    }
}
