// SPDX-License-Identifier: GPL-3.0-or-later
//! Holds something in the clipboard until something else is copied. Wayland keeps nothing by
//! itself: whoever put it there hands it over at each paste.

use std::{error::Error, io::Write, sync::Arc};

use smithay_client_toolkit::reexports::client::{
    Connection, Dispatch, Proxy, QueueHandle, event_created_child,
    globals::{GlobalListContents, registry_queue_init},
    protocol::{wl_registry, wl_seat},
};
use wayland_protocols::ext::data_control::v1::client::{
    ext_data_control_device_v1::{self, ExtDataControlDeviceV1},
    ext_data_control_manager_v1::ExtDataControlManagerV1,
    ext_data_control_offer_v1::ExtDataControlOfferV1,
    ext_data_control_source_v1::{self, ExtDataControlSourceV1},
};

/// The names a picture goes by.
pub const PICTURE: &[&str] = &["image/png"];
/// And plain words.
pub const TEXT: &[&str] = &["text/plain;charset=utf-8", "text/plain", "UTF8_STRING"];

struct Holder {
    bytes: Arc<Vec<u8>>,
    replaced: bool,
}

/// Puts the bytes in the clipboard, under the names of what they are, and stays until another
/// copy takes their place.
pub fn hold(names: &[&str], bytes: Vec<u8>) -> Result<(), Box<dyn Error>> {
    let connection = Connection::connect_to_env()?;
    let (globals, mut queue) = registry_queue_init::<Holder>(&connection)?;
    let handle = queue.handle();
    let manager: ExtDataControlManagerV1 = globals.bind(&handle, 1..=1, ())?;
    let seat: wl_seat::WlSeat = globals.bind(&handle, 1..=1, ())?;
    let device = manager.get_data_device(&seat, &handle, ());
    let source = manager.create_data_source(&handle, ());
    for name in names {
        source.offer((*name).to_owned());
    }
    device.set_selection(Some(&source));
    let mut holder = Holder {
        bytes: Arc::new(bytes),
        replaced: false,
    };
    while !holder.replaced {
        queue.blocking_dispatch(&mut holder)?;
    }
    Ok(())
}

impl Dispatch<ExtDataControlSourceV1, ()> for Holder {
    fn event(
        state: &mut Self,
        _: &ExtDataControlSourceV1,
        event: ext_data_control_source_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            ext_data_control_source_v1::Event::Send { fd, .. } => {
                let bytes = Arc::clone(&state.bytes);
                // A paste that is never read must not hold up the next one.
                std::thread::spawn(move || {
                    if let Err(error) = std::fs::File::from(fd).write_all(&bytes) {
                        tracing::debug!(%error, "a paste was given up");
                    }
                });
            }
            ext_data_control_source_v1::Event::Cancelled => state.replaced = true,
            _ => {}
        }
    }
}

impl Dispatch<ExtDataControlDeviceV1, ()> for Holder {
    fn event(
        state: &mut Self,
        _: &ExtDataControlDeviceV1,
        event: ext_data_control_device_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            // What others copy is of no interest here: it is let go at once.
            ext_data_control_device_v1::Event::Selection { id: Some(offer) }
            | ext_data_control_device_v1::Event::PrimarySelection { id: Some(offer) } => {
                offer.destroy();
            }
            ext_data_control_device_v1::Event::Finished => state.replaced = true,
            _ => {}
        }
    }

    event_created_child!(Holder, ExtDataControlDeviceV1, [
        ext_data_control_device_v1::EVT_DATA_OFFER_OPCODE => (ExtDataControlOfferV1, ()),
    ]);
}

/// The objects whose news is of no interest.
macro_rules! silent {
    ($($interface:ty => $data:ty),*) => {$(
        impl Dispatch<$interface, $data> for Holder {
            fn event(
                _: &mut Self,
                _: &$interface,
                _: <$interface as Proxy>::Event,
                _: &$data,
                _: &Connection,
                _: &QueueHandle<Self>,
            ) {
            }
        }
    )*};
}

silent!(
    wl_registry::WlRegistry => GlobalListContents,
    wl_seat::WlSeat => (),
    ExtDataControlManagerV1 => (),
    ExtDataControlOfferV1 => ()
);
