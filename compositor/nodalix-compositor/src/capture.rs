// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking pictures of the screens and of windows (`ext-image-copy-capture`), for screenshots and
//! for sharing the screen.
//!
//! The first picture a program asks for is drawn at once. The next ones are drawn when what it
//! looks at has changed, so that sharing a screen on which nothing moves costs nothing.

use std::time::Duration;

use smithay::{
    backend::{
        allocator::{Fourcc, Modifier},
        drm::DrmNode,
        renderer::{
            Bind, ExportMem, Offscreen,
            damage::OutputDamageTracker,
            element::{AsRenderElements, surface::WaylandSurfaceRenderElement},
            gles::{GlesRenderer, GlesTexture},
        },
    },
    desktop::Window,
    output::{Output, WeakOutput},
    reexports::wayland_server::protocol::wl_shm,
    utils::{Buffer, Clock, Monotonic, Physical, Point, Rectangle, Scale, Size, Transform},
    wayland::{
        dmabuf::get_dmabuf,
        foreign_toplevel_list::ForeignToplevelHandle,
        image_capture_source::{
            ImageCaptureSource, ImageCaptureSourceHandler, ImageCaptureSourceState,
            OutputCaptureSourceHandler, OutputCaptureSourceState, ToplevelCaptureSourceHandler,
            ToplevelCaptureSourceState,
        },
        image_copy_capture::{
            BufferConstraints, CaptureFailureReason, DmabufConstraints, Frame,
            ImageCopyCaptureHandler, ImageCopyCaptureState, Session, SessionRef,
        },
        shm::with_buffer_contents_mut,
    },
};

use crate::{State, binds::Shot, cursor::Cursors, render, trust, windows::memory};

/// What a source was made from.
enum Source {
    Screen(WeakOutput),
    /// The window's name in the list of windows.
    Window(String),
}

/// A program that is taking pictures.
struct Watcher {
    /// Kept: dropping it tells the program there are no more.
    session: Session,
    /// The size it was last told its buffers must have.
    told: Size<i32, Buffer>,
    /// How far the screen had changed when it was last served. `None` until then.
    seen: Option<u64>,
    frame: Option<Frame>,
}

/// The graphics card's node and the formats, with their layouts, it can draw into.
pub type Card = (DrmNode, Vec<(Fourcc, Vec<Modifier>)>);

pub struct Capture {
    pub sources: ImageCaptureSourceState,
    pub screen_sources: OutputCaptureSourceState,
    pub window_sources: ToplevelCaptureSourceState,
    pub copy: ImageCopyCaptureState,
    watchers: Vec<Watcher>,
    /// How many times each screen has changed.
    changes: Vec<(WeakOutput, u64)>,
    /// What buffers on the graphics card may look like, where they can be drawn into.
    pub card: Option<Card>,
    /// The pointer's pictures, for those who ask for it to be in theirs.
    cursors: Option<Cursors>,
}

impl Capture {
    pub fn new(display: &smithay::reexports::wayland_server::DisplayHandle) -> Self {
        Self {
            sources: ImageCaptureSourceState::new(),
            screen_sources: OutputCaptureSourceState::new_with_filter::<State, _>(
                display,
                trust::may_capture,
            ),
            window_sources: ToplevelCaptureSourceState::new_with_filter::<State, _>(
                display,
                trust::may_capture,
            ),
            copy: ImageCopyCaptureState::new_with_filter::<State, _>(display, trust::may_capture),
            watchers: Vec::new(),
            changes: Vec::new(),
            card: None,
            cursors: None,
        }
    }

    fn changes_of(&self, output: &Output) -> u64 {
        self.changes
            .iter()
            .find(|(seen, _)| seen == output)
            .map_or(0, |(_, count)| *count)
    }

    fn changed(&mut self, output: &Output) {
        self.changes.retain(|(seen, _)| seen.upgrade().is_some());
        match self.changes.iter_mut().find(|(seen, _)| seen == output) {
            Some((_, count)) => *count += 1,
            None => self.changes.push((output.downgrade(), 1)),
        }
    }
}

