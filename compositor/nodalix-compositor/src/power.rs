// SPDX-License-Identifier: GPL-3.0-or-later
//! Turning screens off and on (wlr-output-power-management), which the shell does when nobody
//! is there. Any key or movement turns them on again, whatever happened to who turned them off.

use smithay::{
    output::Output,
    reexports::{
        wayland_protocols_wlr::output_power_management::v1::server::{
            zwlr_output_power_manager_v1::{self as manager, ZwlrOutputPowerManagerV1},
            zwlr_output_power_v1::{self as power, Mode, ZwlrOutputPowerV1},
        },
        wayland_server::{Client, DataInit, DisplayHandle, New, WEnum},
    },
    wayland::{Dispatch2, GlobalDispatch2},
};

use crate::{State, trust};

pub struct Global;

pub struct Manager;

/// The screen a program holds the switch of, if it was still there when asked.
pub struct Switch(Option<Output>);

pub fn announce_global(display: &DisplayHandle) {
    display.create_global::<State, ZwlrOutputPowerManagerV1, _>(1, Global);
}

impl GlobalDispatch2<ZwlrOutputPowerManagerV1, State> for Global {
    fn can_view(&self, client: &Client) -> bool {
        trust::of_the_shell(client)
    }

    fn bind(
        &self,
        _state: &mut State,
        _display: &DisplayHandle,
        _client: &Client,
        resource: New<ZwlrOutputPowerManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        data_init.init(resource, Manager);
    }
}

impl Dispatch2<ZwlrOutputPowerManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        _resource: &ZwlrOutputPowerManagerV1,
        request: manager::Request,
        _display: &DisplayHandle,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager::Request::GetOutputPower { id, output } = request else {
            return;
        };
        let output = Output::from_resource(&output);
        let held = data_init.init(id, Switch(output.clone()));
        match output.and_then(|output| state.screen_is_on(&output)) {
            Some(true) => held.mode(Mode::On),
            Some(false) => held.mode(Mode::Off),
            // A window inside another desktop has no switch.
            None => held.failed(),
        }
    }
}

impl Dispatch2<ZwlrOutputPowerV1, State> for Switch {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &ZwlrOutputPowerV1,
        request: power::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        let power::Request::SetMode {
            mode: WEnum::Value(mode),
        } = request
        else {
            return;
        };
        let Some(output) = &self.0 else {
            return resource.failed();
        };
        if state.screen_is_on(output).is_none() {
            return resource.failed();
        }
        state.switch_screen(output, mode == Mode::On);
        resource.mode(mode);
    }
}
