// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces as the bar sees them (ext-workspace-v1): how many there are, which one is on
//! screen, and the request to go to another.

use smithay::reexports::{
    wayland_protocols::ext::workspace::v1::server::{
        ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1},
        ext_workspace_handle_v1::{self as handle, ExtWorkspaceHandleV1},
        ext_workspace_manager_v1::{self as manager, ExtWorkspaceManagerV1},
    },
    wayland_server::{Client, DataInit, DisplayHandle, New, Resource, backend::ClientId},
};
use smithay::wayland::{Dispatch2, GlobalDispatch2};

use crate::{State, trust};

struct Instance {
    manager: ExtWorkspaceManagerV1,
    group: ExtWorkspaceGroupHandleV1,
    handles: Vec<ExtWorkspaceHandleV1>,
    /// A workspace asked for, waiting for the `commit` that applies it.
    asked: Option<usize>,
}

/// The programs that follow the workspaces, and what they have been told.
#[derive(Default)]
pub struct WorkspaceList {
    instances: Vec<Instance>,
    told: (usize, usize),
}

pub struct Global;

pub struct Manager;

pub struct Group;

/// A handle stands for a position: workspaces have no identity beyond their order.
pub struct Position(usize);

pub fn announce_global(display: &DisplayHandle) {
    display.create_global::<State, ExtWorkspaceManagerV1, _>(1, Global);
}

fn state_of(position: usize, active: usize) -> handle::State {
    if position == active {
        handle::State::Active
    } else {
        handle::State::empty()
    }
}

/// Brings one program up to date.
fn sync(display: &DisplayHandle, instance: &mut Instance, count: usize, active: usize) {
    let Some(client) = instance.manager.client() else {
        return;
    };
    for (position, known) in instance.handles.iter().enumerate().take(count) {
        known.state(state_of(position, active));
    }
    while instance.handles.len() > count {
        if let Some(gone) = instance.handles.pop() {
            instance.group.workspace_leave(&gone);
            gone.removed();
        }
    }
    while instance.handles.len() < count {
        let position = instance.handles.len();
        let created = client.create_resource::<ExtWorkspaceHandleV1, _, State>(
            display,
            instance.manager.version(),
            Position(position),
        );
        let Ok(new) = created else {
            return;
        };
        instance.manager.workspace(&new);
        new.name((position + 1).to_string());
        new.capabilities(handle::WorkspaceCapabilities::Activate);
        new.state(state_of(position, active));
        instance.group.workspace_enter(&new);
        instance.handles.push(new);
    }
    instance.manager.done();
}

impl State {
    /// Sends the workspaces to the bar when they have changed.
    pub fn refresh_workspaces(&mut self) {
        self.tidy_workspaces();
        let now = (self.workspaces.count(), self.workspaces.active());
        if now == self.workspace_list.told {
            return;
        }
        self.workspace_list.told = now;
        for instance in &mut self.workspace_list.instances {
            sync(&self.display_handle, instance, now.0, now.1);
        }
    }
}

impl GlobalDispatch2<ExtWorkspaceManagerV1, State> for Global {
    fn can_view(&self, client: &Client) -> bool {
        trust::of_the_shell(client)
    }

    fn bind(
        &self,
        state: &mut State,
        display: &DisplayHandle,
        client: &Client,
        resource: New<ExtWorkspaceManagerV1>,
        data_init: &mut DataInit<'_, State>,
    ) {
        let manager = data_init.init(resource, Manager);
        let created = client.create_resource::<ExtWorkspaceGroupHandleV1, _, State>(
            display,
            manager.version(),
            Group,
        );
        let Ok(group) = created else {
            return;
        };
        manager.workspace_group(&group);
        group.capabilities(group::GroupCapabilities::empty());
        for output in state.space.outputs() {
            for wl_output in output.client_outputs(client) {
                group.output_enter(&wl_output);
            }
        }
        let mut instance = Instance {
            manager,
            group,
            handles: Vec::new(),
            asked: None,
        };
        sync(
            display,
            &mut instance,
            state.workspaces.count(),
            state.workspaces.active(),
        );
        state.workspace_list.instances.push(instance);
    }
}

impl Dispatch2<ExtWorkspaceManagerV1, State> for Manager {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &ExtWorkspaceManagerV1,
        request: manager::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        match request {
            manager::Request::Commit => {
                let asked = state
                    .workspace_list
                    .instances
                    .iter_mut()
                    .find(|instance| instance.manager == *resource)
                    .and_then(|instance| instance.asked.take());
                if let Some(position) = asked {
                    state.switch_workspace(position);
                }
            }
            manager::Request::Stop => {
                resource.finished();
                state
                    .workspace_list
                    .instances
                    .retain(|instance| instance.manager != *resource);
            }
            _ => {}
        }
    }

    fn destroyed(&self, state: &mut State, _client: ClientId, resource: &ExtWorkspaceManagerV1) {
        state
            .workspace_list
            .instances
            .retain(|instance| instance.manager != *resource);
    }
}

impl Dispatch2<ExtWorkspaceGroupHandleV1, State> for Group {
    fn request(
        &self,
        _state: &mut State,
        _client: &Client,
        _resource: &ExtWorkspaceGroupHandleV1,
        _request: group::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        // Workspaces are made as they are needed, not asked for.
    }
}

impl Dispatch2<ExtWorkspaceHandleV1, State> for Position {
    fn request(
        &self,
        state: &mut State,
        _client: &Client,
        resource: &ExtWorkspaceHandleV1,
        request: handle::Request,
        _display: &DisplayHandle,
        _data_init: &mut DataInit<'_, State>,
    ) {
        if let handle::Request::Activate = request
            && let Some(instance) = state
                .workspace_list
                .instances
                .iter_mut()
                .find(|instance| instance.handles.contains(resource))
        {
            instance.asked = Some(self.0);
        }
    }
}
