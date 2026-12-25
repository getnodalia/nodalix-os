// SPDX-License-Identifier: GPL-3.0-or-later
//! Taking a picture of each screen, or of one window, from the compositor
//! (`ext-image-copy-capture`).

use std::error::Error;

use smithay_client_toolkit::{
    delegate_registry,
    output::{OutputHandler, OutputState},
    reexports::client::{
        Connection, Dispatch, EventQueue, QueueHandle, WEnum,
        globals::{GlobalList, registry_queue_init},
        protocol::{wl_output, wl_shm},
    },
    registry::{ProvidesRegistryState, RegistryState},
    registry_handlers,
    shm::{Shm, ShmHandler, slot::SlotPool},
};
use wayland_protocols::ext::{
    foreign_toplevel_list::v1::client::{
        ext_foreign_toplevel_handle_v1::{self, ExtForeignToplevelHandleV1},
        ext_foreign_toplevel_list_v1::{self, ExtForeignToplevelListV1},
    },
    image_capture_source::v1::client::{
        ext_foreign_toplevel_image_capture_source_manager_v1::ExtForeignToplevelImageCaptureSourceManagerV1,
        ext_image_capture_source_v1::ExtImageCaptureSourceV1,
        ext_output_image_capture_source_manager_v1::ExtOutputImageCaptureSourceManagerV1,
    },
    image_copy_capture::v1::client::{
        ext_image_copy_capture_frame_v1::{self, ExtImageCopyCaptureFrameV1},
        ext_image_copy_capture_manager_v1::{ExtImageCopyCaptureManagerV1, Options},
        ext_image_copy_capture_session_v1::{self, ExtImageCopyCaptureSessionV1},
    },
};

/// A picture in straight RGBA, four bytes a dot.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What one screen showed, with the screen's name.
pub struct Screen {
    pub name: String,
    pub picture: Picture,
}

impl Picture {
    /// The part of the picture inside a rectangle of dots, cut to what there is.
    pub fn part(&self, left: u32, top: u32, width: u32, height: u32) -> Picture {
        let left = left.min(self.width);
        let top = top.min(self.height);
        let width = width.min(self.width - left);
        let height = height.min(self.height - top);
        let row = self.width as usize * 4;
        let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
        for line in top..top + height {
            let from = line as usize * row + left as usize * 4;
            rgba.extend_from_slice(&self.rgba[from..from + width as usize * 4]);
        }
        Picture {
            width,
            height,
            rgba,
        }
    }
}

/// Turns the compositor's blue, green, red rows into straight RGBA. A screen is solid; a
/// window keeps how see-through it is, undoing the multiplying of its colours by it.
pub fn straight(bgra: &[u8], width: u32, height: u32, stride: u32, solid: bool) -> Vec<u8> {
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    for line in bgra.chunks(stride as usize).take(height as usize) {
        for dot in line.chunks_exact(4).take(width as usize) {
            let [blue, green, red, alpha] = [dot[0], dot[1], dot[2], dot[3]];
            let alpha = if solid { 255 } else { alpha };
            let part = |value: u8| match alpha {
                0 => 0,
                255 => value,
                _ => (u16::from(value) * 255 / u16::from(alpha)).min(255) as u8,
            };
            rgba.extend_from_slice(&[part(red), part(green), part(blue), alpha]);
        }
    }
    rgba
}

/// Marks what this program asked the compositor for.
struct Tag;

/// One thing a picture is being taken of.
#[derive(Default)]
struct Wanted {
    size: (u32, u32),
    format: Option<wl_shm::Format>,
    described: bool,
    ready: bool,
    failed: bool,
}

struct Grabber {
    registry: RegistryState,
    outputs: OutputState,
    shm: Shm,
    wanted: Vec<Wanted>,
    /// The open windows and their names, when one of them is wanted.
    windows: Vec<(ExtForeignToplevelHandleV1, String)>,
}

fn connect() -> Result<(GlobalList, EventQueue<Grabber>, Grabber), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Grabber>(&connection)?;
    let handle = queue.handle();
    let mut grabber = Grabber {
        registry: RegistryState::new(&globals),
        outputs: OutputState::new(&globals, &handle),
        shm: Shm::bind(&globals, &handle)?,
        wanted: Vec::new(),
        windows: Vec::new(),
    };
    // The screens tell their names.
    queue.roundtrip(&mut grabber)?;
    Ok((globals, queue, grabber))
}

