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
/// Travel in the overview grid, as a fraction of screen width.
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

    /// In the full desktop use separate, readable pages instead of laying
    /// translucent text over text. Leave a slim gutter between neighbours;
    /// only the last sliver fades as it crosses the edge of the display.
    fn page(self) -> Self {
        let edge = (self.opacity * 6.).min(1.);
        Self {
            shift: self.shift / SLIDE_FROM * (1. + 1. / 64.),
            opacity: edge * edge * (3. - 2. * edge),
            ..self
        }
    }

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

/// During a drag the target is parked, including on the way back. Only a
/// confirmed switch exchanges the roles of the two sets of surfaces.
#[derive(Clone, Copy, PartialEq)]
enum SlidePhase {
    Drag,
    Return(Instant),
    Switch(Instant),
}

#[derive(Clone, Copy, PartialEq)]
struct Slide {
    previous: u64,
    phase: SlidePhase,
    parked_in_front: bool,
    /// 1 when it comes from the right, -1 from the left.
    from: f64,
    /// Visible fraction of the live workspace at the start of this phase.
    start: f64,
}

impl Slide {
    fn new(old: Option<Self>, since: Instant, previous: u64, next: u64, forward: bool) -> Self {
        let from = if forward { 1.0 } else { -1.0 };
        // Reversing before arrival swaps the two roles. Match both position
        // and opacity, even after several reversals or workspace renumbering.
        let (start, parked_in_front) = old
            .filter(|s| s.previous == next && s.from == -from)
            .and_then(|s| Some((1.0 - s.amount(since)?, !s.parked_in_front)))
            .unwrap_or((0.0, false));
        Self {
            previous,
            phase: SlidePhase::Switch(since),
            parked_in_front,
            from,
            start,
        }
    }

    fn playback(self) -> Option<(Instant, Transition)> {
        let since = match self.phase {
            SlidePhase::Drag => return None,
            SlidePhase::Return(since) | SlidePhase::Switch(since) => since,
        };
        // A short remaining distance only needs a brief settle. A complete
        // keyboard switch still runs for exactly one panel transition.
        let mut how = motion::PANEL;
        let span = how.duration_ms - motion::FEEDBACK.duration_ms;
        how.duration_ms -= (f64::from(span) * self.start).round() as u32;
        Some((since, how))
    }

    fn amount(self, now: Instant) -> Option<f64> {
        let Some((since, how)) = self.playback() else {
            return Some(self.start);
        };
        progress(since, now, how).map(|done| self.start + (1.0 - self.start) * done)
    }
}

/// A single sample for every output in this draw, including capture and
/// translucent strips. Input handlers still read the live clock.
#[derive(Clone, Copy)]
pub struct FrameMotion {
    pub at: Instant,
    pub departing: Option<(u64, Look)>,
    travel: f64,
    parked_in_front: bool,
    arriving: Look,
    pub wallpaper: Option<f32>,
}

