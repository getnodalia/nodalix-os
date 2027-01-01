// SPDX-License-Identifier: GPL-3.0-or-later
//! Dragging a window to move or resize it. While a button is held the pointer belongs to
//! the engine, not to any program.

use smithay::{
    desktop::Window,
    input::pointer::{
        AxisFrame, ButtonEvent, CursorIcon, CursorImageStatus, Focus, GestureHoldBeginEvent,
        GestureHoldEndEvent, GesturePinchBeginEvent, GesturePinchEndEvent, GesturePinchUpdateEvent,
        GestureSwipeBeginEvent, GestureSwipeEndEvent, GestureSwipeUpdateEvent, GrabStartData,
        MotionEvent, PointerGrab, PointerInnerHandle, RelativeMotionEvent,
    },
    reexports::{
        wayland_protocols::xdg::shell::server::xdg_toplevel::State as Toplevel,
        wayland_server::protocol::wl_surface::WlSurface,
    },
    utils::{IsAlive, Logical, Point, Rectangle, SERIAL_COUNTER, Size},
};

use crate::{State, geometry::Area, tiling::Pulled, windows::memory};

/// The smallest a window can be dragged to.
const MINIMUM: i32 = 120;

/// The edges being dragged.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Edges {
    pub top: bool,
    pub bottom: bool,
    pub left: bool,
    pub right: bool,
}

impl Edges {
    /// The corner of the window nearest to a point inside it.
    pub fn nearest(point: Point<f64, Logical>, size: Size<i32, Logical>) -> Self {
        let left = point.x < f64::from(size.w) / 2.0;
        let top = point.y < f64::from(size.h) / 2.0;
        Self {
            top,
            bottom: !top,
            left,
            right: !left,
        }
    }

    fn cursor(self) -> CursorIcon {
        match (self.top, self.bottom, self.left, self.right) {
            (true, _, true, _) => CursorIcon::NwResize,
            (true, _, _, true) => CursorIcon::NeResize,
            (_, true, true, _) => CursorIcon::SwResize,
            (_, true, _, true) => CursorIcon::SeResize,
            (true, ..) => CursorIcon::NResize,
            (_, true, ..) => CursorIcon::SResize,
            (_, _, true, _) => CursorIcon::WResize,
            _ => CursorIcon::EResize,
        }
    }

    /// The size after dragging these edges by `delta`.
    pub fn resized(
        self,
        start: Size<i32, Logical>,
        delta: Point<i32, Logical>,
    ) -> Size<i32, Logical> {
        let grow = |from: i32, back: bool, forward: bool, by: i32| {
            let change = if back {
                -by
            } else if forward {
                by
            } else {
                0
            };
            (from + change).max(MINIMUM)
        };
        Size::from((
            grow(start.w, self.left, self.right, delta.x),
            grow(start.h, self.top, self.bottom, delta.y),
        ))
    }
}

/// A resize in progress, kept until the program has drawn its final size.
#[derive(Clone, Copy, Debug)]
pub struct Resize {
    pub edges: Edges,
    pub start: Rectangle<i32, Logical>,
    pub released: bool,
}

pub enum Drag {
    Move {
        window: Window,
        origin: Point<i32, Logical>,
    },
    Resize {
        window: Window,
        edges: Edges,
        size: Size<i32, Logical>,
    },
    /// Resizing in the mosaic moves the splits, and the neighbours with them.
    Mosaic {
        window: Window,
        edges: Edges,
        start: Area,
    },
}

pub struct DragGrab {
    start_data: GrabStartData<State>,
    drag: Drag,
}

impl State {
    /// Starts dragging `window` from where the pointer is.
    pub fn drag_move(&mut self, window: Window, start_data: GrabStartData<State>) {
        if crate::windows::installer(&window) {
            return;
        }
        let pointer_at = start_data.location;
        // Pulling a maximised or tiled window returns it to its own size, under the pointer.
        if memory(&window, |m| m.snap.is_some() || m.fullscreen) {
            let before = Rectangle::new(
                self.space.element_location(&window).unwrap_or_default(),
                window.geometry().size,
            );
            self.restore(&window);
            let width = window
                .toplevel()
                .and_then(|t| t.with_pending_state(|s| s.size))
                .map(|s| s.w);
            if let Some(width) = width {
                let along =
                    (pointer_at.x - f64::from(before.loc.x)) / f64::from(before.size.w.max(1));
                let x = (pointer_at.x - along * f64::from(width)).round() as i32;
                self.space
                    .map_element(window.clone(), (x, before.loc.y), false);
            }
        }
        let Some(origin) = self.space.element_location(&window) else {
            return;
        };
        let carried = window.clone();
        let grab = DragGrab {
            start_data,
            drag: Drag::Move { window, origin },
        };
        self.begin(grab, CursorIcon::Grabbing);
        self.carried = Some(carried);
    }

