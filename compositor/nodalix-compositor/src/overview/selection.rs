// SPDX-License-Identifier: GPL-3.0-or-later
//! A selection lives only in the open overview, on the desktop it came from.

use std::{collections::HashMap, time::Instant};

use super::{Area, Carried, Layout};
use crate::{State, anim, render::Frame, windows::installer};
use nodalia_theme::{Palette, motion};
use smithay::utils::{Logical, Point};
use smithay::{backend::renderer::gles::GlesRenderer, desktop::Window, output::Output};

#[derive(Debug, Default)]
pub(super) struct Marks {
    // Holding the window also keeps its Smithay identity alive.
    members: HashMap<usize, Window>,
    notice: Option<Notice>,
    entered: Option<Instant>,
    delivered: Option<Delivery>,
}

#[derive(Debug)]
struct Delivery {
    key: u64,
    since: Instant,
    drag: Option<(Point<f64, Logical>, usize)>,
}

pub(super) fn settled(amount: Option<f64>, sliding: bool) -> bool {
    !sliding && amount.is_some_and(|v| v >= 0.99)
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Notice {
    Changed,
    Blocked,
    Missing,
}

impl Marks {
    pub(super) fn contains(&self, window: &Window) -> bool {
        self.members.contains_key(&window.id())
    }

    pub(super) fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub(super) fn visible(&self) -> bool {
        !self.is_empty() || self.notice.is_some()
    }
}

fn caption(
    count: usize,
    notice: Option<Notice>,
    width: f64,
    onto: Option<usize>,
    active: usize,
) -> String {
    if let Some(notice) = notice {
        return match notice {
            Notice::Changed => "La selección ha cambiado · Vuelve a marcar las ventanas",
            Notice::Blocked => "Movimiento bloqueado · Incluye los diálogos y sus ventanas",
            Notice::Missing => "Ese escritorio ya no está disponible",
        }
        .to_owned();
    }
    let label = if count == 1 {
        "1 ventana".to_owned()
    } else {
        format!("{count} ventanas")
    };
    match onto {
        Some(i) if i == active => format!("{label} · Escritorio actual"),
        Some(i) => format!("{label} → Escritorio {}", i + 1),
        None if width >= 432. => {
            format!("{label}   ·   Mayús + 1–9 para mover   ·   Esc para desmarcar")
        }
        None if width >= 275. => format!("{label}   ·   Mayús + 1–9 para mover"),
        None => label,
    }
}

fn toggle<T>(set: &mut HashMap<usize, T>, id: usize, item: T) {
    if set.remove(&id).is_none() {
        set.insert(id, item);
    }
}

fn same_destination(before: &[u64], index: usize, now: Option<u64>) -> bool {
    now.is_some() && before.get(index).copied() == now
}

impl State {
    fn marks_changed(&mut self) {
        let marks = &mut self.overview.marks;
        marks.notice = None;
        marks.delivered = None;
        marks.entered = self.animations.begin(motion::FEEDBACK);
        self.queue_redraw();
    }

    pub(super) fn toggle_mark(&mut self) {
        if let Some(window) = self.selected_window().filter(|w| !installer(w)) {
            toggle(&mut self.overview.marks.members, window.id(), window);
            self.marks_changed();
        }
    }

    pub(super) fn mark_all(&mut self) {
        self.overview.marks.members = self
            .space
            .elements()
            .filter(|window| !installer(window))
            .map(|w| (w.id(), w.clone()))
            .collect();
        self.marks_changed();
    }

    /// Closing or minimising part of a group must not redirect a held drag
    /// or silently turn its next shortcut into a single-window action.
    pub(crate) fn forget_overview_mark(&mut self, window: &Window) {
        if self.overview.marks.members.remove(&window.id()).is_some() {
            self.overview.carried = None;
            self.overview.marks.notice = Some(Notice::Changed);
            self.queue_redraw();
        }
    }

    fn selection_notice(&mut self, notice: Notice) {
        self.overview.marks.notice = Some(notice);
        self.queue_redraw();
    }

    pub(super) fn reject_move(&mut self) {
        self.selection_notice(Notice::Blocked);
    }

    pub(super) fn send_marked(&mut self, to: usize) {
        let marks = &self.overview.marks;
        if marks.notice == Some(Notice::Changed) || to == self.workspaces.active() {
            return;
        }
        let Some(key) = self.workspaces.key_at(to) else {
            self.selection_notice(Notice::Missing);
            return;
        };
        let windows: Vec<_> = if marks.is_empty() {
            self.selected_window().into_iter().collect()
        } else {
            marks.members.values().cloned().collect()
        };
        if windows.is_empty() {
            return;
        }
        if self.send_overview_group(&windows, to) {
            // The empty desktop may just have created another slot. Find
            // the landing animation by stable key in the new strip.
            self.overview.marks.delivered =
                self.animations.begin(motion::PANEL).map(|since| Delivery {
                    key,
                    since,
                    drag: None,
                });
        } else {
            self.reject_move();
        }
    }

    pub(super) fn overview_drop(
        &mut self,
        carried: &Carried,
        output: &Output,
        onto: Option<usize>,
    ) {
        let grouped = self.overview.marks.contains(&carried.window);
        let Some(to) = onto.filter(|&i| i != self.workspaces.active()) else {
            // Group transfers preserve the placement of each window on its
            // monitor. Outside the strip only a single drag changes monitor.
            if !grouped {
                self.move_to_output(&carried.window, output);
            }
            return;
        };
        if !same_destination(&carried.desktops, to, self.workspaces.key_at(to)) {
            self.selection_notice(Notice::Missing);
            return;
        }
        if grouped {
            let count = self.overview.marks.members.len();
            self.overview.marks.delivered = None;
            self.send_marked(to);
            if let Some(delivered) = &mut self.overview.marks.delivered {
                delivered.drag = Some((carried.at, count));
            }
        } else if self.can_send_overview_group(std::slice::from_ref(&carried.window), to) {
            self.move_to_output(&carried.window, output);
            self.send_to_workspace(&carried.window, to);
        } else {
            self.reject_move();
        }
    }
}

pub(super) struct Badges<'a> {
    pub state: &'a State,
    pub output: &'a Output,
    pub palette: &'a Palette,
}

