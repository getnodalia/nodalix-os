// SPDX-License-Identifier: GPL-3.0-or-later
//! The overview: the windows of the workspace side by side, and every workspace above them.

use std::{cell::RefCell, rc::Rc, time::Instant};

mod transition;
use transition::{Ramp, Reflow, Zoom};

use nodalia_theme::{Accent, Mode, Rgba, motion};
use smithay::{
    backend::renderer::{
        element::{
            AsRenderElements,
            surface::WaylandSurfaceRenderElement,
            utils::{CropRenderElement, Relocate, RelocateRenderElement, RescaleRenderElement},
        },
        gles::GlesRenderer,
    },
    desktop::Window,
    input::keyboard::Keysym,
    output::Output,
    utils::{Logical, Point, Rectangle, SERIAL_COUNTER},
};

use crate::{
    State, anim,
    render::{Frame, paint},
};

mod selection;

pub type Area = Rectangle<f64, Logical>;

/// Room between windows, and between them and the edges.
const GAP: f64 = 24.0;
/// The share of the screen's height that a workspace in the strip takes.
const STRIP: f64 = 0.14;

#[derive(Debug, Default)]
pub struct Overview {
    open: bool,
    pub(crate) scroll: crate::input::WorkspaceScroll,
    zoom: Zoom<Window>,
    reflow: Option<Reflow>,
    /// Geometry only. Neither buffer copies nor renderer textures are held.
    layouts: RefCell<Vec<(Output, Rc<Layout>)>>,
    leaving: Vec<(Output, Rc<Layout>)>,
    /// When it last started to open or to close, while that is recent enough to animate.
    since: Option<Instant>,
    /// A fast second shortcut reverses from the visible state.
    start: f64,
    /// Closing is committed only on release over the very same button.
    closing: Option<Window>,
    /// The window the keyboard or the pointer is on.
    selected: Option<Window>,
    /// Independent of keyboard focus and pointer hover.
    marks: selection::Marks,
    /// A window being carried to another workspace.
    carried: Option<Carried>,
}

/// A window picked up in the overview.
#[derive(Debug)]
struct Carried {
    window: Window,
    /// Never drop on a different desktop that inherited the same slot.
    desktops: Vec<u64>,
    /// Where the pointer was when it took hold, and where it is now.
    from: Point<f64, Logical>,
    at: Point<f64, Logical>,
    /// The pointer's place inside the small window.
    hold: Point<f64, Logical>,
    /// It has gone far enough not to be a click.
    moved: bool,
    size: Ramp,
    target: Area,
}

impl Carried {
    fn drawn(&self, now: Instant) -> Area {
        let factor = self.size.at(now);
        Area::new(
            self.at - self.hold.upscale(factor),
            self.target.size.upscale(factor),
        )
    }
}

/// How far the pointer moves before a press becomes a drag.
const DRAG: f64 = 8.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

/// A key pressed in the overview.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Press {
    Leave,
    Pick,
    Preview,
    Cycle { back: bool },
    Select(Direction),
    SendToScreen(Direction),
    SendPrevious,
    SendNext,
    PreviousWorkspace,
    NextWorkspace,
    Visit(usize),
    Back,
    ToggleMark,
    MarkAll,
    SendMarked(usize),
    CloseWindow,
}

impl Press {
    pub fn of(keysym: Keysym, shift: bool) -> Option<Self> {
        let arrow = |direction| {
            if shift {
                Self::SendToScreen(direction)
            } else {
                Self::Select(direction)
            }
        };
        match keysym {
            Keysym::Escape => Some(Press::Leave),
            Keysym::space => Some(Press::Preview),
            Keysym::Tab | Keysym::ISO_Left_Tab => Some(Press::Cycle {
                back: shift || keysym == Keysym::ISO_Left_Tab,
            }),
            Keysym::Return | Keysym::KP_Enter => Some(Press::Pick),
            Keysym::Left => Some(arrow(Direction::Left)),
            Keysym::Right => Some(arrow(Direction::Right)),
            Keysym::Up => Some(arrow(Direction::Up)),
            Keysym::Down => Some(arrow(Direction::Down)),
            Keysym::Page_Up if shift => Some(Press::SendPrevious),
            Keysym::Page_Down if shift => Some(Press::SendNext),
            Keysym::Page_Up => Some(Press::PreviousWorkspace),
            Keysym::Page_Down => Some(Press::NextWorkspace),
            Keysym::Delete => Some(Press::CloseWindow),
            _ => None,
        }
    }
}

/// Where each window goes, in the order given: rows as they are on screen, none larger than
/// it is, with the number of columns that leaves them largest.
pub fn grid(windows: &[Area], area: Area, gap: f64) -> Vec<Area> {
    let count = windows.len();
    if count == 0 {
        return Vec::new();
    }
    // Even the square arrangement must leave room for actual windows.
    let gap = gap.min(area.size.w.min(area.size.h).max(0.0) / (2.0 * (count as f64).sqrt().ceil()));
    let cell = |columns: usize| {
        let rows = count.div_ceil(columns);
        (
            (area.size.w - gap * (columns - 1) as f64) / columns as f64,
            (area.size.h - gap * (rows - 1) as f64) / rows as f64,
        )
    };
    let fit = |window: &Area, (w, h): (f64, f64)| {
        (w / window.size.w.max(1.0))
            .min(h / window.size.h.max(1.0))
            .clamp(0.0, 1.0)
    };
    // All cells have equal dimensions. Only the widest and tallest windows
    // constrain the minimum scale, even when they are different windows.
    let mut bounds = Area::default();
    for window in windows {
        bounds.size.w = bounds.size.w.max(window.size.w);
        bounds.size.h = bounds.size.h.max(window.size.h);
    }
    let mut columns = 1;
    let mut best = fit(&bounds, cell(columns));
    for more in 2..=count {
        let scale = fit(&bounds, cell(more));
        // More columns when they leave the windows at least as large.
        if scale >= best {
            columns = more;
            best = scale;
        }
    }
    let (width, height) = cell(columns);
    let rows = count.div_ceil(columns);

    let middle = |i: usize| {
        let window = windows[i];
        (
            window.loc.x + window.size.w / 2.0,
            window.loc.y + window.size.h / 2.0,
        )
    };
    let mut order: Vec<usize> = (0..count).collect();
    order.sort_by(|&a, &b| middle(a).1.total_cmp(&middle(b).1));

    let mut places = vec![Area::default(); count];
    let top = area.loc.y + (area.size.h - rows as f64 * height - (rows - 1) as f64 * gap) / 2.0;
    for (row, line) in order.chunks_mut(columns).enumerate() {
        line.sort_by(|&a, &b| middle(a).0.total_cmp(&middle(b).0));
        let left = area.loc.x
            + (area.size.w - line.len() as f64 * width - (line.len() - 1) as f64 * gap) / 2.0;
        for (column, &i) in line.iter().enumerate() {
            let scale = fit(&windows[i], (width, height));
            let (w, h) = (windows[i].size.w * scale, windows[i].size.h * scale);
            let x = left + column as f64 * (width + gap) + (width - w) / 2.0;
            let y = top + row as f64 * (height + gap) + (height - h) / 2.0;
            places[i] = Area::new((x, y).into(), (w, h).into());
        }
    }
    places
}