    pub fn drag_resize(&mut self, window: Window, edges: Edges, start_data: GrabStartData<State>) {
        if crate::windows::installer(&window) {
            return;
        }
        let Some(at) = self.space.element_location(&window) else {
            return;
        };
        let size = window.geometry().size;
        if self.mosaic.on && memory(&window, |m| m.tiled) {
            let start = Area {
                x: at.x,
                y: at.y,
                width: size.w,
                height: size.h,
            };
            let grab = DragGrab {
                start_data,
                drag: Drag::Mosaic {
                    window,
                    edges,
                    start,
                },
            };
            self.begin(grab, edges.cursor());
            return;
        }
        memory(&window, |m| {
            m.snap = None;
            m.fullscreen = false;
            m.resize = Some(Resize {
                edges,
                start: Rectangle::new(at, size),
                released: false,
            });
        });
        let grab = DragGrab {
            start_data,
            drag: Drag::Resize {
                window,
                edges,
                size,
            },
        };
        self.begin(grab, edges.cursor());
    }

    fn begin(&mut self, grab: DragGrab, cursor: CursorIcon) {
        let Some(pointer) = self.seat.get_pointer() else {
            return;
        };
        pointer.set_grab(self, grab, SERIAL_COUNTER.next_serial(), Focus::Clear);
        self.cursor = CursorImageStatus::Named(cursor);
        self.queue_redraw();
    }

    /// Keeps the edges that are not being dragged where they were.
    pub fn anchor_resize(&mut self, window: &Window) {
        let Some(resize) = memory(window, |m| m.resize) else {
            return;
        };
        let Some(mut at) = self.space.element_location(window) else {
            return;
        };
        let size = window.geometry().size;
        if resize.edges.left {
            at.x = resize.start.loc.x + resize.start.size.w - size.w;
        }
        if resize.edges.top {
            at.y = resize.start.loc.y + resize.start.size.h - size.h;
        }
        self.space.map_element(window.clone(), at, false);
        let still = window.toplevel().is_some_and(|t| {
            t.with_committed_state(|s| s.is_some_and(|s| s.states.contains(Toplevel::Resizing)))
        });
        if resize.released && !still {
            memory(window, |m| m.resize = None);
        }
    }
}

