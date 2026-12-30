// SPDX-License-Identifier: GPL-3.0-or-later
//! One session clock shared by the user's outputs. Only the tile's placement
//! belongs to the layout. No laps, timestamps or running state go to disk.
use super::*;
use std::time::Duration;

#[derive(Default)]
pub struct Stopwatch {
    started: Option<Instant>,
    accumulated: Duration,
    count: u64,
    laps: VecDeque<(Duration, Duration)>,
}

impl Stopwatch {
    pub fn running(&self) -> bool {
        self.started.is_some()
    }

    fn elapsed(&self, now: Instant) -> Duration {
        self.accumulated
            + self
                .started
                .map_or(Duration::ZERO, |start| now.saturating_duration_since(start))
    }

    fn toggle(&mut self, now: Instant) {
        if self.running() {
            self.accumulated = self.elapsed(now);
            self.started = None;
        } else {
            self.started = Some(now);
        }
    }

    fn lap(&mut self, now: Instant) {
        let total = self.elapsed(now);
        let last = self.laps.front().map_or(Duration::ZERO, |&(_, t)| t);
        if !self.running() || total <= last {
            return;
        }
        self.count += 1;
        self.laps.push_front((total - last, total));
        self.laps.truncate(6);
    }

    pub(super) fn display(&self, now: Instant) -> String {
        clock(self.elapsed(now))
    }
}

fn clock(elapsed: Duration) -> String {
    let s = elapsed.as_secs();
    if s < 3600 {
        format!("{:02}:{:02}", s / 60, s % 60)
    } else {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    }
}

pub(super) fn show(ui: &Ui, palette: &Palette, r: Rect, watch: &mut Stopwatch, now: Instant) {
    let p = ui.painter();
    let ink = color(palette.text_primary);
    let muted = color(palette.text_secondary);
    let accent = color(palette.accent_text);
    let primary = Rect::from_center_size(r.right_top() + vec2(-36., 39.), vec2(44., 44.));
    let secondary = Rect::from_center_size(primary.center() - vec2(64., 0.), vec2(72., 32.));
    let active = watch.running();
    let can_reset = !watch.accumulated.is_zero();
    if hit(ui, palette, primary, "stopwatch-toggle") {
        watch.toggle(now);
        ui.ctx().request_repaint();
    } else if (active || can_reset) && hit(ui, palette, secondary, "stopwatch-action") {
        if active {
            watch.lap(now);
        } else {
            *watch = Stopwatch::default();
        }
        ui.ctx().request_repaint();
    }
    let time = watch.display(now);
    let left = r.left() + 16.;
    label(ui, pos2(left, r.top() + 19.), "Cronómetro", 13., muted);
    let space = secondary.left() - left - 5.;
    let large = time.len() <= 5 || space > 152.;
    tiles::line(
        ui,
        pos2(left, r.top() + 49.),
        space,
        &time,
        if large { 30. } else { 20. },
        ink,
    );

    p.circle_filled(primary.center(), 22., color(palette.accent_subtle));
    let glyph = if active { signs::PAUSE } else { signs::PLAY };
    glyph.paint(ui, primary.shrink(10.), palette.accent_text);
    if active || can_reset {
        p.rect_filled(secondary, 16., color(palette.control_bg_pressed));
        p.text(
            secondary.center(),
            Align2::CENTER_CENTER,
            if active { "Vuelta" } else { "Reiniciar" },
            FontId::proportional(12.),
            ink,
        );
    }

    let rows = ((r.height() - 80.) / 24.).floor() as usize;
    if rows == 0 {
        return;
    }
    if watch.laps.is_empty() {
        let hint = if active {
            "Pulsa Vuelta para marcar un parcial"
        } else if can_reset {
            "En pausa"
        } else {
            "Inicia para registrar vueltas"
        };
        tiles::line(
            ui,
            pos2(left, r.top() + 86.),
            r.width() - 32.,
            hint,
            12.,
            muted,
        );
        return;
    }
    for (i, &(lap, total)) in watch.laps.iter().take(rows).enumerate() {
        let y = r.top() + 86. + i as f32 * 24.;
        let tint = if i == 0 { accent } else { muted };
        let split = |duration: Duration| {
            format!("{}.{:02}", clock(duration), duration.subsec_millis() / 10)
        };
        let last = r.right() - 18.;
        let mid = last - (r.width() * 0.35).min(130.);
        let title = format!("Vuelta {}", watch.count - i as u64);
        tiles::line(ui, pos2(left, y), mid - left - 78., &title, 12., tint);
        for (x, value, ink) in [(mid, lap, ink), (last, total, muted)] {
            p.text(
                pos2(x, y),
                Align2::RIGHT_CENTER,
                split(value),
                FontId::proportional(12.),
                ink,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn laps_exclude_pauses_and_survive_missing_frames() {
        let at = Instant::now();
        let mut w = Stopwatch::default();
        w.lap(at);
        w.toggle(at);
        w.lap(at);
        assert!(w.laps.is_empty());
        w.lap(at + Duration::from_millis(1425));
        w.toggle(at + Duration::from_secs(2));
        w.lap(at + Duration::from_secs(42));
        assert_eq!(w.display(at + Duration::from_secs(90)), "00:02");
        w.toggle(at + Duration::from_secs(100));
        w.lap(at + Duration::from_secs(101));
        let expected = (Duration::from_millis(1575), Duration::from_secs(3));
        assert_eq!(w.laps[0], expected);
        for i in 102..112 {
            w.lap(at + Duration::from_secs(i));
        }
        assert_eq!(w.laps.len(), 6);
        assert_eq!(w.count, 12);
        assert_eq!(w.laps[0].0, Duration::from_secs(1));
        assert_eq!(w.display(at + Duration::from_secs(3699)), "1:00:01");
    }

    #[test]
    fn stopwatch_clicks_are_independent_from_focus_and_only_layout_is_saved() {
        let click = super::super::tests::screen(688.);
        let mut board = Board::default();
        board.layout.order = vec![Kind::Stopwatch];
        let saved = board.layout.encode();
        assert_eq!(click(&mut board, 296., 177.), None);
        assert!(board.stopwatch.running());
        assert!(!board.focus.running());
        board.stopwatch.accumulated = Duration::from_secs(15);
        click(&mut board, 232., 177.);
        assert_eq!(board.stopwatch.count, 1);
        click(&mut board, 296., 177.);
        assert!(!board.stopwatch.running());
        assert_eq!(board.layout.encode(), saved);
        assert_eq!(Layout::parse(&saved), board.layout);
        click(&mut board, 232., 177.);
        assert_eq!(board.stopwatch.count, 0);
        assert_eq!(board.stopwatch.display(Instant::now()), "00:00");
    }
}