/// The workspaces in a row at the top of `area`, each in the shape of the screen.
pub fn strip(count: usize, screen: (f64, f64), area: Area) -> Vec<Area> {
    if count == 0 || screen.0 <= 0.0 || screen.1 <= 0.0 || area.size.is_empty() {
        return Vec::new();
    }
    // Reserve at least half the row for thumbnails, however many desktops there are.
    let gap = (GAP / 2.0)
        .min(area.size.w / (2.0 * (count as f64 + 3.0)))
        .min(area.size.h / 4.0);
    let gaps = gap * count.saturating_sub(1) as f64;
    let shape = screen.0 / screen.1;
    let width = (area.size.h * STRIP * shape).min((area.size.w - gap * 4.0 - gaps) / count as f64);
    let height = width / shape;
    let left = area.loc.x + (area.size.w - width * count as f64 - gaps) / 2.0;
    (0..count)
        .map(|i| {
            let x = left + i as f64 * (width + gap);
            Area::new((x, area.loc.y + gap).into(), (width, height).into())
        })
        .collect()
}

/// Part of the way from one rectangle to another.
fn between(from: Area, to: Area, done: f64) -> Area {
    let mix = |a: f64, b: f64| a + (b - a) * done;
    Area::new(
        (mix(from.loc.x, to.loc.x), mix(from.loc.y, to.loc.y)).into(),
        (mix(from.size.w, to.size.w), mix(from.size.h, to.size.h)).into(),
    )
}

/// A short focus mark in the gap, clear of the thumbnail and its title.
fn indicator(area: Area) -> Area {
    let width = area.size.w.clamp(0.0, 36.0);
    let x = area.loc.x + (area.size.w - width) / 2.0;
    let y = area.loc.y + area.size.h + 4.0;
    Area::new((x, y).into(), (width, 3.0).into())
}

/// Keep the entire close target inside its thumbnail and away from adjacent windows.
fn close_button(area: Area) -> Option<Area> {
    (area.size.w >= 56.0 && area.size.h >= 56.0).then(|| {
        let at = (area.loc.x + area.size.w - 36.0, area.loc.y + 8.0);
        Area::new(at.into(), (28.0, 28.0).into())
    })
}

/// Where everything of one screen's overview is, once open.
#[derive(Debug)]
struct Layout {
    key: u64,
    screen: Area,
    usable: Area,
    dock: f64,
    free: Area,
    /// Each window on the screen: where it really is, and where the overview shows it.
    windows: Vec<(Window, Area, Area)>,
    spaces: Vec<Area>,
}

impl State {
    /// Pointer releases belong only to the workspace where the press began.
    /// This also covers switches requested through ext-workspace-v1.
    pub fn sync_overview_workspace(&mut self) {
        if self.overview.open {
            let layouts = self.overview.layouts.get_mut();
            if layouts
                .first()
                .is_some_and(|(_, l)| l.key != self.workspaces.key())
            {
                self.overview.leaving = std::mem::take(layouts);
                self.overview.reflow = None;
            }
            self.overview.zoom = Zoom::default();
            self.overview.carried = None;
            self.overview.closing = None;
            self.overview.marks = Default::default();
            self.overview.selected = self.space.elements().next_back().cloned();
        }
    }

    pub fn overview_open(&self) -> bool {
        self.overview.open
    }

    pub fn toggle_overview(&mut self) {
        if self.overview.open {
            self.close_overview();
            return;
        }
        // A drag in progress would go on moving a window that is shown elsewhere.
        if let Some(pointer) = self.seat.get_pointer()
            && pointer.is_grabbed()
        {
            pointer.unset_grab(
                self,
                SERIAL_COUNTER.next_serial(),
                smithay::backend::input::InputTime::now(),
            );
        }
        self.close_launcher();
        self.close_cards();
        self.overview.start = self.overview_amount(Instant::now()).unwrap_or(0.0);
        self.overview.open = true;
        self.overview.scroll = Default::default();
        self.overview.zoom = Zoom::default();
        self.overview.since = self.animations.begin(motion::PANEL);
        self.overview.selected = self
            .focused_window()
            .or_else(|| self.space.elements().next_back().cloned());
        // The window under the pointer is not to be written or clicked through.
        self.refresh_pointer();
        self.queue_redraw();
    }

    pub fn close_overview(&mut self) {
        if !self.overview.open {
            return;
        }
        self.overview.start = self.overview_amount(Instant::now()).unwrap_or(1.0);
        self.overview.open = false;
        self.overview.scroll = Default::default();
        self.overview.closing = None;
        self.overview.carried = None;
        self.overview.marks = Default::default();
        self.overview.since = self.animations.begin(motion::PANEL);
        self.refresh_pointer();
        self.queue_redraw();
    }

    /// How far open the overview is drawn: nothing when it is closed.
    fn overview_amount(&self, now: Instant) -> Option<f64> {
        let moving = self
            .overview
            .since
            .and_then(|since| anim::progress(since, now, motion::PANEL));
        let start = self.overview.start;
        match (self.overview.open, moving) {
            (true, Some(done)) => Some(start + (1.0 - start) * done),
            (true, None) => Some(1.0),
            (false, Some(done)) => Some(start * (1.0 - done)),
            (false, None) => None,
        }
    }

    fn flowing_target(&self, window: &Window, target: Area) -> Area {
        self.overview.reflow.as_ref().map_or(target, |flow| {
            flow.sample(
                crate::windows::memory(window, |m| m.id),
                target,
                self.animations.frame.at,
            )
        })
    }

    /// Called only for a removal, a move or a cancelled drag. Reusing the
    /// previous target slots avoids taking a screenshot of the old desktop.
    pub fn reflow_overview(&mut self, changing: &Window) {
        if !self.overview.open
            || self.lock.locked
            || self.space.element_location(changing).is_none()
        {
            return;
        }
        let Some(start) = self.animations.begin(motion::STATE) else {
            return;
        };
        let old = self.overview.layouts.borrow();
        let cells = old
            .iter()
            .flat_map(|(_, layout)| layout.windows.iter())
            .map(|(window, _, to)| {
                (
                    crate::windows::memory(window, |m| m.id),
                    self.flowing_target(window, *to),
                )
            });
        let mut reflow = Reflow::new(start, cells);
        if let Some(carried) = &self.overview.carried
            && carried.moved
        {
            reflow.place(
                crate::windows::memory(&carried.window, |m| m.id),
                carried.drawn(self.animations.frame.at),
            );
        }
        drop(old);
        self.overview.reflow = Some(reflow);
        self.queue_redraw();
    }

