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
    if x == 0.0 || x == 1.0 {
        return x;
    }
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

    pub fn entrance(since: Option<Instant>, at: Instant) -> Look {
        since
            .and_then(|since| progress(since, at, motion::ENTER))
            .map_or(Self::STILL, Self::appearing)
    }

    /// The window rises a little as it grows into place.
    pub fn lift(self) -> f64 {
        8.0 * (1.0 - self.scale) / (1.0 - APPEAR_FROM)
    }

    pub fn appearing(progress: f64) -> Look {
        Look {
            // Make the content legible before the last few pixels settle.
            opacity: (progress * (1.4 - 0.4 * progress)) as f32,
            scale: APPEAR_FROM + (1.0 - APPEAR_FROM) * progress,
            shift: 0.0,
        }
    }
}

pub fn sheet_offset(bottom: bool) -> i32 {
    if bottom { 7 } else { -7 }
}

/// A short movement from the edge. The panel and its blur share a single
/// sample of the clock. Input stays in the final position throughout.
pub fn sheet(since: Option<Instant>, now: Instant, bottom: bool) -> (f32, i32) {
    let fraction = since
        .and_then(|start| progress(start, now, motion::ENTER))
        .unwrap_or(1.0);
    let distance = f64::from(sheet_offset(bottom));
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
    Look::appearing(1.0 - done)
}

/// A workspace on its way in.
#[derive(Clone, Copy)]
struct Slide {
    previous: u64,
    since: Instant,
    /// 1 when it comes from the right, -1 from the left.
    from: f64,
    start: f64,
}

impl Slide {
    fn new(old: Option<Self>, since: Instant, previous: u64, next: u64, forward: bool) -> Self {
        let from = if forward { 1.0 } else { -1.0 };
        // Reversing before arrival swaps the two roles. Match both position
        // and opacity, even after several reversals or workspace renumbering.
        let start = old
            .filter(|s| s.previous == next && s.from == -from)
            .and_then(|s| s.amount(since))
            .map_or(0.0, |done| 1.0 - done);
        Self {
            previous,
            since,
            from,
            start,
        }
    }

    fn amount(self, now: Instant) -> Option<f64> {
        progress(self.since, now, motion::PANEL).map(|done| self.start + (1.0 - self.start) * done)
    }
}

/// A single sample for every output in this draw, including capture and
/// translucent strips. Input handlers still read the live clock.
#[derive(Clone, Copy)]
pub struct FrameMotion {
    pub at: Instant,
    pub departing: Option<(u64, Look)>,
    arriving: Look,
    pub wallpaper: Option<f32>,
}

impl FrameMotion {
    fn sample(at: Instant, slide: Option<Slide>, wallpaper: Option<Instant>) -> Self {
        let mut frame = Self {
            at,
            departing: None,
            arriving: Look::STILL,
            wallpaper: wallpaper
                .and_then(|since| progress(since, at, motion::PANEL))
                .map(|t| t as f32),
        };
        if let Some(slide) = slide
            && let Some(done) = slide.amount(at)
        {
            let distance = slide.from * SLIDE_FROM;
            frame.arriving.shift = distance * (1.0 - done);
            frame.arriving.opacity = done as f32;
            frame.departing = Some((
                slide.previous,
                Look {
                    shift: -distance * done,
                    opacity: (1.0 - done) as f32,
                    ..Look::STILL
                },
            ));
        }
        frame
    }

    pub fn window(self, since: Option<Instant>) -> Look {
        let mut look = Look::entrance(since, self.at);
        look.opacity *= self.arriving.opacity;
        look.shift = self.arriving.shift;
        look
    }

    pub fn view_opacity(self, since: Option<Instant>) -> f32 {
        since
            .and_then(|since| progress(since, self.at, motion::STATE))
            .unwrap_or(1.0) as f32
    }
}

pub struct Animations {
    pub frame: FrameMotion,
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
            frame: FrameMotion::sample(Instant::now(), None, None),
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

    pub fn slide(&mut self, forward: bool, previous: u64, next: u64) {
        self.slide = self
            .begin(motion::PANEL)
            .map(|since| Slide::new(self.slide, since, previous, next, forward));
    }

