// SPDX-License-Identifier: GPL-3.0-or-later
//! Alt+Tab: the windows in the order they were last used, small and named, while the key is
//! held. Letting it go brings the one marked.

use std::time::{Duration, Instant};

use nodalia_theme::{Accent, Mode, Transition, motion};
use smithay::{
    backend::renderer::gles::GlesRenderer,
    desktop::Window,
    input::keyboard::{Keysym, ModifiersState},
    output::Output,
    utils::{IsAlive, Logical, Point, Rectangle},
};

use crate::{State, binds::Modifier, render::Frame, windows::memory};

mod bring;
mod layout;
pub(crate) use layout::Wheel;
use layout::{Layout, after_removal};

type Area = Rectangle<f64, Logical>;

/// A quick tap goes to the last window without anything showing.
const WAIT: Duration = Duration::from_millis(90);
/// How long it takes to come once it does.
const FADE: f64 = 0.1;
/// Around the windows inside the card, and between them.
const PAD: f64 = 16.0;
const GAP: f64 = 8.0;
/// Around a window inside its own place.
const CELL: f64 = 10.0;
/// The height a window is shrunk to, and the narrowest and widest place it gets.
const THUMB: f64 = 140.0;
const NARROWEST: f64 = 120.0;
const WIDEST: f64 = 240.0;
/// The line with the name under it.
const NAME: f64 = 18.0;
/// The share of the screen's width the card may take.
const ROOM: f64 = 0.86;

/// A key while the switcher is up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Next,
    Previous,
    Up,
    Down,
    First,
    Last,
    PageUp,
    PageDown,
    Pick,
    BringHere,
    Cancel,
    CloseWindow,
}

impl Press {
    pub fn of(keysym: Keysym, shift: bool) -> Option<Self> {
        match keysym {
            Keysym::Tab | Keysym::ISO_Left_Tab if shift => Some(Press::Previous),
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Right => Some(Press::Next),
            Keysym::Left => Some(Press::Previous),
            Keysym::Up => Some(Press::Up),
            Keysym::Down => Some(Press::Down),
            Keysym::Page_Up => Some(Press::PageUp),
            Keysym::Page_Down => Some(Press::PageDown),
            Keysym::Home => Some(Press::First),
            Keysym::End => Some(Press::Last),
            Keysym::Return | Keysym::KP_Enter if shift => Some(Press::BringHere),
            Keysym::Return | Keysym::KP_Enter | Keysym::space => Some(Press::Pick),
            Keysym::Escape => Some(Press::Cancel),
            Keysym::q | Keysym::Q => Some(Press::CloseWindow),
            _ => None,
        }
    }
}

struct Open {
    windows: Vec<Window>,
    selected: usize,
    /// Resolve the selected window only once during the fade. A transfer
    /// always checks live state again, independently of this hint.
    caption: std::cell::OnceCell<String>,
    output: Output,
    layout: Layout,
    wheel: Wheel,
    /// The key that brought it up, which keeps it there while held.
    held: Modifier,
    since: Instant,
    animated: bool,
}

impl Open {
    fn select(&mut self, index: usize) {
        self.selected = index;
        self.caption.take();
    }
}

#[derive(Default)]
pub struct Switcher {
    open: Option<Open>,
    /// The windows, the last used first.
    recent: Vec<Window>,
}

/// Puts `item` first, where the last used one goes.
fn touch<T: PartialEq>(recent: &mut Vec<T>, item: T) {
    recent.retain(|other| *other != item);
    recent.insert(0, item);
}

/// What there is to choose from: the used ones in their order, and then the rest as given.
fn order<T: Eq + std::hash::Hash + Clone>(recent: &[T], there: &[T]) -> Vec<T> {
    let mut available: std::collections::HashSet<&T> = there.iter().collect();
    recent
        .iter()
        .chain(there)
        .filter(|item| available.remove(*item))
        .cloned()
        .collect()
}

/// Restrict just the switcher. A minimised window whose desktop has gone
/// remains reachable through the dock and the global switcher.
fn local_windows<'a, T: 'a>(
    active: u64,
    shown: impl Iterator<Item = &'a T>,
    minimized: impl Iterator<Item = (&'a T, Option<u64>)>,
) -> impl Iterator<Item = &'a T> {
    shown.chain(minimized.filter_map(move |(w, key)| (key == Some(active)).then_some(w)))
}