    /// One clock for all outputs. Keep at most the previous and current
    /// layouts during a slide. A locked session never retains its previews.
    pub fn prepare_overview(&mut self) {
        let now = self.animations.frame.at;
        if self.lock.locked || self.overview_amount(now).is_none() {
            self.overview.layouts.get_mut().clear();
            self.overview.reflow = None;
            self.overview.since = None;
            self.overview.leaving.clear();
            self.overview.zoom.prune(now, |_| false);
            self.overview.selected = None;
            return;
        }
        if self
            .overview
            .reflow
            .as_ref()
            .is_some_and(|r| anim::progress(r.start, now, motion::STATE).is_none())
        {
            self.overview.reflow = None;
        }
        let departing = self.animations.frame.departing.map(|(key, _)| key);
        let layouts = self.overview.layouts.get_mut();
        if let Some((_, cached)) = layouts.first()
            && cached.key != self.workspaces.key()
        {
            self.overview.leaving = std::mem::take(layouts);
        }
        self.overview.leaving.retain(|(output, layout)| {
            Some(layout.key) == departing && self.space.output_geometry(output).is_some()
        });
        layouts.retain(|(output, _)| self.space.output_geometry(output).is_some());
        self.overview
            .zoom
            .prune(now, |window| self.space.element_location(window).is_some());
        if self.overview.open && self.selected_window().is_none() {
            self.overview.selected = self.space.elements().next_back().cloned();
        }
    }

    fn overview_layout(&self, output: &Output) -> Option<Rc<Layout>> {
        let screen = self.space.output_geometry(output)?.to_f64();
        let usable = self.usable_area(output);
        let usable = Area::new(
            (f64::from(usable.x), f64::from(usable.y)).into(),
            (f64::from(usable.width), f64::from(usable.height)).into(),
        );
        let dock = self
            .dock_places(output)
            .map_or(0.0, |(body, _)| screen.size.h - f64::from(body.loc.y));
        let key = self.workspaces.key();
        let shown = || {
            self.space
                .elements()
                .filter(|window| self.output_of(window).as_ref() == Some(output))
                .filter_map(|window| {
                    let at = self.space.element_location(window)?;
                    Some((window, Rectangle::new(at, window.geometry().size).to_f64()))
                })
        };
        let mut layouts = self.overview.layouts.borrow_mut();
        let index = layouts.iter().position(|(id, _)| id == output);
        if let Some(index) = index {
            let layout = &layouts[index].1;
            if layout.key == key
                && layout.screen == screen
                && layout.usable == usable
                && layout.dock == dock
                && layout.spaces.len() == self.workspaces.count()
                && shown().eq(layout.windows.iter().map(|(w, r, _)| (w, *r)))
            {
                return Some(layout.clone());
            }
        }
        let spaces = strip(
            self.workspaces.count(),
            (screen.size.w, screen.size.h),
            usable,
        );
        let used = spaces
            .first()
            .map_or(0.0, |space| space.loc.y + space.size.h - usable.loc.y);
        // The dock stays out in the overview, and the windows keep off it.
        let free = Area::new(
            (usable.loc.x + GAP * 2.0, usable.loc.y + used + GAP).into(),
            (
                (usable.size.w - GAP * 4.0).max(1.),
                (usable.size.h - used - dock - GAP * 3.0).max(1.),
            )
                .into(),
        );
        let shown: Vec<_> = shown().collect();
        let real: Vec<_> = shown.iter().map(|(_, place)| *place).collect();
        let windows = shown
            .into_iter()
            .zip(grid(&real, free, GAP))
            .map(|((w, place), target)| (w.clone(), place, target))
            .collect();
        let layout = Rc::new(Layout {
            key,
            screen,
            usable,
            dock,
            free,
            windows,
            spaces,
        });
        if let Some(index) = index {
            layouts[index].1 = layout.clone();
        } else {
            layouts.push((output.clone(), layout.clone()));
        }
        Some(layout)
    }

    /// The pointer follows the last presented grid, not a freshly sorted
    /// one for every motion event. A press revalidates the live geometry.
    fn displayed_layout(&self, at: Point<f64, Logical>) -> Option<Rc<Layout>> {
        let output = self.space.output_under(at).next()?;
        let cache = self
            .overview
            .layouts
            .borrow()
            .iter()
            .find(|(id, l)| id == output && l.key == self.workspaces.key())
            .map(|(_, l)| l.clone());
        cache.or_else(|| self.overview_layout(output))
    }

    fn zoom_to(&mut self, window: Option<Window>) {
        let start = self.animations.begin(motion::STATE);
        self.overview.zoom.set(window, start);
        self.queue_redraw();
    }

    fn mark_overview(&mut self, window: Window) {
        if self.overview.selected.as_ref() == Some(&window) {
            return;
        }
        if self.overview.zoom.active().is_some() {
            self.zoom_to(Some(window.clone()));
        }
        self.overview.selected = Some(window);
        self.queue_redraw();
    }

    /// Marks the window the pointer is over, or carries the one it holds.
    pub fn overview_hover(&mut self, at: Point<f64, Logical>) {
        if self.overview.zoom.active().is_some() {
            return;
        }
        if self.overview.closing.is_some() {
            self.queue_redraw();
            return;
        }
        let layout = self.displayed_layout(at);
        if let Some(carried) = &mut self.overview.carried {
            carried.at = at;
            carried.moved |= (at.x - carried.from.x).hypot(at.y - carried.from.y) > DRAG;
            let onto = layout
                .as_ref()
                .and_then(|layout| layout.spaces.iter().find(|r| r.contains(at)))
                .copied();
            let factor = transition::drop_scale(carried.target, onto);
            if carried.moved && factor != carried.size.target {
                carried
                    .size
                    .set(factor, self.animations.begin(motion::STATE));
            }
            self.queue_redraw();
            return;
        }
        let over = layout.and_then(|layout| {
            layout
                .windows
                .iter()
                .find(|(window, _, target)| self.flowing_target(window, *target).contains(at))
                .map(|(window, _, _)| window.clone())
        });
        if over.is_some() && over != self.overview.selected {
            self.overview.selected = over;
            self.queue_redraw();
        }
    }

