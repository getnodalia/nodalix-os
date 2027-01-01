//! One GMenu and action group per process, on the desktop GLib thread. Only the
//! actions in the model can reach the app. No command strings or parameters
//! supplied by D-Bus are interpreted.

use std::cell::RefCell;

use eframe::egui::{self, ViewportCommand, ViewportId};
use gio::prelude::*;
use nodalix_base::translate;

const PATH: &str = "/os/nodalix/Menu";

/// A translated menu title and caption, followed by a stable GAction name.
pub type Item = (&'static str, &'static str, &'static str);

const STANDARD: &[Item] = &[
    ("View", "Zoom in", "zoom-in"),
    ("View", "Zoom out", "zoom-out"),
    ("View", "Actual size", "zoom-reset"),
    ("Window", "Minimize", "minimize"),
    ("Window", "Maximize or restore", "maximize"),
    ("Window", "Close", "close"),
];

/// The default application menu. Screens may prepend their own commands.
pub fn standard() -> Vec<Item> {
    STANDARD
        .iter()
        .map(|&(section, label, name)| {
            (
                translate(section, crate::window::ES),
                translate(label, crate::window::ES),
                name,
            )
        })
        .collect()
}

/// Closing follows the same path as the title bar, including Screen::close and
/// its opportunity to ask about unsaved work.
pub fn perform(ctx: &egui::Context, viewport: ViewportId, name: &str) {
    match name {
        "zoom-in" => egui::gui_zoom::zoom_in(ctx),
        "zoom-out" => egui::gui_zoom::zoom_out(ctx),
        "zoom-reset" => ctx.set_zoom_factor(1.0),
        "minimize" => ctx.send_viewport_cmd_to(viewport, ViewportCommand::Minimized(true)),
        "maximize" => {
            let maximized = ctx.input(|i| i.raw.viewports.get(&viewport).and_then(|v| v.maximized));
            ctx.send_viewport_cmd_to(
                viewport,
                ViewportCommand::Maximized(maximized != Some(true)),
            );
        }
        "close" => ctx.send_viewport_cmd_to(viewport, ViewportCommand::Close),
        _ => {}
    }
}

pub(crate) fn allowed(app_id: &str, setup: bool) -> bool {
    !setup && app_id != "os.nodalix.Install"
}

fn build(
    items: &[Item],
    enabled: bool,
    activate: impl Fn(&'static str) + Clone + 'static,
) -> (gio::Menu, gio::SimpleActionGroup, Vec<gio::SimpleAction>) {
    let root = gio::Menu::new();
    let group = gio::SimpleActionGroup::new();
    let mut actions = Vec::new();
    for section in items.chunk_by(|a, b| a.0 == b.0) {
        let menu = gio::Menu::new();
        for &(_, caption, name) in section {
            let action = gio::SimpleAction::new(name, None);
            action.set_enabled(enabled);
            let activate = activate.clone();
            action.connect_activate(move |_, _| activate(name));
            group.add_action(&action);
            actions.push(action);
            menu.append(Some(caption), Some(&format!("app.{name}")));
        }
        menu.freeze();
        root.append_submenu(Some(section[0].0), &menu);
    }
    root.freeze();
    (root, group, actions)
}

// Each process has one Desktop loop. GIO owns the exports until that connection
// closes. Keep the actions here so enablement never crosses GLib threads.
thread_local! {
    static ACTIONS: RefCell<Vec<gio::SimpleAction>> = const { RefCell::new(Vec::new()) };
}

pub(crate) fn export(
    items: &[Item],
    enabled: bool,
    activate: impl Fn(&'static str) + Clone + 'static,
) -> Result<(), glib::Error> {
    let bus = gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)?;
    let (model, group, actions) = build(items, enabled, activate);
    let id = bus.export_action_group(PATH, &group)?;
    if let Err(error) = bus.export_menu_model(PATH, &model) {
        bus.unexport_action_group(id);
        return Err(error);
    }
    ACTIONS.replace(actions);
    // Advertise the name only after the broker can read both interfaces.
    gio::bus_own_name_on_connection(
        &bus,
        &format!("os.nodalix.Menu.p{}", std::process::id()),
        gio::BusNameOwnerFlags::DO_NOT_QUEUE,
        |_, _| {},
        |_, name| eprintln!("Lost the app menu name {name}"),
    );
    Ok(())
}

pub(crate) fn enable(enabled: bool) {
    ACTIONS.with_borrow(|actions| {
        for action in actions {
            action.set_enabled(enabled);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn global_menu_labels_are_available_in_spanish() {
        let labels = STANDARD
            .iter()
            .flat_map(|&(section, label, _)| [section, label]);
        let missing = nodalix_base::lacking(labels, crate::window::ES);
        assert!(missing.is_empty(), "missing translations: {missing:?}");
    }

    #[test]
    fn setup_and_non_live_installer_have_no_remote_commands() {
        assert!(!allowed("os.nodalix.Install", false));
        assert!(!allowed("os.nodalix.Example", true));
        assert!(allowed("os.nodalix.Example", false));
    }

    #[test]
    fn the_view_menu_zooms_and_close_uses_the_normal_window_request() {
        let ctx = egui::Context::default();
        let frame = |name| {
            let mut output = ctx.run_ui(egui::RawInput::default(), |_| {
                perform(&ctx, ViewportId::ROOT, name);
            });
            output.textures_delta.clear();
            output
        };
        let _ = frame("zoom-in");
        let _ = frame("zoom-reset");
        assert!(ctx.zoom_factor() > 1.0);
        let output = frame("close");
        assert_eq!(ctx.zoom_factor(), 1.0);
        let commands = &output.viewport_output[&ViewportId::ROOT].commands;
        assert!(commands.contains(&ViewportCommand::Close));
    }

    #[test]
    fn every_menu_entry_dispatches_its_named_action_and_respects_disabled_state() {
        let (send, received) = mpsc::channel();
        let items = standard();
        let (menu, group, actions) = build(&items, false, move |name| send.send(name).unwrap());
        assert_eq!(menu.n_items(), 2);
        assert_eq!(group.list_actions().len(), items.len());
        let mut index = 0;
        for i in 0..menu.n_items() {
            let section = menu.item_link(i, "submenu").unwrap();
            for j in 0..section.n_items() {
                let key = section.item_attribute_value(j, "action", None).unwrap();
                let name = key.str().unwrap().strip_prefix("app.").unwrap();
                assert_eq!(name, items[index].2);
                assert!(!group.is_action_enabled(name));
                group.activate_action(name, None);
                assert!(received.try_recv().is_err());
                actions[index].set_enabled(true);
                group.activate_action(name, None);
                assert_eq!(received.try_recv().unwrap(), name);
                index += 1;
            }
        }
        assert_eq!(index, items.len());
    }
}
