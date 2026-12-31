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
    anim::{self, Look},
    render::Frame,
    windows::memory,
};

mod trajectory;
pub use trajectory::{Morph, Pose};
use trajectory::{fold_target, snapshot_scale};

/// How long a window that was asked to change size is waited for before it moves anyway.
const PATIENCE: Duration = Duration::from_millis(200);

type Area = Rectangle<i32, Logical>;

pub struct Ghost {
    picture: TextureBuffer<GlesTexture>,
    id: u64,
    geometry: Area,
    bbox: Area,
    target: Option<Area>,
    from: Pose,
    /// Shared by all outputs and by an immediate reversal.
    shown: Pose,
    since: Instant,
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
    fn fold_destination(&self, output: &Output, screen: Area, window: Area) -> Area {
        fold_target(screen, self.dock_places(output).map(|p| p.0), window)
    }

    /// Keeps a picture of a window that is about to go, to see it off.
    pub fn leave_ghost(&mut self, window: &Window) {
        self.keep_ghost(window, false);
    }

    pub fn fold_ghost(&mut self, window: &Window) {
        self.keep_ghost(window, true);
    }

    fn keep_ghost(&mut self, window: &Window, folding: bool) {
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
        let geometry = window.geometry();
        if geometry.size.is_empty() {
            return;
        }
        let id = memory(window, |m| m.id);
        if self.ghosts.iter().any(|ghost| ghost.id == id) {
            return;
        }
        let at = Area::new(place, geometry.size);
        let from = self.visible_pose(window, at);
        if from.opacity <= 0.0 {
            return;
        }
        let target = self
            .space
            .output_geometry(&output)
            .filter(|_| folding)
            .map(|screen| self.fold_destination(&output, screen, at));
        let Some(backend) = self.backend.as_mut() else {
            return;
        };
        let scale = snapshot_scale(scale, geometry, from.rect, target);
        let Some(picture) = picture(backend.renderer(), window, scale) else {
            return;
        };
        if let Some(since) = self.animations.begin(motion::STATE) {
            self.ghosts.push(Ghost {
                picture,
                id,
                geometry,
                bbox,
                target,
                from,
                shown: from,
                since,
            });
        }
    }

    /// Reverse a fold from its current position even on a very quick second click.
    pub fn unfold(&mut self, window: &Window) {
        let id = memory(window, |m| m.id);
        let mut current = None;
        self.ghosts.retain(|ghost| {
            if ghost.id != id {
                return true;
            }
            if ghost.target.is_some() {
                current = Some(ghost.shown);
            }
            false
        });
        let Some(output) = self.output_of(window) else {
            return;
        };
        let Some(screen) = self.space.output_geometry(&output) else {
            return;
        };
        if let Some(since) = self.animations.begin(motion::PANEL) {
            let from = current
                .filter(|p| screen.overlaps(p.rect))
                .unwrap_or_else(|| {
                    Pose::hidden(self.fold_destination(&output, screen, window.geometry()))
                });
            memory(window, |m| {
                m.appeared = None;
                m.morph = Some(Morph {
                    from,
                    restoring: true,
                    requested: since,
                    since: Some(since),
                });
            });
        }
    }

    /// Sample once per frame, even when a window spans multiple outputs.
    pub fn update_ghosts(&mut self) {
        let now = self.animations.frame.at;
        self.ghosts.retain_mut(|ghost| {
            let Some(done) = anim::progress(ghost.since, now, motion::STATE) else {
                return false;
            };
            ghost.shown = ghost.from.leaving(ghost.target, done);
            true
        });
    }

    pub fn ghost_elements(&self, output: &Output) -> Vec<Frame> {
        let scale = output.current_scale().fractional_scale();
        let screen = self.space.output_geometry(output).unwrap_or_default();
        self.ghosts
            .iter()
            .filter_map(|ghost| {
                let drawn = ghost.shown.bounds(ghost.geometry, ghost.bbox);
                if !screen.overlaps(drawn) || ghost.shown.opacity <= 0.0 {
                    return None;
                }
                let at = drawn.loc - screen.loc;
                let element = TextureRenderElement::from_texture_buffer(
                    at.to_f64().to_physical(scale),
                    &ghost.picture,
                    Some(ghost.shown.opacity),
                    None,
                    Some(drawn.size),
                    Kind::Unspecified,
                );
                Some(Frame::Ghost(element))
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
        if now.size.is_empty()
            || (now == to && memory(window, |m| m.morph.is_none_or(|m| m.since.is_some())))
        {
            return;
        }
        // A second request can arrive between vblanks. Start at the last
        // presented frame. Apply the entrance separately throughout the move.
        let from = memory(window, |m| {
            Morph::at(&mut m.morph, now, self.animations.frame.at)
        });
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
                restoring: false,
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

    /// One transform for live surfaces, closing snapshots and the overview.
    /// The workspace's horizontal shift is applied separately for each output.
    pub fn visible_pose(&self, window: &Window, now: Area) -> Pose {
        let at = self.animations.frame.at;
        memory(window, |m| {
            let pose = Morph::at(&mut m.morph, now, at);
            if m.appeared.is_none() {
                return pose;
            }
            let look = Look::entrance(m.appeared, at);
            if look == Look::STILL {
                m.appeared = None;
            }
            pose.entering(look)
        })
    }
}