    /// A button going down: on a window takes hold of it, on a workspace shows it, and
    /// anywhere else leaves.
    pub fn overview_down(&mut self, at: Point<f64, Logical>, primary: bool) {
        let mark = self
            .seat
            .get_keyboard()
            .is_some_and(|k| k.modifier_state().ctrl);
        // Hit targets use settled geometry. A Ctrl+click on an outgoing
        // thumbnail must not select the client arriving underneath it.
        if (mark || !self.overview.marks.is_empty())
            && !selection::settled(
                self.overview_amount(Instant::now()),
                self.animations.sliding(),
            )
        {
            return;
        }
        if !primary || self.overview.carried.is_some() || self.overview.closing.is_some() {
            return;
        }
        if self.overview.zoom.active().is_some() {
            self.zoom_to(None);
            return;
        }
        // Never reinterpret a click on a moving preview as a close or drag.
        if self.overview.zoom.dim(self.animations.frame.at) > 0. {
            return;
        }
        let Some(layout) = self
            .space
            .output_under(at)
            .next()
            .and_then(|out| self.overview_layout(out))
        else {
            return;
        };
        if let Some(to) = layout.spaces.iter().position(|space| space.contains(at)) {
            if mark {
                return;
            }
            if to == self.workspaces.active() {
                self.close_overview();
            } else {
                self.switch_workspace(to);
            }
            return;
        }
        match layout
            .windows
            .iter()
            .find(|(window, _, target)| self.flowing_target(window, *target).contains(at))
            .cloned()
        {
            Some((window, _, target)) => {
                let target = self.flowing_target(&window, target);
                if close_button(target).is_some_and(|button| button.contains(at)) {
                    if mark {
                        return;
                    }
                    if self
                        .overview_amount(Instant::now())
                        .is_some_and(|amount| amount >= 0.99)
                        && self.overview.reflow.is_none()
                        && !self.animations.sliding()
                    {
                        self.overview.closing = Some(window);
                        self.queue_redraw();
                    }
                    return;
                }
                self.overview.selected = Some(window.clone());
                if mark {
                    self.overview_press(Press::ToggleMark);
                    return;
                }
                if !self.overview.marks.contains(&window) {
                    self.overview.marks = Default::default();
                }
                self.overview.carried = Some(Carried {
                    desktops: (0..self.workspaces.count())
                        .filter_map(|i| self.workspaces.key_at(i))
                        .collect(),
                    window,
                    from: at,
                    at,
                    hold: at - target.loc,
                    moved: false,
                    size: Ramp::fixed(1.),
                    target,
                });
                self.queue_redraw();
            }
            None if mark => {}
            None => self.close_overview(),
        }
    }

    /// The button coming up: a window that was not carried anywhere is the one picked.
    pub fn overview_up(&mut self) {
        if let Some(window) = self.overview.closing.take() {
            if let Some(pointer) = self.seat.get_pointer()
                && let Some((_, _, target)) = self.carried_place(&window)
                && let Some(button) = close_button(target)
                && button.contains(pointer.current_location())
                && self.overview.reflow.is_none()
                && !self.animations.sliding()
            {
                self.close(&window);
            }
            self.queue_redraw();
            return;
        }
        if let Some(window) = self
            .overview
            .carried
            .as_ref()
            .filter(|c| c.moved)
            .map(|c| c.window.clone())
        {
            self.reflow_overview(&window);
        }
        let Some(carried) = self.overview.carried.take() else {
            return;
        };
        if self.space.element_location(&carried.window).is_none() {
            self.queue_redraw();
            return;
        }
        if !carried.moved {
            self.close_overview();
            self.focus(Some(&carried.window));
            return;
        }
        let destination = self.space.output_under(carried.at).next().cloned();
        if let Some(output) = destination {
            let onto = self.overview_layout(&output).and_then(|layout| {
                layout
                    .spaces
                    .iter()
                    .position(|space| space.contains(carried.at))
            });
            self.overview_drop(&carried, &output, onto);
        }
        self.queue_redraw();
    }

    pub fn overview_press(&mut self, press: Press) {
        if self.overview.carried.is_some() || self.overview.closing.is_some() {
            if press == Press::Leave {
                if let Some(window) = self
                    .overview
                    .carried
                    .as_ref()
                    .filter(|c| c.moved)
                    .map(|c| c.window.clone())
                {
                    self.reflow_overview(&window);
                }
                self.overview.carried = None;
                self.overview.closing = None;
                self.queue_redraw();
            }
            return;
        }
        if press == Press::Leave && self.overview.marks.visible() {
            self.overview.marks = Default::default();
            self.queue_redraw();
            return;
        }
        match press {
            Press::Leave if self.overview.zoom.active().is_some() => self.zoom_to(None),
            Press::Leave => self.close_overview(),
            Press::Preview => {
                if self.overview.zoom.active().is_some() {
                    self.zoom_to(None);
                } else if let Some(window) = self.selected_window() {
                    self.zoom_to(Some(window));
                }
            }
            Press::Cycle { back } => {
                let selected = self
                    .space
                    .elements()
                    .rev()
                    .position(|w| Some(w) == self.overview.selected.as_ref());
                let next = transition::cycle(selected, self.space.elements().len(), back)
                    .and_then(|i| self.space.elements().rev().nth(i))
                    .cloned();
                if let Some(next) = next {
                    self.mark_overview(next);
                }
            }
            Press::Pick => {
                let selected = self.selected_window();
                self.close_overview();
                if let Some(window) = selected {
                    self.focus(Some(&window));
                }
            }
            Press::PreviousWorkspace => {
                self.switch_workspace(self.workspaces.active().saturating_sub(1));
            }
            Press::NextWorkspace => self.switch_workspace(self.workspaces.active() + 1),
            Press::Visit(to) => self.switch_workspace(to),
            Press::Back => {
                if let Some(to) = self.workspaces.previous() {
                    self.switch_workspace(to);
                }
            }
            Press::ToggleMark => self.toggle_mark(),
            Press::MarkAll => self.mark_all(),
            Press::SendMarked(to) => self.send_marked(to),
            Press::SendNext | Press::SendPrevious if self.overview.marks.visible() => {
                let active = self.workspaces.active();
                self.send_marked(if press == Press::SendNext {
                    active + 1
                } else {
                    active.saturating_sub(1)
                });
            }
            Press::CloseWindow => {
                if let Some(window) = self.selected_window() {
                    self.close(&window);
                }
            }
            Press::Select(direction) => self.overview_move(direction),
            Press::SendToScreen(direction) => self.overview_send_screen(direction),
            Press::SendPrevious | Press::SendNext => {
                let active = self.workspaces.active();
                let to = if press == Press::SendPrevious {
                    active.saturating_sub(1)
                } else {
                    active + 1
                };
                if to != active
                    && to < self.workspaces.count()
                    && let Some(window) = self.overview.selected.as_ref()
                    && !self.can_send_overview_group(std::slice::from_ref(window), to)
                {
                    self.reject_move();
                    return;
                }
                if let Some(window) = self.selected_window() {
                    if to != active && to < self.workspaces.count() {
                        self.reflow_overview(&window);
                    }
                    self.send_to_workspace(&window, to);
                }
            }
        }
    }