/// Whether a program that was last served at `seen` is owed a picture of a screen that has
/// changed `now` times.
fn due(seen: Option<u64>, now: u64) -> bool {
    seen.is_none_or(|seen| now > seen)
}

/// Copies a picture of rows of `row` bytes into a buffer whose rows may be further apart.
/// Returns whether both were large enough.
fn copy_rows(
    picture: &[u8],
    row: usize,
    into: &mut [u8],
    offset: usize,
    stride: usize,
    rows: usize,
) -> bool {
    if row == 0 || stride < row || picture.len() < row * rows {
        return false;
    }
    for (index, line) in picture.chunks_exact(row).take(rows).enumerate() {
        let Some(target) = into.get_mut(offset + index * stride..offset + index * stride + row)
        else {
            return false;
        };
        target.copy_from_slice(line);
    }
    true
}

fn source_of(source: &ImageCaptureSource) -> Option<&Source> {
    source.user_data().get::<Source>()
}

impl State {
    /// Starts the screenshot program on what the keys asked for.
    pub fn capture_screen(&mut self, shot: Shot, window: Option<Window>) {
        let program = std::env::current_exe()
            .ok()
            .map(|engine| engine.with_file_name("nodalix-capture"));
        let Some(program) = program.as_deref().and_then(|program| program.to_str()) else {
            return tracing::warn!("nothing to take screenshots with");
        };
        match shot {
            Shot::Marked => self.spawn(program),
            Shot::Screens => self.spawn_with(program, &["--screen"]),
            Shot::Window => {
                let name = window.and_then(|window| {
                    memory(&window, |m| {
                        m.listed.as_ref().map(|handle| handle.identifier())
                    })
                });
                if let Some(name) = name {
                    self.spawn_with(program, &["--window", &name]);
                }
            }
        }
    }

    /// The window a source was made from, if it is still open.
    fn captured_window(&self, name: &str) -> Option<Window> {
        self.all_windows().into_iter().find(|window| {
            memory(window, |m| {
                m.listed
                    .as_ref()
                    .is_some_and(|handle| handle.identifier() == name)
            })
        })
    }

    /// The screen a source is drawn from, how large its picture is and at what scale.
    fn captured(&self, source: &ImageCaptureSource) -> Option<(Output, Size<i32, Physical>, f64)> {
        match source_of(source)? {
            Source::Screen(output) => {
                let output = output.upgrade()?;
                let size = output.current_mode()?.size;
                let scale = output.current_scale().fractional_scale();
                Some((output, size, scale))
            }
            Source::Window(name) => {
                let window = self.captured_window(name)?;
                let output = self
                    .space
                    .outputs_for_element(&window)
                    .into_iter()
                    .next()
                    .or_else(|| self.space.outputs().next().cloned())?;
                let scale = output.current_scale().fractional_scale();
                let size = window.geometry().size.to_f64().to_physical(scale);
                Some((output, size.to_i32_round(), scale))
            }
        }
    }