/// The next or the previous of `count`, going round.
fn step(selected: usize, count: usize, forward: bool) -> usize {
    if count == 0 {
        return 0;
    }
    let by = if forward { 1 } else { count - 1 };
    (selected + by) % count
}

/// The places of windows of these shapes, each a width for every unit of height, in rows no
/// wider than `room`; and how big the card around them is. All is measured from its corner.
fn arrange(shapes: &[f64], room: f64) -> (Vec<Area>, (f64, f64)) {
    let height = THUMB + NAME + CELL * 3.0;
    let widths: Vec<f64> = shapes
        .iter()
        .map(|shape| (THUMB * shape).clamp(NARROWEST, WIDEST) + CELL * 2.0)
        .collect();
    let mut rows: Vec<Vec<f64>> = Vec::new();
    let mut used = 0.0;
    for width in widths {
        match rows.last_mut() {
            Some(row) if used + GAP + width <= room - PAD * 2.0 => {
                used += GAP + width;
                row.push(width);
            }
            _ => {
                used = width;
                rows.push(vec![width]);
            }
        }
    }
    let length = |row: &[f64]| row.iter().sum::<f64>() + GAP * row.len().saturating_sub(1) as f64;
    let widest = rows.iter().map(|row| length(row)).fold(0.0, f64::max);
    let card = (
        widest + PAD * 2.0,
        height * rows.len() as f64 + GAP * rows.len().saturating_sub(1) as f64 + PAD * 2.0,
    );
    let mut places = Vec::new();
    for (number, row) in rows.iter().enumerate() {
        let mut x = PAD + (widest - length(row)) / 2.0;
        let y = PAD + number as f64 * (height + GAP);
        for &width in row {
            places.push(Area::new((x, y).into(), (width, height).into()));
            x += width + GAP;
        }
    }
    (places, card)
}

/// A window of `size` shrunk into the upper part of its place.
fn thumbnail(place: Area, size: (f64, f64)) -> Area {
    let (width, height) = (size.0.max(1.0), size.1.max(1.0));
    let available = (place.size.h - NAME - CELL * 3.0).clamp(1.0, THUMB);
    let factor = ((place.size.w - CELL * 2.0) / width)
        .min(available / height)
        .min(1.0);
    let small = (width * factor, height * factor);
    Area::new(
        (
            place.loc.x + (place.size.w - small.0) / 2.0,
            place.loc.y + CELL + (available - small.1) / 2.0,
        )
            .into(),
        small.into(),
    )
}

fn layout_for(screen: Area, windows: &[Window]) -> Option<Layout> {
    Layout::new(screen, windows.len(), |index| {
        let size = windows[index].geometry().size.to_f64();
        size.w / size.h.max(1.0)
    })
}

impl State {
    pub fn switcher_open(&self) -> bool {
        self.switcher.open.is_some()
    }

    /// Notes that a window has just been used.
    pub fn used(&mut self, window: &Window) {
        // A client appearing during selection may be a dialog of the marked window.
        if let Some(open) = &mut self.switcher.open {
            open.caption.take();
        }
        self.switcher.recent.retain(IsAlive::alive);
        touch(&mut self.switcher.recent, window.clone());
    }

    /// Every window there is, on any workspace, those on top first.
    pub fn all_windows(&self) -> Vec<Window> {
        let parked =
            (0..self.workspaces.count()).flat_map(|index| self.workspaces.get(index).iter().rev());
        self.space
            .elements()
            .rev()
            .chain(parked.chain(&self.minimized).map(|(window, _)| window))
            .filter(|window| window.alive())
            .cloned()
            .collect()
    }