    fn overview_send_screen(&mut self, direction: Direction) {
        let Some(window) = self.selected_window() else {
            return;
        };
        self.send_window_to_screen(&window, direction);
    }

    pub fn send_window_to_screen(&mut self, window: &Window, direction: Direction) {
        let Some(current) = self.output_of(window) else {
            return;
        };
        // A monitor may be empty. Use output geometry, not the window grid.
        let (outputs, places): (Vec<_>, Vec<_>) = self
            .space
            .outputs()
            .filter_map(|output| {
                Some((output.clone(), self.space.output_geometry(output)?.to_f64()))
            })
            .unzip();
        if let Some(from) = outputs.iter().position(|o| *o == current)
            && let Some(to) = adjacent_screen(&places, from, direction)
        {
            self.move_to_output(window, &outputs[to]);
        }
    }

    /// The window marked, if it is still on screen.
    fn selected_window(&self) -> Option<Window> {
        let selected = self.overview.selected.as_ref()?;
        self.space
            .elements()
            .find(|&window| window == selected)
            .cloned()
    }

    /// Marks the next window in one direction.
    fn overview_move(&mut self, direction: Direction) {
        let mut windows = Vec::new();
        let mut places = Vec::new();
        for layout in self.space.outputs().filter_map(|o| self.overview_layout(o)) {
            for (window, _, target) in &layout.windows {
                windows.push(window.clone());
                places.push((layout.screen, *target));
            }
        }
        let from = windows
            .iter()
            .position(|window| Some(window) == self.overview.selected.as_ref());
        let next = match from {
            Some(from) => toward(&places, from, direction),
            None => (!windows.is_empty()).then_some(0),
        };
        if let Some(next) = next {
            self.mark_overview(windows[next].clone());
        }
    }

