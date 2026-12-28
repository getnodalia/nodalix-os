// SPDX-License-Identifier: GPL-3.0-or-later
//! When to draw a screen: only when there is something new, and one picture at a time.

#[derive(Debug, Default)]
pub struct Pace {
    wanted: bool,
    /// A picture is on its way to the screen, or one frame is being waited out.
    held: bool,
}

impl Pace {
    /// Something changed.
    pub fn want(&mut self) {
        self.wanted = true;
    }

    /// Whether to draw now. What was wanted until now goes into this picture.
    pub fn start(&mut self) -> bool {
        let draw = self.wanted && !self.held;
        if draw {
            self.wanted = false;
        }
        draw
    }

    pub fn hold(&mut self) {
        self.held = true;
    }

    pub fn release(&mut self) {
        self.held = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_drawn_while_nothing_changes() {
        let mut pace = Pace::default();
        assert!(!pace.start());
        pace.want();
        assert!(pace.start());
        assert!(!pace.start());
    }

    #[test]
    fn a_change_during_a_frame_waits_for_it() {
        let mut pace = Pace::default();
        pace.want();
        assert!(pace.start());
        pace.hold();
        pace.want();
        assert!(!pace.start());
        pace.release();
        assert!(pace.start());
    }
}