    /// Draws the pictures that are owed of a screen and of the windows on it. `changed` says
    /// whether this time it showed something new.
    pub fn serve_captures(&mut self, renderer: &mut GlesRenderer, output: &Output, changed: bool) {
        if changed {
            self.capture.changed(output);
        }
        if self.capture.watchers.iter().all(|w| w.frame.is_none()) {
            return;
        }
        let now = self.capture.changes_of(output);
        for index in 0..self.capture.watchers.len() {
            let watcher = &self.capture.watchers[index];
            if watcher.frame.is_none() || !due(watcher.seen, now) {
                continue;
            }
            let source = watcher.session.source();
            let cursor = watcher.session.draw_cursor();
            let Some((shown_on, size, scale)) = self.captured(&source) else {
                if let Some(frame) = self.capture.watchers[index].frame.take() {
                    frame.fail(CaptureFailureReason::Stopped);
                }
                continue;
            };
            if shown_on != *output {
                continue;
            }
            let size_of_buffer = Size::<i32, Buffer>::from((size.w, size.h));
            let Some(frame) = self.capture.watchers[index].frame.take() else {
                continue;
            };
            if size_of_buffer != self.capture.watchers[index].told {
                // The screen or the window has another size: its buffers must too.
                let constraints = self.constraints(size_of_buffer);
                let watcher = &mut self.capture.watchers[index];
                watcher.session.update_constraints(constraints);
                watcher.told = size_of_buffer;
                frame.fail(CaptureFailureReason::BufferConstraints);
                continue;
            }
            let elements = match source_of(&source) {
                Some(Source::Window(name)) => self.window_picture(renderer, name, scale),
                _ => {
                    let mut elements = Vec::new();
                    if cursor {
                        let mut cursors = self.capture.cursors.take().unwrap_or_else(Cursors::new);
                        elements = self.pointer_elements(renderer, &mut cursors, output);
                        self.capture.cursors = Some(cursors);
                    }
                    elements.extend(self.screen_elements(renderer, output));
                    elements
                }
            };
            match draw_into(renderer, &frame, size, scale, &elements) {
                Ok(()) => {
                    self.capture.watchers[index].seen = Some(now);
                    let time: Duration = Clock::<Monotonic>::new().now().into();
                    frame.success(Transform::Normal, None, time);
                }
                Err(error) => {
                    tracing::warn!(%error, "could not take a picture");
                    frame.fail(CaptureFailureReason::Unknown);
                }
            }
        }
    }

    /// A window alone, with its menus, on nothing.
    fn window_picture(
        &self,
        renderer: &mut GlesRenderer,
        name: &str,
        scale: f64,
    ) -> Vec<render::Frame> {
        let Some(window) = self.captured_window(name) else {
            return Vec::new();
        };
        let corner: Point<i32, Physical> = window
            .geometry()
            .loc
            .to_f64()
            .to_physical(scale)
            .to_i32_round();
        AsRenderElements::<GlesRenderer>::render_elements::<
            WaylandSurfaceRenderElement<GlesRenderer>,
        >(
            &window,
            renderer,
            Point::default() - corner,
            Scale::from(scale),
            1.0,
        )
        .into_iter()
        .map(render::Frame::Surface)
        .collect()
    }

    fn constraints(&self, size: Size<i32, Buffer>) -> BufferConstraints {
        BufferConstraints {
            size,
            shm: vec![wl_shm::Format::Xrgb8888, wl_shm::Format::Argb8888],
            dma: self
                .capture
                .card
                .as_ref()
                .map(|(node, formats)| DmabufConstraints {
                    node: *node,
                    formats: formats.clone(),
                }),
        }
    }
}

/// Draws into the buffer of a frame, on the graphics card or in memory.
fn draw_into(
    renderer: &mut GlesRenderer,
    frame: &Frame,
    size: Size<i32, Physical>,
    scale: f64,
    elements: &[render::Frame],
) -> Result<(), Box<dyn std::error::Error>> {
    let buffer = frame.buffer();
    let mut tracker = OutputDamageTracker::new(size, scale, Transform::Normal);
    let clear = [0.0, 0.0, 0.0, 0.0];
    if let Ok(dmabuf) = get_dmabuf(&buffer) {
        let mut dmabuf = dmabuf.clone();
        let mut target = renderer.bind(&mut dmabuf)?;
        let drawn = tracker.render_output(renderer, &mut target, 0, elements, clear)?;
        // The program reads it as soon as it is told.
        let _ = drawn.sync.wait();
        return Ok(());
    }
    let region = Size::<i32, Buffer>::from((size.w, size.h));
    let mut texture: GlesTexture = renderer.create_buffer(Fourcc::Abgr8888, region)?;
    let mut target = renderer.bind(&mut texture)?;
    let drawn = tracker.render_output(renderer, &mut target, 0, elements, clear)?;
    let _ = drawn.sync.wait();
    let mapping =
        renderer.copy_framebuffer(&target, Rectangle::from_size(region), Fourcc::Argb8888)?;
    let picture = renderer.map_texture(&mapping)?;
    let row = usize::try_from(size.w)? * 4;
    let rows = usize::try_from(size.h)?;
    let copied = with_buffer_contents_mut(&buffer, |pointer, length, data| {
        // SAFETY: the memory is the program's buffer, mapped for as long as this runs.
        let into = unsafe { std::slice::from_raw_parts_mut(pointer, length) };
        let offset = usize::try_from(data.offset).unwrap_or(usize::MAX);
        let stride = usize::try_from(data.stride).unwrap_or(0);
        copy_rows(picture, row, into, offset, stride, rows)
    })?;
    if copied {
        Ok(())
    } else {
        Err("the buffer is too small".into())
    }
}