    pub fn sliding(&self) -> bool {
        self.slide
            .is_some_and(|s| s.amount(Instant::now()).is_some())
    }

    pub fn sample(&mut self, at: Instant, wallpaper: Option<Instant>) {
        self.frame = FrameMotion::sample(at, self.slide, wallpaper);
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
    fn entrances_rise_into_place_and_reduced_motion_is_still() {
        let start = Instant::now();
        assert_eq!(Look::entrance(None, start).lift(), 0.0);
        let mut last = Look::entrance(Some(start), start);
        assert_eq!(last.lift(), 8.0);
        for ms in 1..=250 {
            let frame = Look::entrance(Some(start), start + Duration::from_millis(ms));
            assert!(frame.lift() <= last.lift() && frame.lift() >= 0.0);
            assert!(frame.opacity >= last.opacity && frame.scale >= last.scale);
            last = frame;
        }
        assert_eq!(last, Look::STILL);
    }

    #[test]
    fn a_closed_window_shrinks_and_fades_away() {
        assert_eq!(leaving(0.0), Look::STILL);
        let end = leaving(1.0);
        assert!(end.opacity < 0.001);
        assert!(end.scale < 1.0 && end.scale > 0.85);
    }

    #[test]
    fn one_sample_keeps_layers_and_both_workspaces_in_step() {
        let start = Instant::now();
        let length = Duration::from_millis(motion::PANEL.duration_ms.into());
        let slide = Slide::new(None, start, 8, 24, true);
        for hz in [60, 90, 120, 144, 240] {
            let mut last = 0.0;
            for step in 0..=hz {
                let elapsed = Duration::from_secs_f64(f64::from(step) / f64::from(hz));
                let frame = FrameMotion::sample(start + elapsed, Some(slide), Some(start));
                let incoming = frame.window(None);
                assert!(incoming.opacity >= last);
                last = incoming.opacity;
                if elapsed >= length {
                    assert_eq!(incoming, Look::STILL);
                    assert!(frame.departing.is_none() && frame.wallpaper.is_none());
                    break;
                }
                let (key, outgoing) = frame.departing.unwrap();
                assert_eq!(key, 8);
                assert_eq!(frame.wallpaper, Some(incoming.opacity));
                assert!((incoming.opacity + outgoing.opacity - 1.0).abs() < 1e-6);
                assert!((incoming.shift - outgoing.shift - SLIDE_FROM).abs() < 1e-12);
                assert_eq!(frame.window(Some(start)).shift, incoming.shift);
            }
            assert_eq!(last, 1.0);
        }
    }

    #[test]
    fn reversing_twice_keeps_each_workspace_where_it_was() {
        let start = Instant::now();
        let gap = Duration::from_millis(u64::from(motion::PANEL.duration_ms) / 5);
        let mut slide = Slide::new(None, start, 41, 90, true);
        for (now, previous, next, forward) in [
            (start + gap, 90, 41, false),
            (start + gap * 2, 41, 90, true),
        ] {
            let before = FrameMotion::sample(now, Some(slide), None);
            slide = Slide::new(Some(slide), now, previous, next, forward);
            let after = FrameMotion::sample(now, Some(slide), None);
            for (a, b) in [
                (before.arriving, after.departing.unwrap().1),
                (before.departing.unwrap().1, after.arriving),
            ] {
                assert!((a.shift - b.shift).abs() < 1e-12);
                assert_eq!(a.opacity, b.opacity);
            }
        }
        let other = Slide::new(Some(slide), start + gap * 3, 90, 12, false);
        assert_eq!(other.start, 0.0);
        let late = Slide::new(Some(slide), start + gap * 10, 90, 41, false);
        assert_eq!(late.start, 0.0);
    }

    #[test]
    fn nothing_moves_when_animations_are_off() {
        let mut still = Animations::enabled(false);
        assert_eq!(still.begin(motion::ENTER), None);
        still.slide(true, 0, 1);
        still.sample(Instant::now(), None);
        assert!(still.frame.departing.is_none());
        assert!(!still.moving());
        assert_eq!(still.frame.window(None), Look::STILL);
    }
}
