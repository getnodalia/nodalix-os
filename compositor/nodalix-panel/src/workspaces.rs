// SPDX-License-Identifier: GPL-3.0-or-later
//! The workspaces, as the compositor tells them (ext-workspace-v1).

use std::sync::Arc;

use smithay_client_toolkit::{
    dispatch2::Dispatch2,
    reexports::client::{Connection, QueueHandle, backend::ObjectData, globals::GlobalList},
};
use wayland_protocols::ext::workspace::v1::client::{
    ext_workspace_group_handle_v1::{self as group, ExtWorkspaceGroupHandleV1},
    ext_workspace_handle_v1::{self as handle, ExtWorkspaceHandleV1},
    ext_workspace_manager_v1::{self as manager, ExtWorkspaceManagerV1},
};

use crate::Panel;

pub struct ManagerData;

pub struct GroupData;

pub struct HandleData;

struct Workspace {
    handle: ExtWorkspaceHandleV1,
    next: bool,
    active: bool,
}

#[derive(Default)]
pub struct WorkspaceList {
    manager: Option<ExtWorkspaceManagerV1>,
    list: Vec<Workspace>,
}

impl WorkspaceList {
    /// Asks for the workspaces. A compositor without them just leaves the bar without.
    pub fn bind(globals: &GlobalList, queue: &QueueHandle<Panel>) -> Self {
        let manager: Result<ExtWorkspaceManagerV1, _> = globals.bind(queue, 1..=1, ManagerData);
        if let Err(error) = &manager {
            tracing::warn!(%error, "the compositor does not list its workspaces");
        }
        Self {
            manager: manager.ok(),
            list: Vec::new(),
        }
    }

    /// For each workspace in order, whether it is the one on screen.
    pub fn active(&self) -> Vec<bool> {
        self.list.iter().map(|workspace| workspace.active).collect()
    }

    pub fn activate(&self, position: usize) {
        if let (Some(manager), Some(workspace)) = (&self.manager, self.list.get(position)) {
            workspace.handle.activate();
            manager.commit();
        }
    }
}

/// The `state` event is a set of flags; the first one says the workspace is on screen.
fn is_active(state: handle::State) -> bool {
    state.contains(handle::State::Active)
}

impl Dispatch2<ExtWorkspaceManagerV1, Panel> for ManagerData {
    fn event(
        &self,
        panel: &mut Panel,
        _: &ExtWorkspaceManagerV1,
        event: manager::Event,
        _: &Connection,
        _: &QueueHandle<Panel>,
    ) {
        match event {
            manager::Event::Workspace { workspace } => panel.workspaces.list.push(Workspace {
                handle: workspace,
                next: false,
                active: false,
            }),
            manager::Event::Done => {
                for workspace in &mut panel.workspaces.list {
                    workspace.active = workspace.next;
                }
                panel.dirty = true;
            }
            manager::Event::Finished => {
                panel.workspaces.manager = None;
                panel.workspaces.list.clear();
                panel.dirty = true;
            }
            _ => {}
        }
    }

    fn event_created_child(opcode: u16, queue: &QueueHandle<Panel>) -> Arc<dyn ObjectData> {
        // The order of the events in the protocol: a group first, then a workspace.
        if opcode == 0 {
            queue.make_data::<ExtWorkspaceGroupHandleV1, _>(GroupData)
        } else {
            queue.make_data::<ExtWorkspaceHandleV1, _>(HandleData)
        }
    }
}

impl Dispatch2<ExtWorkspaceGroupHandleV1, Panel> for GroupData {
    fn event(
        &self,
        _: &mut Panel,
        group: &ExtWorkspaceGroupHandleV1,
        event: group::Event,
        _: &Connection,
        _: &QueueHandle<Panel>,
    ) {
        if let group::Event::Removed = event {
            group.destroy();
        }
    }
}

impl Dispatch2<ExtWorkspaceHandleV1, Panel> for HandleData {
    fn event(
        &self,
        panel: &mut Panel,
        proxy: &ExtWorkspaceHandleV1,
        event: handle::Event,
        _: &Connection,
        _: &QueueHandle<Panel>,
    ) {
        match event {
            handle::Event::State { state } => {
                if let Ok(state) = state.into_result()
                    && let Some(workspace) = panel
                        .workspaces
                        .list
                        .iter_mut()
                        .find(|workspace| workspace.handle == *proxy)
                {
                    workspace.next = is_active(state);
                }
            }
            handle::Event::Removed => {
                panel.workspaces.list.retain(|w| w.handle != *proxy);
                proxy.destroy();
            }
            _ => {}
        }
    }
}