impl Badges<'_> {
    pub(super) fn dot(
        &self,
        renderer: &mut GlesRenderer,
        at: Area,
        alpha: f64,
        elements: &mut Vec<Frame>,
    ) {
        let (output, palette) = (self.output, self.palette);
        let badge = |d: f64| {
            Area::new(
                (at.loc.x + 19. - d / 2., at.loc.y + 19. - d / 2.).into(),
                (d, d).into(),
            )
        };
        elements.extend(self.state.card_picture(
            renderer,
            output,
            badge(12.),
            6.,
            palette.accent_default,
            alpha,
        ));
        elements.extend(self.state.card_picture(
            renderer,
            output,
            badge(16.),
            8.,
            palette.text_primary,
            alpha,
        ));
        elements.extend(self.state.card_picture(
            renderer,
            output,
            badge(20.),
            10.,
            palette.surface_panel,
            alpha,
        ));
    }

    pub(super) fn small(
        &self,
        renderer: &mut GlesRenderer,
        at: Area,
        alpha: f64,
        elements: &mut Vec<Frame>,
    ) {
        let color = self.palette.accent_default;
        let size = at.size.w.min(20.);
        let bar = Area::new(
            (at.loc.x + (at.size.w - size) / 2., at.loc.y - 3.).into(),
            (size, 3.).into(),
        );
        elements.extend(
            self.state
                .card_picture(renderer, self.output, bar, 1.5, color, alpha),
        );
    }

    pub(super) fn labels(
        &self,
        renderer: &mut GlesRenderer,
        layout: &Layout,
        alpha: f64,
        onto: Option<usize>,
        elements: &mut Vec<Frame>,
    ) {
        // The labels ease into view after the strip. Only opacity changes,
        // keeping glyphs and rounded backgrounds reusable for the whole motion.
        let alpha = ((alpha - 0.60) / 0.40).clamp(0., 1.);
        if alpha <= 0. {
            return;
        }
        let marks = &self.state.overview.marks;
        let (output, palette) = (self.output, self.palette);
        let active = self.state.workspaces.active();
        let now = self.state.animations.frame.at;
        let landing = marks.delivered.as_ref().and_then(|d| {
            let progress = anim::progress(d.since, now, motion::PANEL)?;
            Some((self.state.workspaces.index_for_key(d.key)?, progress))
        });
        // Carry only a count, never an extra copy of each client's buffers.
        let moving = self
            .state
            .overview
            .carried
            .as_ref()
            .filter(|c| c.moved && marks.members.len() > 1 && marks.contains(&c.window))
            .map(|c| (c.at, marks.members.len(), None));
        let released = landing.and_then(|(index, progress)| {
            let (at, count) = marks.delivered.as_ref()?.drag?;
            (count > 1).then_some((at, count, Some((*layout.spaces.get(index)?, progress))))
        });
        if let Some((at, count, target)) = moving.or(released)
            && let Some((area, opacity)) = count_badge(layout.screen, at, target)
        {
            elements.extend(self.state.name_picture(
                renderer,
                output,
                &count.to_string(),
                area,
                palette.text_on_accent,
                alpha * opacity,
            ));
            elements.extend(self.state.card_picture(
                renderer,
                output,
                area,
                13.,
                palette.accent_default,
                alpha * opacity,
            ));
        }
        for (i, small) in layout.spaces.iter().enumerate() {
            let Some(mut region) = number_area(*small, i) else {
                continue;
            };
            let mut selected = onto.unwrap_or(active) == i;
            if let Some((index, t)) = landing
                && i == index
            {
                region.loc.y -= 4. * (std::f64::consts::PI * t).sin();
                selected = true;
            }
            let (ink, bg) = if selected {
                (palette.text_on_accent, palette.accent_default)
            } else {
                (palette.text_primary, palette.surface_panel)
            };
            let value;
            let number = if let Some(text) = ["1", "2", "3", "4", "5", "6", "7", "8", "9"].get(i) {
                *text
            } else {
                value = (i + 1).to_string();
                &value
            };
            elements.extend(
                self.state
                    .name_picture(renderer, output, number, region, ink, alpha),
            );
            elements.extend(
                self.state
                    .card_picture(renderer, output, region, 7., bg, alpha),
            );
        }
        if !marks.visible() {
            return;
        }
        let Some(first) = layout.spaces.first() else {
            return;
        };
        let screen = layout.screen;
        let width = (screen.size.w - 28.).min(432.);
        if width < 70. {
            return;
        }
        let text = caption(marks.members.len(), marks.notice, width, onto, active);
        let t = marks
            .entered
            .and_then(|at| anim::progress(at, now, motion::FEEDBACK))
            .unwrap_or(1.);
        let region = Area::new(
            (
                screen.loc.x + (screen.size.w - width) / 2.,
                first.loc.y + first.size.h + 7.,
            )
                .into(),
            (width, 17.).into(),
        );
        let shown = alpha * (0.6 + 0.4 * t);
        elements.extend(self.state.name_picture(
            renderer,
            output,
            &text,
            region,
            palette.text_primary,
            shown,
        ));
        elements.extend(self.state.card_picture(
            renderer,
            output,
            region,
            8.5,
            palette.surface_panel,
            shown,
        ));
    }
}