/// Takes the pictures of the sources, in their order.
fn take(
    globals: &GlobalList,
    queue: &mut EventQueue<Grabber>,
    grabber: &mut Grabber,
    sources: &[ExtImageCaptureSourceV1],
    solid: bool,
) -> Result<Vec<Picture>, Box<dyn Error>> {
    let handle = queue.handle();
    let manager: ExtImageCopyCaptureManagerV1 = globals.bind(&handle, 1..=1, Tag)?;
    grabber.wanted = sources.iter().map(|_| Wanted::default()).collect();
    let sessions: Vec<ExtImageCopyCaptureSessionV1> = sources
        .iter()
        .enumerate()
        .map(|(index, source)| manager.create_session(source, Options::empty(), &handle, index))
        .collect();
    while !grabber.wanted.iter().all(|w| w.described || w.failed) {
        queue.blocking_dispatch(grabber)?;
    }
    let mut pool = SlotPool::new(4096, &grabber.shm)?;
    let mut buffers = Vec::new();
    for (index, session) in sessions.iter().enumerate() {
        let wanted = &grabber.wanted[index];
        let (width, height) = wanted.size;
        let format = wanted.format.ok_or("no format that can be read")?;
        let side = |value: u32| i32::try_from(value);
        let (buffer, _) =
            pool.create_buffer(side(width)?, side(height)?, side(width * 4)?, format)?;
        let frame = session.create_frame(&handle, index);
        frame.attach_buffer(buffer.wl_buffer());
        frame.damage_buffer(0, 0, side(width)?, side(height)?);
        frame.capture();
        buffers.push((buffer, frame));
    }
    while !grabber.wanted.iter().all(|w| w.ready || w.failed) {
        queue.blocking_dispatch(grabber)?;
    }
    let mut pictures = Vec::new();
    for (index, (buffer, frame)) in buffers.iter().enumerate() {
        let wanted = &grabber.wanted[index];
        if wanted.failed {
            return Err("the compositor could not take the picture".into());
        }
        let (width, height) = wanted.size;
        let canvas = buffer
            .canvas(&mut pool)
            .ok_or("the picture's memory is gone")?;
        pictures.push(Picture {
            width,
            height,
            rgba: straight(canvas, width, height, width * 4, solid),
        });
        frame.destroy();
    }
    for session in sessions {
        session.destroy();
    }
    Ok(pictures)
}

/// What every screen shows.
pub fn screens() -> Result<Vec<Screen>, Box<dyn Error>> {
    let (globals, mut queue, mut grabber) = connect()?;
    let handle = queue.handle();
    let manager: ExtOutputImageCaptureSourceManagerV1 = globals.bind(&handle, 1..=1, Tag)?;
    let mut names = Vec::new();
    let mut sources = Vec::new();
    for output in grabber.outputs.outputs() {
        let name = grabber.outputs.info(&output).and_then(|info| info.name);
        names.push(name.unwrap_or_default());
        sources.push(manager.create_source(&output, &handle, Tag));
    }
    let pictures = take(&globals, &mut queue, &mut grabber, &sources, true)?;
    Ok(names
        .into_iter()
        .zip(pictures)
        .map(|(name, picture)| Screen { name, picture })
        .collect())
}

/// What one window shows, by its name in the list of windows.
pub fn window(identifier: &str) -> Result<Picture, Box<dyn Error>> {
    let (globals, mut queue, mut grabber) = connect()?;
    let handle = queue.handle();
    let _list: ExtForeignToplevelListV1 = globals.bind(&handle, 1..=1, Tag)?;
    let manager: ExtForeignToplevelImageCaptureSourceManagerV1 =
        globals.bind(&handle, 1..=1, Tag)?;
    queue.roundtrip(&mut grabber)?;
    queue.roundtrip(&mut grabber)?;
    let window = grabber
        .windows
        .iter()
        .find(|(_, name)| name == identifier)
        .map(|(window, _)| window.clone())
        .ok_or("that window is gone")?;
    let source = manager.create_source(&window, &handle, Tag);
    let pictures = take(&globals, &mut queue, &mut grabber, &[source], false)?;
    pictures
        .into_iter()
        .next()
        .ok_or_else(|| "nothing was taken".into())
}

