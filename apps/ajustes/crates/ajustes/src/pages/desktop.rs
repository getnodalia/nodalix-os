// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop and dock: the dock, automatic tiling and the features built into Nodalix Shell. The
//! keys are the ones the running shell watches, so a change shows at once. On another desktop the
//! schemas are missing and the rows with them.

use nodalia_gtk::gtk;

use super::gs::{self, s};
use crate::i18n::tr;
use crate::rows;

const DOCK_SCHEMA: &str = "org.gnome.shell.extensions.dash-to-dock";
/// The dock ships its schema next to itself, not system-wide.
const DOCK_SCHEMAS: &str =
    "/usr/share/gnome-shell/nodalix-modules/dash-to-dock@micxgx.gmail.com/schemas";

const POSITIONS: &[(&str, gs::Val)] = &[
    s("Bottom", "BOTTOM"),
    s("Left", "LEFT"),
    s("Right", "RIGHT"),
];

const CLICKS: &[(&str, gs::Val)] = &[
    s("Show its next window", "cycle-windows"),
    s("Minimize it", "minimize"),
    s("Choose among its windows", "focus-or-previews"),
];

pub fn build() -> gtk::ScrolledWindow {
    let dock = gs::open_in(DOCK_SCHEMAS, DOCK_SCHEMA);
    let tiling = gs::open("com.nodalix.shell.extensions.autotiling");
    let shell = gs::open("os.nodalix.shell");

    let dock = dock.as_ref().and_then(|g| {
        gs::group(
            tr("Dock"),
            rows![
                g.choice("dock-position", tr("Position on screen"), POSITIONS),
                g.spin("dash-max-icon-size", tr("Icon size"), (16.0, 96.0, 4.0)),
                g.switch_off(
                    "dock-fixed",
                    tr("Hide the dock automatically"),
                    tr("It comes back when the pointer reaches its edge"),
                ),
                g.switch(
                    "extend-height",
                    tr("Stretch to the whole edge"),
                    tr("Like a taskbar"),
                ),
                g.switch("show-trash", tr("Show the trash"), ""),
                g.choice(
                    "click-action",
                    tr("Clicking the icon of an open app"),
                    CLICKS
                ),
            ],
        )
    });

    let tiling = tiling.as_ref().and_then(|g| {
        let enabled = g.switch(
            "enabled",
            tr("Arrange windows automatically"),
            tr("New windows share the screen without overlapping"),
        );
        // The key is called just "enabled": too generic for the table of icons.
        if let Some(row) = &enabled {
            row.add_prefix(&gtk::Image::from_icon_name("view-dual-symbolic"));
        }
        gs::group(
            tr("Automatic tiling"),
            rows![
                enabled,
                g.spin("gap", tr("Space between windows"), (0.0, 64.0, 2.0)),
                g.spin(
                    "max-windows",
                    tr("Windows arranged per screen (0 for no limit)"),
                    (0.0, 64.0, 1.0),
                ),
            ],
        )
    });

    let features = shell.as_ref().and_then(|g| {
        gs::group(
            tr("Shell features"),
            rows![
                g.switch("auto-tiling", tr("Tiling button in the quick settings"), ""),
                g.switch("shake-pointer", tr("Shake the pointer to find it"), ""),
                g.switch("web-search", tr("Search the web from the app view"), ""),
                g.switch(
                    "startup-cursor",
                    tr("Stop the busy pointer when a window appears"),
                    "",
                ),
            ],
        )
    });

    gs::page(vec![dock, tiling, features])
}
