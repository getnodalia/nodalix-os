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

use crate::{State, binds::Modifier, render::Frame};

type Area = Rectangle<f64, Logical>;

/// A quick tap goes to the last window without anything showing.
const WAIT: Duration = Duration::from_millis(90);
/// How long it takes to come once it does.
const FADE: f64 = 0.1;
/// Around the windows inside the card, and between them.
const PAD: f64 = 16.0;
const GAP: f64 = 8.0;
/// The line around the one marked.
const RING: f64 = 2.0;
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
    Pick,
    Cancel,
    CloseWindow,
}

impl Press {
    pub fn of(keysym: Keysym, shift: bool) -> Option<Self> {
        match keysym {
            Keysym::Tab | Keysym::ISO_Left_Tab if shift => Some(Press::Previous),
            Keysym::Tab | Keysym::ISO_Left_Tab | Keysym::Right | Keysym::Down => Some(Press::Next),
            Keysym::Left | Keysym::Up => Some(Press::Previous),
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
    output: Output,
    /// The key that brought it up, which keeps it there while held.
    held: Modifier,
    since: Instant,
    animated: bool,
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
fn order<T: PartialEq + Clone>(recent: &[T], there: &[T]) -> Vec<T> {
    let used = recent.iter().filter(|item| there.contains(item));
    let rest = there.iter().filter(|item| !recent.contains(item));
    used.chain(rest).cloned().collect()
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
    let factor = ((place.size.w - CELL * 2.0) / width)
        .min(THUMB / height)
        .min(1.0);
    let small = (width * factor, height * factor);
    Area::new(
        (
            place.loc.x + (place.size.w - small.0) / 2.0,
            place.loc.y + CELL + (THUMB - small.1) / 2.0,
        )
            .into(),
        small.into(),
    )
}

impl State {
    pub fn switcher_open(&self) -> bool {
        self.switcher.open.is_some()
    }

    /// Notes that a window has just been used.
    pub fn used(&mut self, window: &Window) {
        self.switcher.recent.retain(IsAlive::alive);
        touch(&mut self.switcher.recent, window.clone());
    }

    /// Every window there is, on any workspace, those on top first.
    pub fn all_windows(&self) -> Vec<Window> {
        (0..self.workspaces.count())
            .flat_map(|index| self.windows_of(index).into_iter().rev())
            .map(|(window, _)| window)
            .filter(IsAlive::alive)
            .collect()
    }

    /// A press of the switching key: brings the switcher up, or moves along it.
    pub fn switch_windows(&mut self, forward: bool, held: Modifier) {
        if let Some(open) = &mut self.switcher.open {
            open.selected = step(open.selected, open.windows.len(), forward);
            self.queue_redraw();
            return;
        }
        let mut there = self.all_windows();
        // The workspace on screen before the others.
        let shown: Vec<Window> = self.space.elements().rev().cloned().collect();
        there.sort_by_key(|window| !shown.contains(window));
        let windows = order(&self.switcher.recent, &there);
        let output = self
            .focused_window()
            .and_then(|window| self.output_of(&window))
            .or_else(|| self.pointer_output())
            .or_else(|| self.space.outputs().next().cloned());
        let Some(output) = output.filter(|_| !windows.is_empty()) else {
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
            output,
            held,
            since: Instant::now(),
            animated,
        });
        self.queue_redraw();
    }

    pub fn switcher_press(&mut self, press: Press) {
        let Some(open) = &mut self.switcher.open else {
            return;
        };
        match press {
            Press::Next => open.selected = step(open.selected, open.windows.len(), true),
            Press::Previous => open.selected = step(open.selected, open.windows.len(), false),
            Press::Pick => return self.switcher_pick(),
            Press::Cancel => self.switcher.open = None,
            Press::CloseWindow => {
                if open.selected < open.windows.len() {
                    let window = open.windows.remove(open.selected);
                    open.selected = open.selected.min(open.windows.len().saturating_sub(1));
                    if open.windows.is_empty() {
                        self.switcher.open = None;
                    }
                    self.close(&window);
                }
            }
        }
        self.queue_redraw();
    }

    fn switcher_pick(&mut self) {
        let Some(open) = self.switcher.open.take() else {
            return;
        };
        if let Some(window) = open.windows.get(open.selected).filter(|w| w.alive()) {
            self.focus(Some(window));
        }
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

    /// The places of the switcher's windows on its screen, and the card's.
    fn switcher_layout(&self) -> Option<(Vec<Area>, Area)> {
        let open = self.switcher.open.as_ref()?;
        let screen = self.space.output_geometry(&open.output)?.to_f64();
        let shapes: Vec<f64> = open
            .windows
            .iter()
            .map(|window| {
                let size = window.geometry().size.to_f64();
                size.w / size.h.max(1.0)
            })
            .collect();
        let (places, card) = arrange(&shapes, screen.size.w * ROOM);
        let corner = Point::from((
            screen.loc.x + ((screen.size.w - card.0) / 2.0).round(),
            screen.loc.y + ((screen.size.h - card.1) / 2.0).round(),
        ));
        let places = places
            .into_iter()
            .map(|place| Area::new(place.loc + corner, place.size))
            .collect();
        Some((places, Area::new(corner, card.into())))
    }

    fn switcher_window_at(&self, at: Point<f64, Logical>) -> Option<usize> {
        let (places, _) = self.switcher_layout()?;
        places.iter().position(|place| place.contains(at))
    }

    /// Marks the window the pointer is over.
    pub fn switcher_hover(&mut self, at: Point<f64, Logical>) {
        if let Some(index) = self.switcher_window_at(at)
            && let Some(open) = &mut self.switcher.open
            && open.selected != index
        {
            open.selected = index;
            self.queue_redraw();
        }
    }

    /// A click: on a window brings it, anywhere else off the card puts the switcher away.
    pub fn switcher_click(&mut self, at: Point<f64, Logical>) {
        if let Some(index) = self.switcher_window_at(at) {
            if let Some(open) = &mut self.switcher.open {
                open.selected = index;
            }
            self.switcher_pick();
        } else if self
            .switcher_layout()
            .is_none_or(|(_, card)| !card.contains(at))
        {
            self.switcher.open = None;
            self.queue_redraw();
        }
    }

    /// The switcher as it is drawn on a screen, front first.
    pub fn switcher_elements(&self, renderer: &mut GlesRenderer, output: &Output) -> Vec<Frame> {
        let Some(open) = self.switcher.open.as_ref().filter(|o| o.output == *output) else {
            return Vec::new();
        };
        let opacity = if open.animated {
            let past = open.since.elapsed().saturating_sub(WAIT);
            (past.as_secs_f64() / FADE).min(1.0)
        } else {
            1.0
        };
        if opacity <= 0.0 {
            return Vec::new();
        }
        let Some((places, card)) = self.switcher_layout() else {
            return Vec::new();
        };
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let mut names = Vec::new();
        let mut windows = Vec::new();
        let mut marks = Vec::new();
        for (index, (window, place)) in open.windows.iter().zip(places).enumerate() {
            let selected = index == open.selected;
            let ink = if selected {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            let line = Area::new(
                (place.loc.x + CELL, place.loc.y + CELL * 2.0 + THUMB).into(),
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
                // A ring of the accent's colour around a lighter place.
                let mut inside = palette.control_bg_hover;
                inside.a = 255;
                let ring = Area::new(
                    place.loc - Point::from((RING, RING)),
                    (place.size.w + RING * 2.0, place.size.h + RING * 2.0).into(),
                );
                for (area, radius, color) in [
                    (place, 10.0, inside),
                    (ring, 10.0 + RING, palette.accent_default),
                ] {
                    marks.extend(self.card_picture(renderer, output, area, radius, color, opacity));
                }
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
    fn keys_move_choose_and_leave() {
        assert_eq!(Press::of(Keysym::Tab, false), Some(Press::Next));
        assert_eq!(Press::of(Keysym::Tab, true), Some(Press::Previous));
        assert_eq!(Press::of(Keysym::Left, false), Some(Press::Previous));
        assert_eq!(Press::of(Keysym::Return, false), Some(Press::Pick));
        assert_eq!(Press::of(Keysym::Escape, false), Some(Press::Cancel));
        assert_eq!(Press::of(Keysym::a, false), None);
    }
}