    /// The surfaces of a window that is really at `from`, drawn at `to`.
    pub fn placed(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
        window: &Window,
        from: Area,
        to: Area,
        alpha: f64,
    ) -> Vec<RelocateRenderElement<RescaleRenderElement<WaylandSurfaceRenderElement<GlesRenderer>>>>
    {
        let scale = output.current_scale().fractional_scale();
        let origin = self
            .space
            .output_geometry(output)
            .map_or_else(Point::default, |g| g.loc)
            .to_f64();
        let corner: Point<i32, _> = (from.loc - origin).to_physical_precise_round(scale);
        let moved: Point<i32, _> = (to.loc - from.loc).to_physical_precise_round(scale);
        let inside = window.geometry().loc.to_physical_precise_round(scale);
        let factor = smithay::utils::Scale {
            x: to.size.w / from.size.w.max(1.),
            y: to.size.h / from.size.h.max(1.),
        };
        window
            .render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
                renderer,
                corner - inside,
                scale.into(),
                alpha as f32,
            )
            .into_iter()
            .map(|surface| {
                let small = RescaleRenderElement::from_element(surface, corner, factor);
                RelocateRenderElement::from_element(small, moved, Relocate::Relative)
            })
            .collect()
    }

    /// The overview of a screen, front first, or nothing when it is closed.
    pub fn overview_elements(
        &self,
        renderer: &mut GlesRenderer,
        output: &Output,
    ) -> Option<Vec<Frame>> {
        let now = self.animations.frame.at;
        let amount = self.overview_amount(now)?;
        let layout = self.overview_layout(output)?;
        let screen = layout.screen;
        let scale = output.current_scale().fractional_scale();
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let selected = self.selected_window();
        let carried = self.overview.carried.as_ref().filter(|c| c.moved);
        let onto = carried.and_then(|c| layout.spaces.iter().position(|s| s.contains(c.at)));
        let mut elements = Vec::new();

        let badges = selection::Badges {
            state: self,
            output,
            palette: &palette,
        };
        badges.labels(renderer, &layout, amount, onto, &mut elements);

        // The one being carried follows the pointer, small, even onto another screen.
        if let Some(carried) = carried
            && let Some((window, real, _)) = self.carried_place(&carried.window)
        {
            let at = carried.drawn(now);
            elements.extend(
                self.placed(renderer, output, &window, real, at, 0.9)
                    .into_iter()
                    .map(Frame::Moving),
            );
        }

        let frame = self.animations.frame;
        let workspace = frame.window(None);
        let zoom = &self.overview.zoom;
        let dim = zoom.dim(now);
        // Keep the live preview above the other clients. On zoom-out retain
        // this ordering until the preview is back inside its own grid cell.
        let front = zoom
            .active()
            .or_else(|| selected.as_ref().filter(|w| zoom.amount(w, now) > 0.));
        let windows = layout.windows.iter().rev();
        let fronts = windows.clone().filter(|(w, _, _)| Some(w) == front);
        let others = windows.filter(|(w, _, _)| Some(w) != front);
        for (window, real, target) in fronts.chain(others) {
            if carried.is_some_and(|c| c.window == *window) {
                continue;
            }
            let peek = zoom.amount(window, now);
            let slot = self.flowing_target(window, *target);
            let mut at = transition::tile(*real, slot, layout.free, amount, peek);
            let mut alpha = f64::from(workspace.opacity);
            if amount < 1. {
                // Starting Super in the middle of a resize must not start
                // the new transition at the as-yet invisible final size.
                let pose = self.visible_pose(window, real.to_i32_round());
                let to = transition::tile(*real, slot, layout.free, 1., peek);
                at = between(pose.rect.to_f64(), to, amount);
                alpha *= f64::from(pose.opacity) + (1. - f64::from(pose.opacity)) * amount;
            }
            at.loc.x += workspace.shift * screen.size.w;
            alpha *= 1. - 0.82 * amount * (dim - peek).max(0.);
            let shown = amount * alpha;
            if let Some(button) = close_button(at)
                && dim < 1.
                && shown > 0.
            {
                let shown = shown * (1. - dim);
                let hot = self
                    .seat
                    .get_pointer()
                    .is_some_and(|pointer| button.contains(pointer.current_location()));
                let mut fill = palette.surface_panel;
                if hot && self.overview.closing.as_ref() == Some(window) {
                    fill = palette.accent_default;
                }
                fill.a = if hot { 255 } else { 205 };
                if self.overview.marks.contains(window) {
                    badges.dot(renderer, at, shown, &mut elements);
                }
                elements.extend(self.name_picture(
                    renderer,
                    output,
                    "×",
                    button,
                    palette.text_primary,
                    shown,
                ));
                elements.extend(self.card_picture(renderer, output, button, 14.0, fill, shown));
            }
            // Stable text metrics: don't rasterise a new ellipsis for
            // every intermediate width during entry, exit or magnification.
            let room = (target.size.w - 16.).min(320.);
            if shown > 0. && room > 24. && at.size.w >= room && at.size.h >= 40. {
                elements.extend(self.chip(
                    renderer,
                    output,
                    &self.title_of(window),
                    (at.loc.x + at.size.w / 2., at.loc.y + at.size.h - 10.).into(),
                    room,
                    shown,
                ));
            }
            elements.extend(
                self.placed(renderer, output, window, *real, at, alpha)
                    .into_iter()
                    .map(Frame::Moving),
            );
            if close_button(at).is_none() && self.overview.marks.contains(window) {
                badges.small(renderer, at, shown, &mut elements);
            }
            if Some(window) == selected.as_ref() {
                elements.push(self.solid(
                    output,
                    paint::SELECTED,
                    indicator(at),
                    palette.accent_default,
                    shown,
                ));
            }
        }

        // A slide keeps the previous grid alive, using only surfaces still
        // parked under the same workspace key. Never sample closed clients.
        if let Some((key, look)) = frame.departing
            && let Some((_, previous)) = self
                .overview
                .leaving
                .iter()
                .find(|(id, l)| id == output && l.key == key && l.screen == screen)
        {
            let parked = self.workspaces.by_key(key);
            for (window, real, target) in previous.windows.iter().rev() {
                if !parked.iter().any(|(w, _)| w == window) {
                    continue;
                }
                let mut at = between(*real, *target, amount);
                at.loc.x += look.shift * screen.size.w;
                let alpha = f64::from(look.opacity);
                elements.extend(
                    self.placed(renderer, output, window, *real, at, alpha)
                        .into_iter()
                        .map(Frame::Moving),
                );
            }
        }
        let active = self.workspaces.active();
        let departed = frame.departing.and_then(|(key, look)| {
            self.workspaces
                .index_for_key(key)
                .map(|from| (from, look.opacity))
        });
        let head_shift = (amount - 1.) * 12.;
        if let Some(mut space) = transition::active_strip(&layout.spaces, active, departed) {
            space.loc.y += head_shift;
            elements.push(self.solid(
                output,
                paint::ACTIVE,
                indicator(space),
                palette.accent_default,
                amount,
            ));
        }
        if layout.windows.is_empty() && layout.free.size.w > 140. && layout.free.size.h > 44. {
            let center = layout.free.loc
                + Point::<f64, Logical>::from((layout.free.size.w / 2., layout.free.size.h / 2.));
            let text = if self.space.elements().len() == 0 {
                "Escritorio vacío"
            } else {
                "Sin ventanas en esta pantalla"
            };
            elements.extend(self.chip(
                renderer,
                output,
                text,
                center,
                layout.free.size.w.min(320.),
                amount * f64::from(workspace.opacity),
            ));
        }
        // Every workspace in small. Borrow parked windows in place. Avoid
        // walking the surface tree for clients on another output.
        for (index, small) in layout.spaces.iter().enumerate() {
            let mut small = *small;
            small.loc.y += head_shift;
            let factor = small.size.w / screen.size.w.max(1.0);
            let crop =
                Rectangle::new(small.loc - screen.loc, small.size).to_physical_precise_round(scale);
            let empty = if index == active {
                self.space.elements().len() == 0
            } else {
                self.workspaces.get(index).is_empty()
            };
            if empty && small.size.w >= 36. && small.size.h >= 36. {
                let center = Area::new(
                    (
                        small.loc.x + (small.size.w - 28.) / 2.,
                        small.loc.y + (small.size.h - 28.) / 2.,
                    )
                        .into(),
                    (28., 28.).into(),
                );
                elements.extend(self.name_picture(
                    renderer,
                    output,
                    "+",
                    center,
                    palette.text_primary,
                    amount,
                ));
                elements.extend(self.card_picture(
                    renderer,
                    output,
                    center,
                    14.,
                    palette.surface_panel,
                    amount * 0.8,
                ));
            }
            for (window, at) in self.windows_of(index).rev() {
                let real = Rectangle::new(at, window.geometry().size).to_f64();
                if !screen.overlaps(real) {
                    continue;
                }
                let to = Area::new(
                    (
                        small.loc.x + (real.loc.x - screen.loc.x) * factor,
                        small.loc.y + (real.loc.y - screen.loc.y) * factor,
                    )
                        .into(),
                    (real.size.w * factor, real.size.h * factor).into(),
                );
                elements.extend(
                    self.placed(renderer, output, window, real, to, amount)
                        .into_iter()
                        .filter_map(|surface| CropRenderElement::from_element(surface, scale, crop))
                        .map(Frame::Cropped),
                );
            }
            let region = Rectangle::new(small.loc - screen.loc, small.size).to_i32_round();
            match self.small_wallpaper(renderer, output, region, amount as f32) {
                Some(picture) => elements.push(picture),
                None => elements.push(self.solid(
                    output,
                    paint::SPACES + index,
                    small,
                    palette.surface_raised,
                    amount,
                )),
            }
            if onto == Some(index) && index != active {
                elements.push(self.solid(
                    output,
                    paint::ONTO,
                    indicator(small),
                    palette.accent_default,
                    amount,
                ));
            }
        }
        // The wallpaper goes soft and dim behind it all.
        let black = Rgba {
            r: 0,
            g: 0,
            b: 0,
            a: 255,
        };
        elements.push(self.solid(output, paint::SCRIM, screen, black, amount * 0.35));
        if self.wallpaper.is_some() {
            elements.extend(self.blurred(renderer, output, amount as f32));
        }
        Some(elements)
    }

    /// A window of the overview, wherever it is: its real place and its place there.
    fn carried_place(&self, window: &Window) -> Option<(Window, Area, Area)> {
        self.space
            .outputs()
            .filter_map(|output| self.overview_layout(output))
            .find_map(|layout| {
                layout
                    .windows
                    .iter()
                    .find(|(found, _, _)| found == window)
                    .cloned()
            })
    }

    /// The windows of a workspace and where each is, from the bottom to the top.
    fn windows_of(
        &self,
        index: usize,
    ) -> impl DoubleEndedIterator<Item = (&Window, Point<i32, Logical>)> {
        let parked = self
            .workspaces
            .get(index)
            .iter()
            .map(|(window, at)| (window, *at));
        let shown = (index == self.workspaces.active())
            .then(|| self.space.elements())
            .into_iter()
            .flatten()
            .filter_map(|window| Some((window, self.space.element_location(window)?)));
        parked.chain(shown)
    }
}