impl ImageCaptureSourceHandler for State {}

impl OutputCaptureSourceHandler for State {
    fn output_capture_source_state(&mut self) -> &mut OutputCaptureSourceState {
        &mut self.capture.screen_sources
    }

    fn output_source_created(&mut self, source: ImageCaptureSource, output: &Output) {
        source
            .user_data()
            .insert_if_missing_threadsafe(|| Source::Screen(output.downgrade()));
    }
}

impl ToplevelCaptureSourceHandler for State {
    fn toplevel_capture_source_state(&mut self) -> &mut ToplevelCaptureSourceState {
        &mut self.capture.window_sources
    }

    fn toplevel_source_created(
        &mut self,
        source: ImageCaptureSource,
        toplevel: ForeignToplevelHandle,
    ) {
        source
            .user_data()
            .insert_if_missing_threadsafe(|| Source::Window(toplevel.identifier()));
    }
}

impl ImageCopyCaptureHandler for State {
    fn image_copy_capture_state(&mut self) -> &mut ImageCopyCaptureState {
        &mut self.capture.copy
    }

    fn capture_constraints(&mut self, source: &ImageCaptureSource) -> Option<BufferConstraints> {
        let (_, size, _) = self.captured(source)?;
        Some(self.constraints((size.w, size.h).into()))
    }

    fn new_session(&mut self, session: Session) {
        let told = session
            .current_constraints()
            .map(|constraints| constraints.size)
            .unwrap_or_default();
        self.capture.watchers.push(Watcher {
            session,
            told,
            seen: None,
            frame: None,
        });
    }

    fn frame(&mut self, session: &SessionRef, frame: Frame) {
        let Some(watcher) = self
            .capture
            .watchers
            .iter_mut()
            .find(|watcher| watcher.session.as_ref() == *session)
        else {
            frame.fail(CaptureFailureReason::Stopped);
            return;
        };
        watcher.frame = Some(frame);
        // Drawn at the next turn if a picture is already owed.
        self.queue_redraw();
    }

    fn session_destroyed(&mut self, session: SessionRef) {
        self.capture
            .watchers
            .retain(|watcher| watcher.session.as_ref() != session);
        self.capture.copy.cleanup();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_owed_the_first_time_and_after_a_change() {
        assert!(due(None, 0));
        assert!(!due(Some(3), 3));
        assert!(due(Some(3), 4));
    }

    #[test]
    fn rows_are_copied_where_the_buffer_has_them() {
        let picture = [1, 2, 3, 4, 5, 6, 7, 8];
        let mut buffer = [0; 14];
        assert!(copy_rows(&picture, 4, &mut buffer, 2, 6, 2));
        assert_eq!(buffer, [0, 0, 1, 2, 3, 4, 0, 0, 5, 6, 7, 8, 0, 0]);
    }

    #[test]
    fn a_buffer_too_small_is_refused() {
        let picture = [0; 8];
        let mut buffer = [0; 7];
        assert!(!copy_rows(&picture, 4, &mut buffer, 0, 4, 2));
        assert!(!copy_rows(&picture, 4, &mut buffer, 0, 2, 1));
    }
}