    /// A press of the switching key: brings the switcher up, or moves along it.
    pub fn switch_windows(&mut self, forward: bool, held: Modifier) {
        if let Some(open) = &mut self.switcher.open {
            open.select(step(open.selected, open.windows.len(), forward));
            self.queue_redraw();
            return;
        }
        let there = if self.multitasking.prefs.current_workspace_only {
            local_windows(
                self.workspaces.key(),
                self.space.elements().rev(),
                self.minimized
                    .iter()
                    .map(|(w, _)| (w, memory(w, |m| m.minimized_on))),
            )
            .filter(|window| window.alive())
            .cloned()
            .collect()
        } else {
            self.all_windows()
        };
        let windows = order(&self.switcher.recent, &there);
        let output = self
            .focused_window()
            .and_then(|window| self.output_of(&window))
            .or_else(|| self.pointer_output())
            .or_else(|| self.space.outputs().next().cloned());
        let Some(output) = output.filter(|_| !windows.is_empty()) else {
            return;
        };
        let Some(layout) = self
            .space
            .output_geometry(&output)
            .and_then(|screen| layout_for(screen.to_f64(), &windows))
        else {
            return;
        };
        self.close_launcher();
        self.close_cards();
        self.close_overview();
        // With nothing in use, the first press marks the last one used.
        let at_first = self
            .focused_window()
            .is_some_and(|w| windows.first() == Some(&w));
        let selected = match (at_first, forward) {
            (true, _) => step(0, windows.len(), forward),
            (false, true) => 0,
            (false, false) => windows.len() - 1,
        };
        // Long enough to draw it from nothing to all there.
        let coming = Transition {
            duration_ms: (WAIT.as_millis() + 140) as u32,
            ..motion::PANEL
        };
        let animated = self.animations.begin(coming).is_some();
        self.switcher.open = Some(Open {
            windows,
            selected,
            caption: Default::default(),
            output,
            layout,
            wheel: Wheel::default(),
            held,
            since: Instant::now(),
            animated,
        });
        self.refresh_pointer();
        self.queue_redraw();
    }

    /// Forget a closing or hidden window without moving the mark to a different client.
    pub fn switcher_remove(&mut self, window: &Window) {
        self.switcher.recent.retain(|other| other != window);
        let Some(open) = &mut self.switcher.open else {
            return;
        };
        let Some(at) = open.windows.iter().position(|other| other == window) else {
            return;
        };
        open.windows.remove(at);
        open.select(after_removal(open.selected, at, open.windows.len()));
        if let Some(layout) = layout_for(open.layout.screen, &open.windows) {
            open.layout = layout;
            self.queue_redraw();
        } else {
            self.close_switcher();
        }
    }

    /// Keep a resize or unplug from stranding an invisible modal selector.
    pub fn refresh_switcher(&mut self) {
        let Some(open) = &mut self.switcher.open else {
            return;
        };
        let screen = self
            .space
            .output_geometry(&open.output)
            .map(|area| area.to_f64());
        if screen == Some(open.layout.screen) {
            return;
        }
        if let Some(layout) = screen.and_then(|area| layout_for(area, &open.windows)) {
            open.layout = layout;
            open.caption.take();
            self.queue_redraw();
        } else {
            self.close_switcher();
        }
    }

    pub fn close_switcher(&mut self) {
        if self.switcher.open.take().is_some() {
            self.refresh_pointer();
            self.queue_redraw();
        }
    }

    pub fn switcher_press(&mut self, press: Press) {
        let Some(open) = &mut self.switcher.open else {
            return;
        };
        match press {
            Press::Pick => self.switcher_pick(),
            Press::BringHere => self.switcher_bring(),
            Press::Cancel => self.close_switcher(),
            Press::CloseWindow => {
                if let Some(window) = open.windows.get(open.selected).cloned() {
                    self.switcher_remove(&window);
                    self.close(&window);
                }
            }
            _ => {
                let next = open.layout.navigate(open.selected, press);
                if next != open.selected {
                    open.select(next);
                    self.queue_redraw();
                }
            }
        }
    }

    pub fn switcher_scroll(&mut self, ticks: Option<f64>, pixels: Option<f64>) {
        let Some(open) = &mut self.switcher.open else {
            return;
        };
        let steps = open.wheel.advance(ticks, pixels);
        if steps != 0 {
            let count = open.windows.len() as isize;
            let next = (open.selected as isize + steps).rem_euclid(count) as usize;
            if next != open.selected {
                open.select(next);
                self.queue_redraw();
            }
        }
    }