/// A taller monitor on the right isn't a monitor below. Navigation and
/// moving a window must agree about which screens face the requested edge.
fn facing(from: Area, to: Area, direction: Direction) -> Option<(f64, f64)> {
    let edges = |area: Area| {
        let (x, y) = (area.loc.x, area.loc.y);
        let (r, b) = (x + area.size.w, y + area.size.h);
        match direction {
            Direction::Left => (-r, -x, y, b),
            Direction::Right => (x, r, y, b),
            Direction::Up => (-b, -y, x, r),
            Direction::Down => (y, b, x, r),
        }
    };
    let (_, edge, start, end) = edges(from);
    let (near, _, low, high) = edges(to);
    let overlap = high.min(end) - low.max(start);
    (near >= edge && overlap > 0.0).then_some((near - edge, overlap))
}

pub(crate) fn adjacent_screen(places: &[Area], from: usize, direction: Direction) -> Option<usize> {
    let origin = *places.get(from)?;
    places
        .iter()
        .enumerate()
        .filter_map(|(i, &place)| {
            let (gap, overlap) = facing(origin, place, direction)?;
            (i != from).then_some((i, gap, overlap))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| b.2.total_cmp(&a.2)))
        .map(|(i, _, _)| i)
}

/// Each thumbnail carries the bounds of its output. Prefer a local target,
/// then the nearest occupied display in the direction of the arrow.
fn toward(places: &[(Area, Area)], from: usize, direction: Direction) -> Option<usize> {
    let middle = |area: &Area| {
        (
            area.loc.x + area.size.w / 2.0,
            area.loc.y + area.size.h / 2.0,
        )
    };
    let (origin, selected) = places.get(from)?;
    let start = middle(selected);
    places
        .iter()
        .enumerate()
        .filter_map(|(i, (screen, place))| {
            // Screen gaps are nonnegative, so a local thumbnail sorts first.
            let gap = if screen == origin {
                -1.0
            } else {
                facing(*origin, *screen, direction)?.0
            };
            let (dx, dy) = (middle(place).0 - start.0, middle(place).1 - start.1);
            let (ahead, aside) = match direction {
                Direction::Left => (-dx, dy),
                Direction::Right => (dx, dy),
                Direction::Up => (-dy, dx),
                Direction::Down => (dy, dx),
            };
            (ahead > 1.0).then(|| (i, gap, ahead + aside.abs() * 2.0))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.2.total_cmp(&b.2)))
        .map(|(i, _, _)| i)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn area(x: f64, y: f64, w: f64, h: f64) -> Area {
        Area::new((x, y).into(), (w, h).into())
    }

    const ROOM: (f64, f64, f64, f64) = (0.0, 200.0, 1920.0, 800.0);

    fn room() -> Area {
        area(ROOM.0, ROOM.1, ROOM.2, ROOM.3)
    }

    fn overlap(a: Area, b: Area) -> bool {
        a.loc.x < b.loc.x + b.size.w
            && b.loc.x < a.loc.x + a.size.w
            && a.loc.y < b.loc.y + b.size.h
            && b.loc.y < a.loc.y + a.size.h
    }

    #[test]
    fn preview_and_cycle_do_not_change_arrow_or_move_shortcuts() {
        assert_eq!(Press::of(Keysym::space, false), Some(Press::Preview));
        assert_eq!(
            Press::of(Keysym::Tab, false),
            Some(Press::Cycle { back: false })
        );
        assert_eq!(
            Press::of(Keysym::Tab, true),
            Some(Press::Cycle { back: true })
        );
        assert_eq!(
            Press::of(Keysym::ISO_Left_Tab, false),
            Some(Press::Cycle { back: true })
        );
        assert_eq!(Press::of(Keysym::Delete, false), Some(Press::CloseWindow));
    }

    #[test]
    fn close_is_inside_the_thumbnail_even_on_a_monitor_left_of_the_origin() {
        let thumb = area(-200.0, 30.0, 140.0, 160.0);
        let button = close_button(thumb).unwrap();
        assert!(thumb.contains(button.loc));
        assert!(thumb.contains(button.loc + button.size.to_point()));
        assert!(!button.contains(thumb.loc));
        assert!(close_button(area(0.0, 0.0, 40.0, 90.0)).is_none());
    }

    #[test]
    fn focus_mark_is_centred_below_even_a_narrow_thumbnail() {
        for width in [12.0, 36.0, 480.0] {
            let thumb = area(-120.0, 40.0, width, 80.0);
            let mark = indicator(thumb);
            assert!(!overlap(thumb, mark));
            assert!(mark.size.w <= width && mark.size.w <= 36.0);
            assert_eq!(mark.loc.x + mark.size.w / 2.0, -120.0 + width / 2.0);
            assert!(mark.loc.y > 120.0 && mark.loc.y + mark.size.h < 120.0 + GAP);
        }
    }

    #[test]
    fn a_small_window_alone_keeps_its_size_in_the_middle() {
        let places = grid(&[area(10.0, 40.0, 400.0, 300.0)], room(), GAP);
        assert_eq!(places, [area(760.0, 450.0, 400.0, 300.0)]);
    }

    #[test]
    fn windows_never_overlap_nor_leave_their_room() {
        for count in 1..=12 {
            let windows: Vec<Area> = (0..count)
                .map(|i| area(f64::from(i) * 37.0, f64::from(i % 3) * 91.0, 1200.0, 800.0))
                .collect();
            let places = grid(&windows, room(), GAP);
            assert_eq!(places.len(), windows.len());
            for (i, a) in places.iter().enumerate() {
                assert!(a.loc.x >= ROOM.0 - 0.01 && a.loc.x + a.size.w <= ROOM.2 + 0.01);
                assert!(a.loc.y >= ROOM.1 - 0.01 && a.loc.y + a.size.h <= ROOM.1 + ROOM.3 + 0.01);
                for b in &places[i + 1..] {
                    assert!(!overlap(*a, *b), "{count} windows: {a:?} over {b:?}");
                }
            }
        }
    }

    #[test]
    fn two_windows_stay_on_their_sides() {
        let left = area(0.0, 40.0, 960.0, 1000.0);
        let right = area(960.0, 40.0, 960.0, 1000.0);
        let places = grid(&[right, left], room(), GAP);
        assert!(places[1].loc.x < places[0].loc.x);
    }

    #[test]
    fn workspaces_are_screens_in_small() {
        let spaces = strip(3, (1920.0, 1080.0), area(0.0, 32.0, 1920.0, 1048.0));
        assert_eq!(spaces.len(), 3);
        assert!((spaces[0].size.w / spaces[0].size.h - 16.0 / 9.0).abs() < 0.001);
        assert!(spaces[0].loc.x + spaces[0].size.w < spaces[1].loc.x);
        // Many of them shrink to fit.
        let many = strip(30, (1920.0, 1080.0), area(0.0, 32.0, 1920.0, 1048.0));
        assert!(many[0].loc.x >= 0.0 && many[29].loc.x + many[29].size.w <= 1920.0);
    }

    #[test]
    fn shift_moves_the_selection_instead_of_changing_focus() {
        for (key, direction) in [
            (Keysym::Left, Direction::Left),
            (Keysym::Right, Direction::Right),
            (Keysym::Up, Direction::Up),
            (Keysym::Down, Direction::Down),
        ] {
            assert_eq!(Press::of(key, false), Some(Press::Select(direction)));
            assert_eq!(Press::of(key, true), Some(Press::SendToScreen(direction)));
        }
        assert_eq!(Press::of(Keysym::Page_Up, true), Some(Press::SendPrevious));
        assert_eq!(Press::of(Keysym::Page_Down, true), Some(Press::SendNext));
        assert_eq!(
            Press::of(Keysym::Page_Up, false),
            Some(Press::PreviousWorkspace)
        );
        assert_eq!(
            Press::of(Keysym::Page_Down, false),
            Some(Press::NextWorkspace)
        );
        assert_eq!(Press::of(Keysym::a, true), None);
    }

    #[test]
    fn moving_to_a_screen_uses_its_edges_even_when_empty_or_offset() {
        let screens = [
            area(0.0, 0.0, 1280.0, 720.0),
            area(-1080.0, -300.0, 1080.0, 1920.0),
            area(1280.0, 0.0, 1920.0, 1080.0),
            area(0.0, -1080.0, 1280.0, 1080.0),
            area(3200.0, 0.0, 800.0, 600.0),
        ];
        assert_eq!(adjacent_screen(&screens, 0, Direction::Left), Some(1));
        assert_eq!(adjacent_screen(&screens, 0, Direction::Right), Some(2));
        assert_eq!(adjacent_screen(&screens, 0, Direction::Up), Some(3));
        assert_eq!(adjacent_screen(&screens, 3, Direction::Down), Some(0));
        assert_eq!(adjacent_screen(&screens, 0, Direction::Down), None);
        assert_eq!(adjacent_screen(&screens, 4, Direction::Right), None);
        assert_eq!(adjacent_screen(&screens[..1], 0, Direction::Right), None);
    }

    #[test]
    fn dense_overviews_keep_real_targets_on_narrow_screens() {
        let small = area(-320.0, 32.0, 320.0, 180.0);
        let strip = strip(96, (320.0, 240.0), small);
        let windows = vec![area(0.0, 0.0, 1280.0, 720.0); 256];
        let grid = grid(&windows, small, GAP);
        for batch in [&strip, &grid] {
            for (i, thumb) in batch.iter().enumerate() {
                assert!(thumb.size.w > 0.0 && thumb.size.h > 0.0);
                assert!(thumb.loc.x >= -320.001 && thumb.loc.x + thumb.size.w <= 0.001);
                assert!(thumb.loc.y >= 31.999 && thumb.loc.y + thumb.size.h <= 212.001);
                assert!(batch[i + 1..].iter().all(|other| !overlap(*thumb, *other)));
            }
        }
    }

    #[test]
    fn widest_and_tallest_can_be_different_windows() {
        let windows = [
            area(0.0, 0.0, 1800.0, 200.0),
            area(50.0, 50.0, 120.0, 1200.0),
            area(500.0, 500.0, 800.0, 600.0),
        ];
        let places = grid(&windows, room(), GAP);
        // Three columns yield a better minimum scale than two rows.
        assert_eq!(places[0].size.w, (ROOM.2 - 2.0 * GAP) / 3.0);
        assert_eq!(places[1].size.h, ROOM.3);
    }

    #[test]
    fn down_does_not_jump_to_a_taller_screen_on_the_right() {
        let laptop = area(0.0, 0.0, 1280.0, 720.0);
        let portrait = area(1280.0, 0.0, 1080.0, 1920.0);
        let window = area(0.0, 0.0, 540.0, 360.0);
        let places = [laptop, portrait].map(|screen| (screen, grid(&[window], screen, GAP)[0]));
        assert_eq!(toward(&places, 0, Direction::Down), None);
        assert_eq!(toward(&places, 1, Direction::Up), None);
        assert_eq!(toward(&places, 0, Direction::Right), Some(1));
        assert_eq!(toward(&places, 1, Direction::Left), Some(0));
    }

    #[test]
    fn left_does_not_jump_to_a_narrower_screen_above() {
        let monitor = area(0.0, 0.0, 1920.0, 1080.0);
        let upper = area(0.0, -720.0, 1280.0, 720.0);
        let window = area(0.0, 0.0, 540.0, 360.0);
        let places = [monitor, upper].map(|screen| (screen, grid(&[window], screen, GAP)[0]));
        assert_eq!(toward(&places, 0, Direction::Left), None);
        assert_eq!(toward(&places, 1, Direction::Right), None);
        assert_eq!(toward(&places, 0, Direction::Up), Some(1));
        assert_eq!(toward(&places, 1, Direction::Down), Some(0));
    }

    #[test]
    fn arrows_stop_at_the_nearest_occupied_screen_even_if_a_farther_window_lines_up() {
        let laptop = area(-1280.0, 0.0, 1280.0, 720.0);
        let portrait = area(0.0, 0.0, 1080.0, 1920.0);
        let monitor = area(1080.0, 0.0, 1280.0, 720.0);
        let window = area(0.0, 0.0, 540.0, 360.0);
        let places =
            [laptop, portrait, monitor].map(|screen| (screen, grid(&[window], screen, GAP)[0]));
        assert_eq!(toward(&places, 0, Direction::Right), Some(1));
        assert_eq!(toward(&places, 2, Direction::Left), Some(1));
        let empty_middle = [places[0], places[2]];
        assert_eq!(toward(&empty_middle, 0, Direction::Right), Some(1));
        assert_eq!(toward(&empty_middle, 2, Direction::Left), None);
        assert_eq!(toward(&[], 0, Direction::Left), None);
    }

    #[test]
    fn arrows_go_to_the_window_that_way() {
        let places = [
            area(0.0, 0.0, 100.0, 100.0),
            area(200.0, 0.0, 100.0, 100.0),
            area(0.0, 200.0, 100.0, 100.0),
        ]
        .map(|target| (area(0.0, 0.0, 320.0, 320.0), target));
        assert_eq!(toward(&places, 0, Direction::Right), Some(1));
        assert_eq!(toward(&places, 0, Direction::Down), Some(2));
        assert_eq!(toward(&places, 0, Direction::Left), None);
        assert_eq!(toward(&places, 1, Direction::Left), Some(0));
    }
}
