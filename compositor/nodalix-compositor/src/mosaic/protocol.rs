// SPDX-License-Identifier: GPL-3.0-or-later
//! One session-scoped control, restricted to the same clients as the workspace bar.
use crate::{State, trust};
use smithay::{
    reexports::wayland_server::{self, Client, DataInit, DisplayHandle, New, backend::ClientId},
    wayland::{Dispatch2, GlobalDispatch2},
};

mod __interfaces {
    wayland_scanner::generate_interfaces!("../data/nodalix-mosaic-v1.xml");
}
use __interfaces::*;
wayland_scanner::generate_server_code!("../data/nodalix-mosaic-v1.xml");

use nodalix_mosaic_v1::{NodalixMosaicV1, Request};

pub(crate) struct Control;
pub(crate) fn announce(display: &DisplayHandle) {
    display.create_global::<State, NodalixMosaicV1, _>(1, Control);
}

#[derive(Debug, Default)]
pub(super) struct Listeners(Vec<NodalixMosaicV1>);

impl Listeners {
    pub fn changed(&self, enabled: bool) {
        for handle in &self.0 {
            handle.state(u32::from(enabled));
        }
    }
}

impl GlobalDispatch2<NodalixMosaicV1, State> for Control {
    fn can_view(&self, client: &Client) -> bool {
        trust::of_the_shell(client)
    }

    fn bind(
        &self,
        state: &mut State,
        _: &DisplayHandle,
        _: &Client,
        resource: New<NodalixMosaicV1>,
        data: &mut DataInit<'_, State>,
    ) {
        let handle = data.init(resource, Control);
        handle.state(u32::from(state.mosaic.on));
        state.mosaic.listeners.0.push(handle);
    }
}

fn requested(now: bool, value: u32, blocked: bool) -> Option<bool> {
    let desired = value == 1;
    (!blocked && value <= 1 && desired != now).then_some(desired)
}

impl Dispatch2<NodalixMosaicV1, State> for Control {
    fn request(
        &self,
        state: &mut State,
        _: &Client,
        resource: &NodalixMosaicV1,
        request: Request,
        _: &DisplayHandle,
        _: &mut DataInit<'_, State>,
    ) {
        if let Request::SetEnabled { enabled } = request {
            let blocked = state.lock.locked || state.setup_active() || state.carried.is_some();
            if let Some(desired) = requested(state.mosaic.on, enabled, blocked) {
                state.set_mosaic(desired);
            } else {
                resource.state(u32::from(state.mosaic.on));
            }
        }
    }

    fn destroyed(&self, state: &mut State, _: ClientId, resource: &NodalixMosaicV1) {
        state.mosaic.listeners.0.retain(|handle| handle != resource);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn concurrent_panels_request_explicit_values_without_double_toggling() {
        for before in [false, true] {
            let on = u32::from(!before);
            assert_eq!(requested(before, on, false), Some(!before));
            assert_eq!(requested(!before, on, false), None);
            assert_eq!(requested(before, on, true), None);
            assert_eq!(requested(before, 2, false), None);
            assert_eq!(requested(before, u32::MAX, false), None);
        }
    }
}