    fn switcher_pick(&mut self) {
        let Some(open) = self.switcher.open.take() else {
            return;
        };
        if let Some(window) = open.windows.get(open.selected).filter(|w| w.alive()) {
            self.focus(Some(window));
        }
        self.refresh_pointer();
        self.queue_redraw();
    }

    /// The keys held have changed: with the switching one let go, the choice is made.
    pub fn switcher_held(&mut self, mods: &ModifiersState) {
        if self
            .switcher
            .open
            .as_ref()
            .is_some_and(|open| !open.held.held(mods))
        {
            self.switcher_pick();
        }
    }

    fn switcher_window_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let open = self.switcher.open.as_ref()?;
        open.layout.hit(open.selected, at)
    }

    /// Marks the window the pointer is over.
    pub fn switcher_hover(&mut self, at: Point<f64, Logical>) {
        if let Some(index) = self.switcher_window_at(at)
            && let Some(open) = &mut self.switcher.open
            && open.selected != index
        {
            open.select(index);
            self.queue_redraw();
        }
    }

    /// A click: on a window brings it, anywhere else off the card puts the switcher away.
    pub fn switcher_click(&mut self, at: Point<f64, Logical>) {
        if let Some(index) = self.switcher_window_at(at) {
            if let Some(open) = &mut self.switcher.open {
                open.select(index);
            }
            self.switcher_pick();
        } else if self
            .switcher
            .open
            .as_ref()
            .is_some_and(|open| !open.layout.card.contains(at))
        {
            self.close_switcher();
        }
    }

    /// The switcher as it is drawn on a screen, front first.
    pub fn switcher_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        let Some(open) = self.switcher.open.as_ref().filter(|o| o.output == *output) else {
            return Vec::new();
        };
        let opacity = if open.animated {
            let past = self
                .animations
                .frame
                .at
                .saturating_duration_since(open.since)
                .saturating_sub(WAIT);
            (past.as_secs_f64() / FADE).min(1.0)
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return Vec::new();
        }
        let layout = &open.layout;
        let card = layout.card;
        let start = layout.start(open.selected);
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let mut names = Vec::new();
        let mut windows = Vec::new();
        let mut marks = Vec::new();
        if let Some(window) = open.windows.get(open.selected) {
            let area = layout.footer;
            let caption = open.caption.get_or_init(|| {
                self.switcher_caption(window, layout.position(open.selected), area.size.w)
            });
            names.extend(self.name_picture(
                renderer,
                output,
                caption,
                area,
                palette.text_secondary,
                opacity,
            ));
        }
        let visible = open.windows.iter().skip(start).zip(&layout.places);
        for (slot, (window, &place)) in visible.enumerate() {
            let selected = start + slot == open.selected;
            let ink = if selected {
                palette.accent_default
            } else {
                palette.text_secondary
            };
            let line = Area::new(
                (place.loc.x + CELL, place.loc.y + place.size.h - CELL - NAME).into(),
                (place.size.w - CELL * 2.0, NAME).into(),
            );
            names.extend(self.name_picture(
                renderer,
                output,
                &self.title_of(window),
                line,
                ink,
                opacity,
            ));
            let size = window.geometry().size.to_f64();
            let real = Area::new(self.place_of(window).to_f64(), size);
            let small = thumbnail(place, (size.w, size.h));
            windows.extend(
                self.placed(renderer, output, window, real, small, opacity)
                    .into_iter()
                    .map(Frame::Moving),
            );
            if selected {
                let mut inside = palette.control_bg_hover;
                inside.a = 255;
                marks.extend(self.card_picture(renderer, output, place, 10.0, inside, opacity));
            }
        }
        let mut back = palette.surface_panel;
        back.a = 242;
        marks.extend(self.card_picture(renderer, output, card, 18.0, back, opacity));
        names.extend(windows);
        names.extend(marks);
        names
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_last_used_comes_first_and_only_once() {
        let mut recent = vec![1, 2, 3];
        touch(&mut recent, 3);
        assert_eq!(recent, [3, 1, 2]);
        touch(&mut recent, 4);
        assert_eq!(recent, [4, 3, 1, 2]);
    }

    #[test]
    fn the_choice_is_of_what_is_there_in_the_order_it_was_used() {
        assert_eq!(order(&[3, 9, 1], &[1, 2, 3]), [3, 1, 2]);
        assert_eq!(order::<i32>(&[], &[2, 1]), [2, 1]);
    }

    #[test]
    fn local_switcher_includes_only_its_own_minimized_windows_and_preserves_recency() {
        let minimized = [(&3, Some(21)), (&4, Some(7)), (&5, None)];
        let there: Vec<_> = local_windows(21, [1, 2].iter(), minimized.into_iter())
            .copied()
            .collect();
        assert_eq!(order(&[4, 8, 3, 5, 1], &there), [3, 1, 2]);
        assert_eq!(
            local_windows(55, [].iter(), minimized.into_iter()).count(),
            0
        );
    }

    #[test]
    fn ordering_ignores_stale_and_duplicate_entries() {
        assert_eq!(order(&[9, 3, 3, 1, 25], &[1, 2, 1, 3, 4]), [3, 1, 2, 4]);
        let there: Vec<_> = (0..10_000).collect();
        let recent: Vec<_> = (0..15_000).rev().step_by(2).collect();
        let expected: Vec<_> = (0..10_000)
            .rev()
            .step_by(2)
            .chain((0..10_000).step_by(2))
            .collect();
        assert_eq!(order(&recent, &there), expected);
    }

    #[test]
    fn it_goes_round_both_ways() {
        assert_eq!(step(0, 3, true), 1);
        assert_eq!(step(2, 3, true), 0);
        assert_eq!(step(0, 3, false), 2);
        assert_eq!(step(0, 1, true), 0);
        assert_eq!(step(0, 0, true), 0);
    }

    #[test]
    fn windows_line_up_inside_the_card_and_wrap_when_there_is_no_room() {
        let (one, card) = arrange(&[1.5, 1.5], 2000.0);
        assert_eq!(one.len(), 2);
        assert!((one[0].loc.y - one[1].loc.y).abs() < f64::EPSILON);
        assert!(one[1].loc.x >= one[0].loc.x + one[0].size.w + GAP);
        assert!((card.0 - (one[1].loc.x + one[1].size.w + PAD)).abs() < 0.001);

        let (two, taller) = arrange(&[1.5, 1.5, 1.5], 600.0);
        assert!(two[2].loc.y > two[0].loc.y);
        assert!(taller.1 > card.1);
        assert!(two.iter().all(|place| {
            place.loc.x >= PAD - 0.001 && place.loc.x + place.size.w <= taller.0 - PAD + 0.001
        }));
    }

    #[test]
    fn a_window_keeps_its_shape_in_its_place() {
        let place = Area::new((100.0, 50.0).into(), (230.0, 200.0).into());
        let small = thumbnail(place, (1200.0, 800.0));
        assert!((small.size.w / small.size.h - 1.5).abs() < 0.001);
        assert!(small.size.w <= 210.0 + 0.001 && small.size.h <= THUMB + 0.001);
        // A window smaller than its place is not blown up.
        assert_eq!(thumbnail(place, (60.0, 40.0)).size, (60.0, 40.0).into());
    }

    #[test]
    fn only_shift_enter_brings_the_window_here() {
        for enter in [Keysym::Return, Keysym::KP_Enter] {
            assert_eq!(Press::of(enter, false), Some(Press::Pick));
            assert_eq!(Press::of(enter, true), Some(Press::BringHere));
        }
        assert_eq!(Press::of(Keysym::space, true), Some(Press::Pick));
        assert_eq!(Press::of(Keysym::ISO_Left_Tab, true), Some(Press::Previous));
        assert_eq!(Press::of(Keysym::Escape, true), Some(Press::Cancel));
    }

    #[test]
    fn keys_move_choose_and_leave() {
        assert_eq!(Press::of(Keysym::Tab, false), Some(Press::Next));
        assert_eq!(Press::of(Keysym::Tab, true), Some(Press::Previous));
        assert_eq!(Press::of(Keysym::Left, false), Some(Press::Previous));
        assert_eq!(Press::of(Keysym::Return, false), Some(Press::Pick));
        assert_eq!(Press::of(Keysym::Escape, false), Some(Press::Cancel));
        assert_eq!(Press::of(Keysym::a, false), None);
    }
}
