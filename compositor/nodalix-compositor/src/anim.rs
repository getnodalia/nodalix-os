// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement, with the durations and curves of the Nodalia Design Language. It only draws:
//! windows are where they are from the first moment, for keys and pointer.

use std::{
    process::Command,
    time::{Duration, Instant},
};

use nodalia_theme::{Transition, motion};
use smithay::utils::{Logical, Rectangle};

/// A window appearing: how small it starts.
const APPEAR_FROM: f64 = 0.92;
/// A workspace arriving: how far to the side it starts, as part of the screen.
const SLIDE_FROM: f64 = 0.12;

/// The height of a CSS `cubic-bezier` curve at `x`, both from 0 to 1.
fn bezier([x1, y1, x2, y2]: [f32; 4], x: f64) -> f64 {
    let at = |a: f32, b: f32, t: f64| {
        let (a, b, left) = (f64::from(a), f64::from(b), 1.0 - t);
        3.0 * left * left * t * a + 3.0 * left * t * t * b + t * t * t
    };
    // The curve is given by points; find the one above `x` by halving.
    let (mut low, mut high) = (0.0, 1.0);
    for _ in 0..24 {
        let middle = f64::midpoint(low, high);
        if at(x1, x2, middle) < x {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(y1, y2, f64::midpoint(low, high))
}

/// How far along a movement that started at `since` is, or nothing once it has arrived.
pub fn progress(since: Instant, now: Instant, how: Transition) -> Option<f64> {
    let length = Duration::from_millis(u64::from(how.duration_ms));
    let passed = now.saturating_duration_since(since);
    (passed < length).then(|| bezier(how.easing, passed.as_secs_f64() / length.as_secs_f64()))
}

/// How something is drawn on this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    pub opacity: f32,
    pub scale: f64,
    /// Sideways, as part of the screen's width.
    pub shift: f64,
}

impl Look {
    pub const STILL: Look = Look {
        opacity: 1.0,
        scale: 1.0,
        shift: 0.0,
    };

    pub fn appearing(progress: f64) -> Look {
        Look {
            opacity: progress as f32,
            scale: APPEAR_FROM + (1.0 - APPEAR_FROM) * progress,
            shift: 0.0,
        }
    }
}

/// A short movement from the edge. The panel and its blur share a single
/// sample of the clock. Input stays in the final position throughout.
pub fn sheet(since: Option<Instant>, now: Instant, bottom: bool) -> (f32, i32) {
    let fraction = since
        .and_then(|start| progress(start, now, motion::ENTER))
        .unwrap_or(1.0);
    let distance = if bottom { 7.0 } else { -7.0 };
    (
        fraction as f32,
        (distance * (1.0 - fraction)).round() as i32,
    )
}

/// Where a rectangle on its way from one place to another is, `done` being from 0 to 1.
pub fn between(
    from: Rectangle<i32, Logical>,
    to: Rectangle<i32, Logical>,
    done: f64,
) -> Rectangle<i32, Logical> {
    let mix = |a: i32, b: i32| a + (f64::from(b - a) * done).round() as i32;
    Rectangle::new(
        (mix(from.loc.x, to.loc.x), mix(from.loc.y, to.loc.y)).into(),
        (
            mix(from.size.w, to.size.w).max(1),
            mix(from.size.h, to.size.h).max(1),
        )
            .into(),
    )
}

/// A snap hint can change targets several times before the first movement ends.
/// Each change starts at the currently drawn rectangle, independent of the client.
#[derive(Clone, Copy, Debug)]
pub struct Hint {
    from: Rectangle<i32, Logical>,
    pub target: Rectangle<i32, Logical>,
    since: Option<Instant>,
}

impl Hint {
    pub fn new(target: Rectangle<i32, Logical>) -> Self {
        Self {
            from: target,
            target,
            since: None,
        }
    }

    pub fn at(self, now: Instant) -> Rectangle<i32, Logical> {
        self.since
            .and_then(|start| progress(start, now, motion::STATE))
            .map_or(self.target, |part| between(self.from, self.target, part))
    }

    pub fn redirect(self, target: Rectangle<i32, Logical>, start: Option<Instant>) -> Self {
        match start {
            Some(now) => Self {
                from: self.at(now),
                target,
                since: start,
            },
            None => Self::new(target),
        }
    }
}

/// How a window that has been closed is drawn as it leaves.
pub fn leaving(done: f64) -> Look {
    Look {
        opacity: 1.0 - done as f32,
        scale: 1.0 - (1.0 - APPEAR_FROM) * done,
        shift: 0.0,
    }
}

/// A workspace on its way in.
#[derive(Clone, Copy)]
struct Slide {
    previous: u64,
    since: Instant,
    /// 1 when it comes from the right, -1 from the left.
    from: f64,
}

pub struct Animations {
    enabled: bool,
    slide: Option<Slide>,
    /// Until when something is still moving.
    until: Option<Instant>,
}

impl Default for Animations {
    fn default() -> Self {
        Self::new()
    }
}

impl Animations {
    /// Still if `NODALIX_ANIMATIONS=0` or the desktop asks for no animations.
    pub fn new() -> Self {
        let enabled = match std::env::var("NODALIX_ANIMATIONS") {
            Ok(value) => value != "0",
            Err(_) => !Command::new("gsettings")
                .args(["get", "org.gnome.desktop.interface", "enable-animations"])
                .output()
                .is_ok_and(|output| output.stdout.starts_with(b"false")),
        };
        Animations::enabled(enabled)
    }

    fn enabled(enabled: bool) -> Self {
        Animations {
            enabled,
            slide: None,
            until: None,
        }
    }

    pub fn is_enabled(&self) -> bool {
        self.enabled
    }

    /// The moment to remember for something that has just appeared.
    pub fn begin(&mut self, how: Transition) -> Option<Instant> {
        if !self.enabled {
            return None;
        }
        let now = Instant::now();
        let end = now + Duration::from_millis(u64::from(how.duration_ms));
        self.until = self.until.max(Some(end));
        Some(now)
    }

    pub fn slide(&mut self, forward: bool, previous: u64) {
        self.slide = self.begin(motion::PANEL).map(|since| Slide {
            previous,
            since,
            from: if forward { 1.0 } else { -1.0 },
        });
    }

    /// The outgoing workspace moves in the same direction as the arriving one.
    pub fn departing(&self) -> Option<(u64, Look)> {
        let slide = self.slide?;
        let done = progress(slide.since, Instant::now(), motion::PANEL)?;
        let look = Look {
            shift: -slide.from * SLIDE_FROM * done,
            opacity: 1.0 - done as f32,
            scale: 1.0,
        };
        Some((slide.previous, look))
    }

    /// Whether another frame is due.
    pub fn moving(&mut self) -> bool {
        let moving = self.until.is_some_and(|until| Instant::now() < until);
        if !moving && self.until.take().is_some() {
            self.slide = None;
            // One more, to draw everything where it ends.
            return true;
        }
        moving
    }

    /// How a window that appeared at `since` is drawn now.
    pub fn window(&self, since: Option<Instant>) -> Look {
        let now = Instant::now();
        let mut look = since
            .and_then(|since| progress(since, now, motion::ENTER))
            .map_or(Look::STILL, Look::appearing);
        if let Some(slide) = self.slide
            && let Some(done) = progress(slide.since, now, motion::PANEL)
        {
            look.opacity *= done as f32;
            look.shift = slide.from * SLIDE_FROM * (1.0 - done);
        }
        look
    }

    /// How the application view that appeared at `since` is drawn now.
    pub fn view(since: Option<Instant>) -> Look {
        since
            .and_then(|since| progress(since, Instant::now(), motion::STATE))
            .map_or(Look::STILL, |done| Look {
                opacity: done as f32,
                ..Look::STILL
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheets_arrive_from_the_nearest_edge_and_stop() {
        let start = Instant::now();
        for bottom in [false, true] {
            let at = |ms| sheet(Some(start), start + Duration::from_millis(ms), bottom);
            assert_eq!(at(0).1, if bottom { 7 } else { -7 });
            let mut last = at(0);
            for ms in 1..=500 {
                let frame = at(ms);
                assert!(frame.0 >= last.0 && frame.1.abs() <= last.1.abs());
                last = frame;
            }
            assert_eq!(last, (1.0, 0));
            assert_eq!(sheet(None, start, bottom), last);
        }
    }

    #[test]
    fn curves_start_and_end_where_they_should() {
        for how in [motion::ENTER, motion::PANEL, motion::STATE] {
            assert!(bezier(how.easing, 0.0) < 0.001);
            assert!(bezier(how.easing, 1.0) > 0.999);
        }
        // A straight line is a straight line.
        let line = [0.25, 0.25, 0.75, 0.75];
        assert!((bezier(line, 0.3) - 0.3).abs() < 0.001);
        // Entering things move fast at first.
        assert!(bezier(motion::ENTER.easing, 0.5) > 0.7);
    }

    #[test]
    fn a_movement_ends() {
        let since = Instant::now();
        let at = |ms| progress(since, since + Duration::from_millis(ms), motion::ENTER);
        assert!(at(0).is_some_and(|done| done < 0.001));
        assert!(at(120).is_some_and(|done| done > 0.5 && done < 1.0));
        assert_eq!(at(240), None);
    }

    #[test]
    fn a_window_changes_size_from_where_it_was_to_where_it_goes() {
        let rect = |x, y, w, h| Rectangle::new((x, y).into(), (w, h).into());
        let (from, to) = (rect(100, 100, 600, 400), rect(0, 32, 1600, 868));
        assert_eq!(between(from, to, 0.0), from);
        assert_eq!(between(from, to, 1.0), to);
        assert_eq!(between(from, to, 0.5), rect(50, 66, 1100, 634));
        // Never nothing, which cannot be drawn.
        assert_eq!(between(rect(0, 0, 0, 0), to, 0.0).size, (1, 1).into());
    }

    #[test]
    fn snap_preview_redirects_without_a_jump_and_always_settles() {
        let start = Instant::now();
        let duration = Duration::from_millis(u64::from(motion::STATE.duration_ms));
        let left = Rectangle::new((-1912, 40).into(), (948, 1016).into());
        let right = Rectangle::new((-956, 40).into(), (948, 504).into());
        let first = Hint::new(left).redirect(right, Some(start));
        let turn = start + duration / 3;
        let part = first.at(turn);
        assert!(left.loc.x < part.loc.x && part.loc.x < right.loc.x);
        let back = first.redirect(left, Some(turn));
        assert_eq!(back.at(turn), part);
        assert_eq!(back.at(turn + duration), left);
        assert_eq!(first.redirect(left, None).at(turn), left);
        assert_eq!(first.at(start + duration), right);
    }

    #[test]
    fn a_closed_window_shrinks_and_fades_away() {
        assert_eq!(leaving(0.0), Look::STILL);
        let end = leaving(1.0);
        assert!(end.opacity < 0.001);
        assert!(end.scale < 1.0 && end.scale > 0.85);
    }

    #[test]
    fn nothing_moves_when_animations_are_off() {
        let mut still = Animations::enabled(false);
        assert_eq!(still.begin(motion::ENTER), None);
        still.slide(true, 0);
        assert!(still.departing().is_none());
        assert!(!still.moving());
        assert_eq!(still.window(None), Look::STILL);
    }
}
