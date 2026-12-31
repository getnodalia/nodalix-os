// SPDX-License-Identifier: GPL-3.0-or-later
//! Desktop and dock: the dock, automatic tiling and the features built into Nodalix Shell. The
//! keys are the ones the running shell watches, so a change shows at once. On another desktop the
//! schemas are missing and the rows with them.

use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::gs::{self, s, Gs};
use crate::i18n::tr;

const DOCK_SCHEMA: &str = "org.gnome.shell.extensions.dash-to-dock";
/// The dock ships its schema next to itself, not system-wide.
const DOCK_SCHEMAS: &str =
    "/usr/share/gnome-shell/nodalix-modules/dash-to-dock@micxgx.gmail.com/schemas";

const POSITIONS: &[(&str, gs::Val)] = &[
    s("Bottom", "BOTTOM"),
    s("Left", "LEFT"),
    s("Right", "RIGHT"),
];

const MAGNIFICATION: &[(&str, gs::Val)] = &[
    s("Subtle", "subtle"),
    s("Standard", "standard"),
    s("Strong", "strong"),
];

const CLICKS: &[(&str, gs::Val)] = &[
    s("Show its next window", "cycle-windows"),
    s("Minimize it", "minimize"),
    s("Choose among its windows", "focus-or-previews"),
];

pub struct Desktop {
    native: bool,
    dock: Option<Gs>,
    tiling: Option<Gs>,
    shell: Option<Gs>,
    effects: Option<Gs>,
    panel: Option<Gs>,
}

impl Desktop {
    pub fn new() -> Self {
        // The native session must not fall through to extension settings, even
        // during an upgrade where its own schema is not yet available.
        if super::native_displays::active() {
            return Self {
                native: true,
                dock: gs::open("os.nodalix.dock"),
                tiling: None,
                shell: None,
                effects: None,
                panel: None,
            };
        }
        Self {
            native: false,
            dock: gs::open_in(DOCK_SCHEMAS, DOCK_SCHEMA),
            tiling: gs::open("com.nodalix.shell.extensions.autotiling"),
            shell: gs::open("os.nodalix.shell"),
            effects: gs::open("os.nodalix.shell.effects"),
            panel: gs::open("os.nodalix.shell.panel"),
        }
    }
}

impl Page for Desktop {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        if self.native {
            let Some(native) = &self.dock else {
                gs::nothing(ui, look, &[]);
                return;
            };
            gs::group(
                ui,
                look,
                tr("Dock"),
                vec![
                    native.slider(
                        "max-icon-size",
                        tr("Icon size"),
                        tr("Icons shrink to fit narrow screens"),
                        (28.0, 64.0, 4.0),
                    ),
                    native.choice(
                        "click-action",
                        tr("Clicking the icon of an open app"),
                        CLICKS,
                    ),
                    native
                        .switch(
                            "magnify",
                            tr("Magnify icons on hover"),
                            tr("Respects the reduced motion setting"),
                        )
                        .map(|row| row.icon("search")),
                    native
                        .choice("magnification", tr("Magnification strength"), MAGNIFICATION)
                        .map(|row| row.enabled(native.boolean("magnify").unwrap_or(true))),
                    native
                        .switch(
                            "show-labels",
                            tr("Show app names"),
                            tr("When the pointer rests on an icon"),
                        )
                        .map(|row| row.icon("tag")),
                    native
                        .switch(
                            "show-indicators",
                            tr("Mark open apps"),
                            tr("Show a small indicator below each running app"),
                        )
                        .map(|row| row.icon("circle")),
                    native.switch("show-trash", tr("Show the trash"), ""),
                ],
            );
            return;
        }
        let effects = self.effects.as_ref().is_some_and(|g| {
            let power = g
                .switch(
                    "low-power",
                    tr("Low power mode"),
                    tr("Pause animated backgrounds, extra blur and rounded window corners"),
                )
                .map(|row| row.icon("battery"));
            gs::group(ui, look, tr("Desktop effects"), vec![power])
        });
        let panel = self.panel.as_ref().is_some_and(|g| {
            let weather = g
                .switch(
                    "weather",
                    tr("Weather in the clock menu"),
                    tr("Show the forecast for the place selected in Weather"),
                )
                .map(|row| row.icon("cloud"));
            gs::group(ui, look, tr("Top bar"), vec![weather])
        });
        let dock = self.dock.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Dock"),
                vec![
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
                        CLICKS,
                    ),
                ],
            )
        });
        let tiling = self.tiling.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Automatic tiling"),
                vec![
                    // The key is called just "enabled": too generic for the table of icons.
                    g.switch(
                        "enabled",
                        tr("Arrange windows automatically"),
                        tr("New windows share the screen without overlapping"),
                    )
                    .map(|row| row.icon("columns")),
                    g.spin("gap", tr("Space between windows"), (0.0, 64.0, 2.0)),
                    g.spin(
                        "max-windows",
                        tr("Windows arranged per screen (0 for no limit)"),
                        (0.0, 64.0, 1.0),
                    ),
                ],
            )
        });
        let features = self.shell.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Shell features"),
                vec![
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
        gs::nothing(ui, look, &[effects, panel, dock, tiling, features]);
    }
}