impl FrameMotion {
    fn sample(at: Instant, slide: Option<Slide>, wallpaper: Option<Instant>) -> Self {
        let mut frame = Self {
            at,
            departing: None,
            travel: 0.,
            parked_in_front: false,
            arriving: Look::STILL,
            wallpaper: wallpaper
                .and_then(|since| progress(since, at, motion::PANEL))
                .map(|t| t as f32),
        };
        if let Some(slide) = slide
            && let Some(done) = slide.amount(at)
        {
            let distance = slide.from * SLIDE_FROM;
            frame.parked_in_front = slide.parked_in_front;
            frame.travel = 1. - done;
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

    /// The parked workspace and its visible fraction in this exact draw.
    /// This is the target during a drag and the origin after a switch.
    pub fn workspace_progress(&self) -> Option<(u64, f64)> {
        self.departing.map(|(key, _)| (key, self.travel))
    }

    /// Preserve compositing order where translucent workspaces overlap,
    /// even when the parked and live surfaces exchange roles.
    pub fn parked_in_front(&self) -> bool {
        self.parked_in_front
    }

    /// Project the sampled transition once per draw, independently of the
    /// number of monitors and windows. Keep travel separate from opacity.
    pub fn for_desktop(mut self) -> Self {
        if let Some((_, look)) = self.departing.as_mut() {
            *look = look.page();
            self.arriving = self.arriving.page();
        }
        self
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
    /// Deadline of animations other than the independently interruptible slide.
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
            .enabled
            .then(|| Slide::new(self.slide, Instant::now(), previous, next, forward))
            .filter(|s| s.start < 1.0);
    }

    /// Follow the finger without running a timer. The live workspace slides
    /// out, so committing is an ordinary reversal with both looks preserved.
    /// Returns whether input needs to request a draw.
    pub fn preview_workspace(&mut self, target_key: u64, forward: bool, progress: f64) -> bool {
        if !self.enabled || !progress.is_finite() || progress <= 0.0 {
            return self.clear_workspace_preview();
        }
        let slide = Slide {
            previous: target_key,
            phase: SlidePhase::Drag,
            parked_in_front: true,
            from: if forward { -1.0 } else { 1.0 },
            start: 1.0 - progress.min(1.0),
        };
        if self.slide == Some(slide) {
            return false;
        }
        self.slide = Some(slide);
        true
    }

    /// Continue smoothly back to the live workspace without switching focus.
    pub fn cancel_workspace_preview(&mut self) -> bool {
        if let Some(slide) = &mut self.slide
            && slide.phase == SlidePhase::Drag
        {
            slide.phase = SlidePhase::Return(Instant::now());
            return true;
        }
        false
    }

    /// Invalidate a drag or its return without disturbing a confirmed switch.
    pub fn clear_workspace_preview(&mut self) -> bool {
        self.slide
            .take_if(|slide| !matches!(slide.phase, SlidePhase::Switch(_)))
            .is_some()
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
        self.moving_at(Instant::now())
    }

    fn moving_at(&mut self, now: Instant) -> bool {
        // Request the last frame before dropping each expired timer. A drag
        // stays sampled, but cannot keep an otherwise idle display awake.
        let playback = self.slide.and_then(Slide::playback);
        let due = self.until.is_some() || playback.is_some();
        if self.until.is_some_and(|end| now >= end) {
            self.until = None;
        }
        if let Some((since, how)) = playback
            && now.saturating_duration_since(since) >= Duration::from_millis(how.duration_ms.into())
        {
            self.slide = None;
        }
        due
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
            assert_ne!(before.parked_in_front(), after.parked_in_front());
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
    fn a_drag_tracks_the_finger_and_can_rest_without_a_frame_timer() {
        let mut motion = Animations::enabled(true);
        motion.slide(true, 30, 70);
        let start = motion.begin(motion::ENTER).unwrap();
        let later = start + Duration::from_secs(2);
        assert!(motion.preview_workspace(30, false, 0.5));
        assert!(!motion.preview_workspace(30, false, 0.5));
        assert!(motion.sliding());
        assert!(motion.moving_at(later)); // Last frame of the unrelated entrance.
        assert!(!motion.moving_at(later));
        for p in [0.75, 0.25, 0.5, 1.0] {
            assert!(motion.preview_workspace(30, false, p));
            motion.sample(later, None);
            assert_eq!(motion.frame.workspace_progress(), Some((30, p)));
            let live = motion.frame.window(None);
            let parked = motion.frame.departing.unwrap().1;
            assert_eq!(live.shift, SLIDE_FROM * p);
            assert_eq!(parked.shift, -SLIDE_FROM * (1.0 - p));
            assert_eq!(live.opacity + parked.opacity, 1.0);
            assert!(!motion.moving_at(later));
        }
        assert!(motion.preview_workspace(30, false, 0.0));
        motion.sample(later, None);
        assert_eq!(motion.frame.window(None), Look::STILL);
        assert_eq!(motion.frame.workspace_progress(), None);
    }

    #[test]
    fn desktop_pages_never_overlap_or_dim_a_half_visible_document() {
        let mut motion = Animations::enabled(true);
        for p in [0.01, 0.25, 0.5, 0.74, 0.99] {
            motion.preview_workspace(9, true, p);
            motion.sample(Instant::now(), None);
            let desktop = motion.frame.for_desktop();
            assert_eq!(
                desktop.workspace_progress(),
                motion.frame.workspace_progress()
            );
            let live = desktop.window(None);
            let next = desktop.departing.unwrap().1;
            assert!(next.shift - live.shift > 1.);
            if (0.25..=0.75).contains(&p) {
                assert_eq!((live.opacity, next.opacity), (1., 1.));
            }
        }
        let now = Instant::now();
        let frame = FrameMotion::sample(now, None, None);
        assert_eq!(
            frame.for_desktop().window(Some(now)),
            Look::entrance(Some(now), now)
        );
    }

    #[test]
    fn releasing_a_drag_preserves_both_looks_and_settles_once() {
        for (forward, commit) in [(true, true), (true, false), (false, true), (false, false)] {
            for p in [0.04, 0.5, 0.81] {
                let mut motion = Animations::enabled(true);
                assert!(motion.preview_workspace(41, forward, p));
                motion.sample(Instant::now(), None);
                let before = motion.frame;
                assert!(before.parked_in_front());
                if commit {
                    motion.slide(forward, 25, 41);
                } else {
                    assert!(motion.cancel_workspace_preview());
                }
                assert!(!motion.cancel_workspace_preview());
                let (since, how) = motion.slide.unwrap().playback().unwrap();
                let length = Duration::from_millis(how.duration_ms.into());
                motion.sample(since, None);
                assert_eq!(motion.frame.parked_in_front(), !commit);
                let live = before.window(None);
                let parked = before.departing.unwrap().1;
                let (a, b) = if commit {
                    (parked, live)
                } else {
                    (live, parked)
                };
                assert_eq!(motion.frame.window(None), a);
                assert_eq!(
                    motion.frame.departing,
                    Some((if commit { 25 } else { 41 }, b))
                );
                let mut last = a;
                for step in 1..=20 {
                    let at = since + length * step / 20;
                    assert!(motion.moving_at(at));
                    motion.sample(at, None);
                    let next = motion.frame.window(None);
                    assert!(next.opacity >= last.opacity && next.shift.abs() <= last.shift.abs());
                    last = next;
                }
                assert_eq!(last, Look::STILL);
                assert_eq!(motion.frame.workspace_progress(), None);
                assert!(!motion.moving_at(since + length));
            }
        }
    }

    #[test]
    fn clearing_a_preview_can_interrupt_a_return_but_never_a_switch() {
        let mut motion = Animations::enabled(true);
        assert!(!motion.preview_workspace(2, true, f64::NAN));
        assert!(motion.preview_workspace(2, true, 0.6));
        assert!(motion.cancel_workspace_preview());
        assert!(motion.clear_workspace_preview());
        assert!(!motion.moving());
        assert!(motion.preview_workspace(2, true, 2.0));
        motion.slide(true, 1, 2);
        assert!(!motion.moving()); // Already at the destination.
        assert!(motion.preview_workspace(1, false, 0.7));
        motion.slide(false, 2, 8);
        assert!(!motion.clear_workspace_preview());
        assert_eq!(motion.slide.unwrap().start, 0.0);
        assert!(motion.moving());
    }

    #[test]
    fn nothing_moves_when_animations_are_off() {
        let mut still = Animations::enabled(false);
        assert_eq!(still.begin(motion::ENTER), None);
        assert!(!still.preview_workspace(1, true, 0.5));
        assert!(!still.cancel_workspace_preview());
        assert!(!still.sliding());
        still.slide(true, 0, 1);
        still.sample(Instant::now(), None);
        assert!(still.frame.departing.is_none());
        assert!(!still.moving());
        assert_eq!(still.frame.window(None), Look::STILL);
    }
}
