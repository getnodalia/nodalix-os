// SPDX-License-Identifier: GPL-3.0-or-later
//! Windows that move though their program has no part in it: one that was closed shrinks and
//! fades as a picture of its last moment, and one that changes size goes from where it was to
//! where it is going.

use std::time::{Duration, Instant};

use nodalia_theme::motion;
use smithay::{
    backend::{
        allocator::Fourcc,
        renderer::{
            Bind, Offscreen,
            damage::OutputDamageTracker,
            element::{
                AsRenderElements, Kind,
                surface::WaylandSurfaceRenderElement,
                texture::{TextureBuffer, TextureRenderElement},
                utils::RescaleRenderElement,
            },
            gles::{GlesRenderer, GlesTexture},
        },
    },
    desktop::Window,
    output::Output,
    reexports::calloop::timer::{TimeoutAction, Timer},
    utils::{Logical, Rectangle, Transform},
};

use crate::{
    State,
    anim::{self, between},
    render::Frame,
    windows::memory,
};

/// How long a window that was asked to change size is waited for before it moves anyway.
const PATIENCE: Duration = Duration::from_millis(200);

/// The picture of a window that has been closed.
pub struct Ghost {
    picture: TextureBuffer<GlesTexture>,
    /// Where it was, on the whole desktop.
    at: Rectangle<i32, Logical>,
    since: Instant,
}

/// A window on its way to another size or place.
#[derive(Clone, Copy)]
pub struct Morph {
    pub from: Rectangle<i32, Logical>,
    /// Identifies this resize so an earlier timer cannot release a newer one.
    requested: Instant,
    /// Nothing while the program has not drawn at its new size.
    pub since: Option<Instant>,
}

/// Draws a window as it is into a picture of its own.
fn picture(
    renderer: &mut GlesRenderer,
    window: &Window,
    scale: f64,
) -> Option<TextureBuffer<GlesTexture>> {
    let bbox = window.bbox();
    let size = bbox
        .size
        .to_f64()
        .to_physical_precise_round::<_, i32>(scale);
    if size.w < 1 || size.h < 1 {
        return None;
    }
    let origin = bbox.loc.to_f64().to_physical_precise_round::<_, i32>(scale);
    let elements = window.render_elements::<WaylandSurfaceRenderElement<GlesRenderer>>(
        renderer,
        (-origin.x, -origin.y).into(),
        scale.into(),
        1.0,
    );
    let mut texture: GlesTexture = renderer
        .create_buffer(Fourcc::Abgr8888, (size.w, size.h).into())
        .ok()?;
    let mut target = renderer.bind(&mut texture).ok()?;
    OutputDamageTracker::new(size, scale, Transform::Normal)
        .render_output(renderer, &mut target, 0, &elements, [0.0; 4])
        .ok()?;
    drop(target);
    Some(TextureBuffer::from_texture(
        renderer,
        texture,
        1,
        Transform::Normal,
        None,
    ))
}

impl State {
    /// Keeps a picture of a window that is about to go, to see it off.
    pub fn leave_ghost(&mut self, window: &Window) {
        if !self.animations.is_enabled() || self.lock.locked || self.overview_open() {
            return;
        }
        let Some(place) = self.space.element_location(window) else {
            return;
        };
        let Some(output) = self.output_of(window) else {
            return;
        };
        let scale = output.current_scale().fractional_scale();
        let bbox = window.bbox();
        let at = Rectangle::new(place - window.geometry().loc + bbox.loc, bbox.size);
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let Some(picture) = picture(backend.renderer(), window, scale) else {
            return;
        };
        if let Some(since) = self.animations.begin(motion::STATE) {
            self.ghosts.push(Ghost { picture, at, since });
        }
    }

    /// Forgets the pictures that have finished leaving.
    pub fn drop_ghosts(&mut self) {
        let now = Instant::now();
        self.ghosts
            .retain(|ghost| anim::progress(ghost.since, now, motion::STATE).is_some());
    }

    pub fn ghost_elements(&self, output: &Output) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let origin = self.space.output_geometry(output).unwrap_or_default().loc;
        let now = Instant::now();
        self.ghosts
            .iter()
            .filter_map(|ghost| {
                let done = anim::progress(ghost.since, now, motion::STATE)?;
                let look = anim::leaving(done);
                let at = ghost.at.loc - origin;
                let element = TextureRenderElement::from_texture_buffer(
                    at.to_f64().to_physical(scale),
                    &ghost.picture,
                    Some(look.opacity),
                    None,
                    Some(ghost.at.size),
                    Kind::Unspecified,
                );
                let middle =
                    (at + ghost.at.size.downscale(2).to_point()).to_physical_precise_round(scale);
                Some(Frame::Ghost(RescaleRenderElement::from_element(
                    element, middle, look.scale,
                )))
            })
            .collect()
    }

    /// Notes where a window is before it is asked to change.
    pub fn start_morph(&mut self, window: &Window, to: Rectangle<i32, Logical>) {
        let Some(place) = self.space.element_location(window) else {
            return;
        };
        if !self.animations.is_enabled() {
            memory(window, |m| m.morph = None);
            return;
        }
        let now = Rectangle::new(place, window.geometry().size);
        if now == to || now.size.is_empty() {
            return;
        }
        // Picked up from wherever it is being drawn.
        let from = self.drawn(window, now);
        // One that only moves has nothing to wait for.
        let since = (now.size == to.size)
            .then(|| self.animations.begin(motion::PANEL))
            .flatten();
        if now.size == to.size && since.is_none() {
            return;
        }
        let requested = Instant::now();
        memory(window, |m| {
            m.morph = Some(Morph {
                from,
                since,
                requested,
            })
        });
        if since.is_none() {
            let pending_window = window.clone();
            let waiting = self.loop_handle.insert_source(
                Timer::from_duration(PATIENCE),
                move |_, _, state| {
                    if memory(&pending_window, |m| {
                        m.morph.is_some_and(|active| active.requested == requested)
                    }) {
                        state.begin_morph(&pending_window);
                    }
                    TimeoutAction::Drop
                },
            );
            if let Err(error) = waiting {
                tracing::warn!(%error, "could not wait for a window");
                self.begin_morph(window);
            }
        }
    }

    /// Lets a window that is waiting to move do so.
    pub fn begin_morph(&mut self, window: &Window) {
        let Some(mut morph) = memory(window, |m| m.morph).filter(|m| m.since.is_none()) else {
            return;
        };
        morph.since = self.animations.begin(motion::PANEL);
        memory(window, |m| m.morph = morph.since.is_some().then_some(morph));
        self.queue_redraw();
    }

    /// Where a window that is at `now` is drawn on this frame.
    pub fn drawn(&self, window: &Window, now: Rectangle<i32, Logical>) -> Rectangle<i32, Logical> {
        let Some(morph) = memory(window, |m| m.morph) else {
            return now;
        };
        let Some(since) = morph.since else {
            return morph.from;
        };
        match anim::progress(since, Instant::now(), motion::PANEL) {
            Some(done) => between(morph.from, now, done),
            None => {
                memory(window, |m| m.morph = None);
                now
            }
        }
    }
}