impl PointerGrab<State> for DragGrab {
    fn motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        _focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &MotionEvent,
    ) {
        handle.motion(data, None, event);
        let delta = (event.location - self.start_data.location).to_i32_round();
        match &self.drag {
            Drag::Move { window, origin } => {
                if !window.alive() || data.space.element_location(window).is_none() {
                    data.reset_edge();
                    return;
                }
                data.space
                    .map_element(window.clone(), *origin + delta, true);
                if !data.edge_motion(window, event.location) {
                    data.preview_drop(window, event.location);
                }
            }
            Drag::Mosaic {
                window,
                edges,
                start,
            } => {
                let mut frame = *start;
                if edges.left {
                    frame.x += delta.x;
                    frame.width -= delta.x;
                } else if edges.right {
                    frame.width += delta.x;
                }
                if edges.top {
                    frame.y += delta.y;
                    frame.height -= delta.y;
                } else if edges.bottom {
                    frame.height += delta.y;
                }
                let pulled = Pulled {
                    left: edges.left,
                    right: edges.right,
                    top: edges.top,
                    bottom: edges.bottom,
                };
                data.resize_in_mosaic(window, pulled, frame);
            }
            Drag::Resize {
                window,
                edges,
                size,
            } => {
                if let Some(toplevel) = window.toplevel() {
                    toplevel.with_pending_state(|state| {
                        state.states.set(Toplevel::Resizing);
                        state.states.unset(Toplevel::Maximized);
                        state.size = Some(edges.resized(*size, delta));
                    });
                    toplevel.send_pending_configure();
                }
            }
        }
        data.queue_redraw();
    }

    fn relative_motion(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        focus: Option<(WlSurface, Point<f64, Logical>)>,
        event: &RelativeMotionEvent,
    ) {
        handle.relative_motion(data, focus, event);
    }

    fn button(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        event: &ButtonEvent,
    ) {
        handle.button(data, event);
        if handle.current_pressed().is_empty() {
            if let Drag::Move { window, origin } = &self.drag {
                let from = Rectangle::new(*origin, window.geometry().size);
                let at = handle.current_location();
                if data.defer_edge_drop(window, at, from) {
                    // Hit-test only after the new desktop is active.
                    handle.unset_grab(self, data, event.serial, event.time, false);
                    return;
                }
                data.reset_edge();
                if window.alive() && data.space.element_location(window).is_some() {
                    data.drop_window(window, at, from);
                }
            }
            handle.unset_grab(self, data, event.serial, event.time, true);
        }
    }

    fn unset(&mut self, data: &mut State) {
        if let Drag::Resize { window, .. } = &self.drag {
            memory(window, |m| {
                if let Some(resize) = &mut m.resize {
                    resize.released = true;
                }
            });
            if let Some(toplevel) = window.toplevel() {
                toplevel.with_pending_state(|state| {
                    state.states.unset(Toplevel::Resizing);
                });
                toplevel.send_pending_configure();
            }
        }
        match &self.drag {
            Drag::Move { window, .. }
            | Drag::Resize { window, .. }
            | Drag::Mosaic { window, .. } => data.refresh_window_scale(window),
        }
        if let Drag::Move { window, origin } = &self.drag {
            data.end_edge_drag(window, *origin);
        }
        data.carried = None;
        data.mosaic.picker = Default::default();
        data.preview = None;
        data.cursor = CursorImageStatus::default_named();
        data.queue_redraw();
    }

    fn start_data(&self) -> &GrabStartData<State> {
        &self.start_data
    }

    fn axis(
        &mut self,
        data: &mut State,
        handle: &mut PointerInnerHandle<'_, State>,
        details: AxisFrame,
    ) {
        handle.axis(data, details);
    }

    fn frame(&mut self, data: &mut State, handle: &mut PointerInnerHandle<'_, State>) {
        handle.frame(data);
    }

    fn gesture_swipe_begin(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GestureSwipeBeginEvent,
    ) {
        h.gesture_swipe_begin(d, e);
    }

    fn gesture_swipe_update(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GestureSwipeUpdateEvent,
    ) {
        h.gesture_swipe_update(d, e);
    }

    fn gesture_swipe_end(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GestureSwipeEndEvent,
    ) {
        h.gesture_swipe_end(d, e);
    }

    fn gesture_pinch_begin(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GesturePinchBeginEvent,
    ) {
        h.gesture_pinch_begin(d, e);
    }

    fn gesture_pinch_update(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GesturePinchUpdateEvent,
    ) {
        h.gesture_pinch_update(d, e);
    }

    fn gesture_pinch_end(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GesturePinchEndEvent,
    ) {
        h.gesture_pinch_end(d, e);
    }

    fn gesture_hold_begin(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GestureHoldBeginEvent,
    ) {
        h.gesture_hold_begin(d, e);
    }

    fn gesture_hold_end(
        &mut self,
        d: &mut State,
        h: &mut PointerInnerHandle<'_, State>,
        e: &GestureHoldEndEvent,
    ) {
        h.gesture_hold_end(d, e);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_corner_is_dragged() {
        let edges = Edges::nearest((10.0, 500.0).into(), (800, 600).into());
        assert_eq!(
            edges,
            Edges {
                top: false,
                bottom: true,
                left: true,
                right: false
            }
        );
    }

    #[test]
    fn dragging_left_and_up_grows_from_that_corner() {
        let edges = Edges {
            top: true,
            left: true,
            ..Edges::default()
        };
        assert_eq!(
            edges.resized((800, 600).into(), (-50, -20).into()),
            Size::from((850, 620))
        );
    }

    #[test]
    fn a_window_keeps_a_minimum_size() {
        let edges = Edges {
            right: true,
            bottom: true,
            ..Edges::default()
        };
        assert_eq!(
            edges.resized((800, 600).into(), (-9000, -9000).into()),
            Size::from((MINIMUM, MINIMUM))
        );
    }
}