impl Dispatch<ExtImageCopyCaptureSessionV1, usize> for Grabber {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureSessionV1,
        event: ext_image_copy_capture_session_v1::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(wanted) = state.wanted.get_mut(index) else {
            return;
        };
        match event {
            ext_image_copy_capture_session_v1::Event::BufferSize { width, height } => {
                wanted.size = (width, height);
            }
            ext_image_copy_capture_session_v1::Event::ShmFormat {
                format: WEnum::Value(format),
            } => {
                let readable =
                    matches!(format, wl_shm::Format::Argb8888 | wl_shm::Format::Xrgb8888);
                // With transparency when there is the choice.
                if readable && wanted.format != Some(wl_shm::Format::Argb8888) {
                    wanted.format = Some(format);
                }
            }
            ext_image_copy_capture_session_v1::Event::Done => wanted.described = true,
            ext_image_copy_capture_session_v1::Event::Stopped => wanted.failed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtImageCopyCaptureFrameV1, usize> for Grabber {
    fn event(
        state: &mut Self,
        _: &ExtImageCopyCaptureFrameV1,
        event: ext_image_copy_capture_frame_v1::Event,
        &index: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(wanted) = state.wanted.get_mut(index) else {
            return;
        };
        match event {
            ext_image_copy_capture_frame_v1::Event::Ready => wanted.ready = true,
            ext_image_copy_capture_frame_v1::Event::Failed { .. } => wanted.failed = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtForeignToplevelListV1, Tag> for Grabber {
    fn event(
        state: &mut Self,
        _: &ExtForeignToplevelListV1,
        event: ext_foreign_toplevel_list_v1::Event,
        _: &Tag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_list_v1::Event::Toplevel { toplevel } = event {
            state.windows.push((toplevel, String::new()));
        }
    }

    smithay_client_toolkit::reexports::client::event_created_child!(Grabber, ExtForeignToplevelListV1, [
        ext_foreign_toplevel_list_v1::EVT_TOPLEVEL_OPCODE => (ExtForeignToplevelHandleV1, Tag),
    ]);
}

impl Dispatch<ExtForeignToplevelHandleV1, Tag> for Grabber {
    fn event(
        state: &mut Self,
        window: &ExtForeignToplevelHandleV1,
        event: ext_foreign_toplevel_handle_v1::Event,
        _: &Tag,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let ext_foreign_toplevel_handle_v1::Event::Identifier { identifier } = event
            && let Some((_, name)) = state.windows.iter_mut().find(|(known, _)| known == window)
        {
            *name = identifier;
        }
    }
}

/// The objects that only ask and are never told anything that matters here.
macro_rules! silent {
    ($($interface:ty),*) => {$(
        impl Dispatch<$interface, Tag> for Grabber {
            fn event(
                _: &mut Self,
                _: &$interface,
                _: <$interface as smithay_client_toolkit::reexports::client::Proxy>::Event,
                _: &Tag,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

silent!(
    ExtImageCopyCaptureManagerV1,
    ExtOutputImageCaptureSourceManagerV1,
    ExtForeignToplevelImageCaptureSourceManagerV1,
    ExtImageCaptureSourceV1
);

impl ShmHandler for Grabber {
    fn shm_state(&mut self) -> &mut Shm {
        &mut self.shm
    }
}

impl OutputHandler for Grabber {
    fn output_state(&mut self) -> &mut OutputState {
        &mut self.outputs
    }

    fn new_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn update_output(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}

    fn output_destroyed(&mut self, _: &Connection, _: &QueueHandle<Self>, _: wl_output::WlOutput) {}
}

impl ProvidesRegistryState for Grabber {
    fn registry(&mut self) -> &mut RegistryState {
        &mut self.registry
    }

    registry_handlers![OutputState];
}

delegate_registry!(Grabber);
smithay_client_toolkit::delegate_dispatch2!(Grabber);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_are_read_past_their_padding_and_turned_round() {
        // Two rows of one dot, each followed by four bytes of nothing.
        let bgra = [1, 2, 3, 0, 9, 9, 9, 9, 4, 5, 6, 0, 9, 9, 9, 9];
        assert_eq!(straight(&bgra, 1, 2, 8, true), [3, 2, 1, 255, 6, 5, 4, 255]);
    }

    #[test]
    fn a_windows_see_through_parts_get_their_colours_back() {
        let bgra = [0, 0, 64, 128, 0, 0, 0, 0];
        assert_eq!(
            straight(&bgra, 2, 1, 8, false),
            [127, 0, 0, 128, 0, 0, 0, 0]
        );
    }

    #[test]
    fn a_part_is_cut_to_what_there_is() {
        let picture = Picture {
            width: 3,
            height: 2,
            rgba: (0..24).collect(),
        };
        let part = picture.part(1, 1, 9, 9);
        assert_eq!((part.width, part.height), (2, 1));
        assert_eq!(part.rgba, (16..24).collect::<Vec<u8>>());
        assert_eq!(picture.part(5, 0, 1, 1).rgba, Vec::<u8>::new());
    }
}
