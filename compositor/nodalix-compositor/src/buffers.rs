// SPDX-License-Identifier: GPL-3.0-or-later
//! How programs hand over the pictures they draw with the graphics card.

use smithay::{
    backend::allocator::Format,
    reexports::{
        wayland_protocols::wp::linux_dmabuf::zv1::server::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1,
        wayland_server::{DisplayHandle, GlobalDispatch},
    },
    wayland::{
        buffer::BufferHandler,
        dmabuf::{
            DmabufFeedbackBuilder, DmabufGlobal, DmabufGlobalData, DmabufHandler, DmabufState,
        },
    },
};

/// Offers programs to hand over buffers kept on the card, naming the card in use so that
/// they draw with it too. `card` is its device number, if it is known.
pub fn announce<D>(
    buffers: &mut DmabufState,
    display: &DisplayHandle,
    card: Option<u64>,
    formats: impl IntoIterator<Item = Format>,
) where
    D: GlobalDispatch<ZwpLinuxDmabufV1, DmabufGlobalData> + BufferHandler + DmabufHandler + 'static,
{
    let formats: Vec<Format> = formats.into_iter().collect();
    let feedback = card.and_then(|card| {
        DmabufFeedbackBuilder::new(card, formats.iter().copied())
            .build()
            .inspect_err(|error| tracing::warn!(%error, "could not describe the card"))
            .ok()
    });
    let _: DmabufGlobal = match feedback {
        Some(feedback) => buffers.create_global_with_default_feedback::<D>(display, &feedback),
        None => {
            tracing::warn!("no card to name: programs may draw with the processor");
            buffers.create_global::<D>(display, formats)
        }
    };
}

#[cfg(test)]
mod tests {
    use std::{os::unix::net::UnixStream, sync::Arc};

    use smithay::{
        backend::allocator::{Fourcc, Modifier, dmabuf::Dmabuf},
        reexports::wayland_server::{Display, backend::ClientData, protocol::wl_buffer::WlBuffer},
        wayland::dmabuf::ImportNotifier,
    };
    use wayland_client::{Connection, Dispatch, QueueHandle, protocol::wl_registry};

    use super::*;

    struct Server(DmabufState);

    impl BufferHandler for Server {
        fn buffer_destroyed(&mut self, _buffer: &WlBuffer) {}
    }

    impl DmabufHandler for Server {
        fn dmabuf_state(&mut self) -> &mut DmabufState {
            &mut self.0
        }

        fn dmabuf_imported(&mut self, _: &DmabufGlobal, _: Dmabuf, _: ImportNotifier) {}
    }

    smithay::delegate_dispatch2!(Server);

    struct Quiet;

    impl ClientData for Quiet {}

    /// The version of the protocol a program is offered.
    #[derive(Default)]
    struct Offered(Option<u32>);

    impl Dispatch<wl_registry::WlRegistry, ()> for Offered {
        fn event(
            offered: &mut Self,
            _: &wl_registry::WlRegistry,
            event: wl_registry::Event,
            _: &(),
            _: &Connection,
            _: &QueueHandle<Self>,
        ) {
            if let wl_registry::Event::Global {
                interface, version, ..
            } = event
                && interface == "zwp_linux_dmabuf_v1"
            {
                offered.0 = Some(version);
            }
        }
    }

    fn offered(card: Option<u64>) -> Option<u32> {
        let mut display = Display::<Server>::new().expect("a server");
        let mut buffers = DmabufState::new();
        let format = Format {
            code: Fourcc::Argb8888,
            modifier: Modifier::Linear,
        };
        announce::<Server>(&mut buffers, &display.handle(), card, [format]);
        let mut server = Server(buffers);
        let (ours, theirs) = UnixStream::pair().expect("a pair of sockets");
        display
            .handle()
            .insert_client(theirs, Arc::new(Quiet))
            .expect("a client");
        let connection = Connection::from_socket(ours).expect("a connection");
        let mut queue = connection.new_event_queue();
        connection.display().get_registry(&queue.handle(), ());
        connection.flush().expect("sent");
        display.dispatch_clients(&mut server).expect("heard");
        display.flush_clients().expect("answered");
        let mut offered = Offered::default();
        queue.blocking_dispatch(&mut offered).expect("read");
        offered.0
    }

    #[test]
    fn programs_are_told_which_card_to_draw_with() {
        // Version 4 is the first that names the card. Below it Mesa, with no older way of
        // finding out, draws every OpenGL program with the processor.
        assert!(offered(Some(0xe280)) >= Some(4));
    }

    #[test]
    fn with_no_card_to_name_buffers_are_still_taken() {
        assert_eq!(offered(None), Some(3));
    }
}