// Use a single fixed-size layer. Even during a fast drag on a scaled
// monitor, the count only moves and fades, so its texture can be reused.
fn count_badge(
    screen: Area,
    at: Point<f64, Logical>,
    target: Option<(Area, f64)>,
) -> Option<(Area, f64)> {
    if !screen.contains(at) || screen.size.w < 46. || screen.size.h < 36. {
        return None;
    }
    let (point, opacity) = if let Some((dest, t)) = target {
        let center = dest.loc + Point::<f64, Logical>::from((dest.size.w / 2., dest.size.h / 2.));
        (at + (center - at).upscale(t), 1. - t * t)
    } else {
        (at, 1.)
    };
    let offset = target.map_or(1., |(_, t)| 1. - t);
    let x =
        (point.x + 32. * offset - 18.).clamp(screen.loc.x + 5., screen.loc.x + screen.size.w - 41.);
    let y =
        (point.y - 23. * offset - 13.).clamp(screen.loc.y + 5., screen.loc.y + screen.size.h - 31.);
    Some((Area::new((x, y).into(), (36., 26.).into()), opacity))
}

// Leave the centre available for the empty desktop's add button.
fn number_area(space: Area, index: usize) -> Option<Area> {
    let width = if index < 9 { 22. } else { 30. };
    if space.size.w < (width + 20.) * 2. || space.size.h < 32. || index >= 99 {
        return None;
    }
    Some(Area::new(
        (space.loc.x + 5., space.loc.y + 5.).into(),
        (width, 22.).into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspaces::Workspaces;

    #[test]
    fn picking_never_targets_an_incoming_window_during_a_slide() {
        assert!(!settled(None, false));
        assert!(!settled(Some(0.7), false));
        assert!(!settled(Some(1.), true));
        assert!(settled(Some(1.), false));
    }

    #[test]
    fn the_drag_count_lands_continuously_in_one_output_and_fades_without_resizing() {
        let screen = Area::new((-1280., -50.).into(), (1280., 800.).into());
        let target = Area::new((-500., -24.).into(), (140., 75.).into());
        let at = (-5., 740.).into();
        let initial = count_badge(screen, at, None).unwrap();
        assert_eq!(count_badge(screen, at, Some((target, 0.))), Some(initial));
        for step in 0..=100 {
            let (rect, alpha) =
                count_badge(screen, at, Some((target, step as f64 / 100.))).unwrap();
            assert!(screen.contains_rect(rect));
            assert_eq!(rect.size, initial.0.size);
            assert!((0.0..=1.0).contains(&alpha));
            if step == 100 {
                assert!(target.contains_rect(rect));
                assert_eq!(alpha, 0.);
            }
        }
        assert!(count_badge(screen, (100., 0.).into(), None).is_none());
    }

    #[test]
    fn marks_toggle_independently_even_for_windows_with_identical_titles() {
        let mut marks = HashMap::new();
        for id in [42, 12, 31, 42] {
            toggle(&mut marks, id, "Proyecto");
        }
        assert_eq!(marks.len(), 2);
        assert!(marks.contains_key(&12) && marks.contains_key(&31));
        assert!(!marks.contains_key(&42));
    }

    #[test]
    fn a_reused_or_removed_slot_cannot_receive_a_drop() {
        let mut spaces = Workspaces::<i32>::default();
        spaces.tidy(true);
        spaces.switch(1, vec![1]);
        spaces.tidy(true);
        spaces.switch(2, vec![2]);
        spaces.tidy(true);
        let before: Vec<_> = (0..spaces.count())
            .filter_map(|n| spaces.key_at(n))
            .collect();
        assert!(same_destination(&before, 1, spaces.key_at(1)));
        spaces.retain(|&item| item != 2);
        spaces.tidy(true);
        assert!(!same_destination(&before, 1, spaces.key_at(1)));
        assert!(!same_destination(&before, 3, spaces.key_at(3)));
        assert!(!same_destination(&before, usize::MAX, None));
        assert!(same_destination(&before, 0, spaces.key_at(0)));
    }

    #[test]
    fn numbers_stay_inside_the_preview_and_leave_the_middle_for_the_add_button() {
        for w in [43., 84., 126., 300.] {
            for i in [0, 8, 9, 10, 98, 99] {
                let area = Area::new((-1250., -380.).into(), (w, w * 0.56).into());
                let Some(badge) = number_area(area, i) else {
                    assert!(w < 84. || i >= 99 || (w < 100. && i >= 9));
                    continue;
                };
                assert!(area.contains_rect(badge));
                assert!(badge.loc.x + badge.size.w <= area.loc.x + w / 2. - 14.);
                assert!(badge.loc.y - 4. >= area.loc.y);
            }
        }
    }

    #[test]
    fn destinations_and_refusals_are_explicit_even_with_a_short_caption() {
        assert_eq!(caption(1, None, 160., None, 0), "1 ventana");
        assert!(caption(3, None, 432., None, 0).contains("Mayús"));
        assert!(caption(2, None, 240., Some(2), 0).contains("Escritorio 3"));
        assert!(caption(2, None, 240., Some(1), 1).contains("actual"));
        for notice in [Notice::Blocked, Notice::Missing, Notice::Changed] {
            assert_eq!(
                caption(1, Some(notice), 432., Some(1), 0),
                caption(0, Some(notice), 432., None, 0)
            );
        }
    }
}
