//! Multitasking: hot corner, window tiling and workspaces.

use nodalix_nui::ui::Ui;

use crate::app::{Cx, Page};
use crate::gs::{self, Gs};
use crate::i18n::tr;

pub struct Multitasking {
    interface: Option<Gs>,
    mutter: Option<Gs>,
    wm: Option<Gs>,
    switcher: Option<Gs>,
}

impl Multitasking {
    pub fn new() -> Self {
        Self {
            interface: gs::open("org.gnome.desktop.interface"),
            mutter: gs::open("org.gnome.mutter"),
            wm: gs::open("org.gnome.desktop.wm.preferences"),
            switcher: gs::open("org.gnome.shell.app-switcher"),
        }
    }
}

impl Page for Multitasking {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        let look = cx.look;
        let overview = self.interface.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                "",
                vec![g.switch(
                    "enable-hot-corners",
                    tr("Hot corner"),
                    tr("Move the pointer to the top-left corner to open the overview"),
                )],
            )
        });
        let windows = self.mutter.as_ref().is_some_and(|g| {
            gs::group(
                ui,
                look,
                tr("Windows"),
                vec![g.switch(
                    "edge-tiling",
                    tr("Tile windows at the screen edges"),
                    tr("Drag a window to a side to fill half of the screen"),
                )],
            )
        });
        let mutter = self.mutter.as_ref();
        // A fixed number only applies when the workspaces are not dynamic.
        let dynamic = mutter
            .and_then(|g| g.boolean("dynamic-workspaces"))
            .unwrap_or(false);
        let workspaces = gs::group(
            ui,
            look,
            tr("Workspaces"),
            vec![
                mutter.and_then(|g| {
                    g.switch(
                        "dynamic-workspaces",
                        tr("Dynamic workspaces"),
                        tr("Workspaces appear as you use them"),
                    )
                }),
                self.wm.as_ref().and_then(|g| {
                    g.spin(
                        "num-workspaces",
                        tr("Number of workspaces"),
                        (1.0, 36.0, 1.0),
                    )
                    .map(|row| row.enabled(!dynamic))
                }),
                mutter.and_then(|g| {
                    g.switch(
                        "workspaces-only-on-primary",
                        tr("Workspaces on the main screen only"),
                        "",
                    )
                }),
                self.switcher.as_ref().and_then(|g| {
                    g.switch(
                        "current-workspace-only",
                        tr("Switch apps from the current workspace only"),
                        "",
                    )
                }),
            ],
        );
        gs::nothing(ui, look, &[overview, windows, workspaces]);
    }
}
