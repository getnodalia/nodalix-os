// SPDX-License-Identifier: GPL-3.0-or-later
//! Multitasking follows the compositor of the current desktop.

mod shortcuts;

use gio::prelude::*;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, vec2, Rect, Sense, Stroke, Ui};

use crate::app::{Cx, Page};
use crate::gs::{self, Gs};
use crate::i18n::tr;
use crate::kit;

pub enum Multitasking {
    Nodalix(Option<Gs>),
    Nested,
    Gnome {
        interface: Option<Gs>,
        mutter: Option<Gs>,
        wm: Option<Gs>,
        switcher: Option<Gs>,
    },
}

impl Multitasking {
    pub fn new() -> Self {
        if super::native_displays::active() {
            // A nested compositor shares the host's settings database.
            if std::env::var_os("NODALIX_SESSION").is_none() {
                return Self::Nested;
            }
            return Self::Nodalix(native_settings());
        }
        Self::Gnome {
            interface: gs::open("org.gnome.desktop.interface"),
            mutter: gs::open("org.gnome.mutter"),
            wm: gs::open("org.gnome.desktop.wm.preferences"),
            switcher: gs::open("org.gnome.shell.app-switcher"),
        }
    }

    fn draw(&self, ui: &mut Ui, look: &Look) {
        let (interface, mutter, wm, switcher) = match self {
            Self::Nested => return kit::quiet(
                ui,
                look,
                tr("Use Alt+T to toggle tiling in this window. Sign in to Nodalix to save multitasking settings."),
            ),
            Self::Nodalix(None) => return gs::nothing(ui, look, &[]),
            Self::Nodalix(Some(g)) => return native(ui, look, g),
            Self::Gnome { interface, mutter, wm, switcher } => (interface, mutter, wm, switcher),
        };
        let overview = interface.as_ref().is_some_and(|g| {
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
        let windows = mutter.as_ref().is_some_and(|g| {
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
        let mutter = mutter.as_ref();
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
                wm.as_ref().and_then(|g| {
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
                switcher.as_ref().and_then(|g| {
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

impl Page for Multitasking {
    fn show(&mut self, ui: &mut Ui, cx: &mut Cx<'_>) {
        self.draw(ui, cx.look);
    }
}

const DELAYS: &[(&str, gs::Val)] = &[
    gs::i("Short · 260 ms", 260),
    gs::i("Standard · 420 ms", 420),
    gs::i("Long · 650 ms", 650),
];

/// Match the compositor's schema check once, before any typed GIO read.
/// A partial upgrade must not expose controls the compositor cannot apply.
fn native_settings() -> Option<Gs> {
    const SCHEMA: &str = "os.nodalix.multitasking";
    let schema = gio::SettingsSchemaSource::default()?.lookup(SCHEMA, true)?;
    if schema.path()?.as_str() != "/os/nodalix/multitasking/" {
        return None;
    }
    for (key, kind) in [
        ("auto-tiling", "b"),
        ("overflow-workspace", "b"),
        ("edge-transfer", "b"),
        ("edge-delay", "i"),
        ("workspace-gestures", "b"),
        ("reverse-swipe", "b"),
        ("current-workspace-only", "b"),
    ] {
        if !schema.has_key(key) || schema.key(key).value_type().as_str() != kind {
            return None;
        }
    }
    gs::open(SCHEMA)
}

fn native(ui: &mut Ui, look: &Look, g: &Gs) {
    // Read each frame, so toggling from Quick Settings also updates the preview.
    let settings = g.settings();
    kit::group(ui, look, tr("Windows"), "", |rows| {
        let on = settings.boolean("auto-tiling");
        let writable = settings.is_writable("auto-tiling");
        let ui = rows.next();
        if let Some(new) = tiling_row(ui, look, on, writable) {
            let _ = settings.set_boolean("auto-tiling", new);
            // Refresh even with animations off or if a write is refused.
            ui.ctx().request_repaint();
        }
        if let Some(row) = g.switch(
            "overflow-workspace",
            tr("Use another desktop when full"),
            tr("If a new window won't fit here, it opens on an empty desktop. Turn this off to let it float here."),
        ) {
            row.enabled(on).draw(rows);
        }
    });

    gs::group(
        ui,
        look,
        tr("Desktops"),
        vec![
            g.switch(
                "edge-transfer",
                tr("Drag windows to another desktop"),
                tr("Hold at the outer left or right edge and release when prompted. Super+0 takes you back."),
            )
            .map(|row| row.icon("columns")),
            g.choice("edge-delay", tr("Hold time"), DELAYS)
                .map(|row| row.enabled(settings.boolean("edge-transfer"))),
            g.switch(
                "current-workspace-only",
                tr("Limit Alt+Tab to this desktop"),
                "",
            ),
        ],
    );

    gs::group(
        ui,
        look,
        tr("Touchpad"),
        vec![
            g.switch(
                "workspace-gestures",
                tr("Three-finger gestures"),
                tr("Swipe sideways to switch desktops, up for the overview and down to close it."),
            )
            .map(|row| row.icon("move")),
            g.switch(
                "reverse-swipe",
                tr("Reverse horizontal swipes"),
                if settings.boolean("reverse-swipe") {
                    tr("Swipe right for the next desktop")
                } else {
                    tr("Swipe left for the next desktop")
                },
            )
            .map(|row| {
                row.icon("fit-width")
                    .enabled(settings.boolean("workspace-gestures"))
            }),
        ],
    );

    shortcuts::show(ui, look);
}

fn tiling_row(ui: &mut Ui, look: &Look, on: bool, writable: bool) -> Option<bool> {
    let hint = tr("Arrange windows without overlap. Toggle in Quick Settings or with Super+T.");
    let title = tr("Automatic tiling");
    let mut changed = None;
    let wide = ui.available_width() >= 128.0 + look.size(280.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        if wide {
            ui.add_space(14.0);
            preview(ui, look, on);
        }
        let icon = if wide { "" } else { "layout" };
        kit::row(ui, look, icon, title, hint, |ui| {
            ui.add_enabled_ui(writable, |ui| {
                changed = kit::switch(ui, look, on, title);
            });
        });
    });
    changed
}

/// Two side windows and the focused one, drawn back to front in both layouts.
fn windows(area: Rect, progress: f32) -> [Rect; 3] {
    let rect = |[x, y, right, bottom]: [f32; 4]| {
        Rect::from_min_max(area.lerp_inside([x, y]), area.lerp_inside([right, bottom]))
    };
    [
        ([0.05, 0.02, 0.70, 0.68], [0.60, 0.00, 1.00, 0.47]),
        ([0.40, 0.30, 1.00, 0.97], [0.60, 0.53, 1.00, 1.00]),
        ([0.18, 0.18, 0.81, 0.87], [0.00, 0.00, 0.56, 1.00]),
    ]
    .map(|(from, to)| rect(from).lerp_towards(&rect(to), progress))
}

fn preview_progress(ui: &Ui, on: bool, reduced_motion: bool) -> f32 {
    if reduced_motion {
        f32::from(on)
    } else {
        ui.ctx()
            .animate_bool_responsive(ui.scope_id().with("tiling"), on)
    }
}

fn preview(ui: &mut Ui, look: &Look, on: bool) {
    let (slot, _) = ui.allocate_exact_size(vec2(108.0, 84.0), Sense::hover());
    if !ui.is_rect_visible(slot) {
        return;
    }
    let progress = preview_progress(ui, on, look.system.reduced_motion);
    let desk = slot.shrink2(vec2(0.0, 10.0));
    let paint = ui.painter();
    let accent = look.color(look.palette.accent_default);
    let panel = look.color(look.palette.surface_overlay);
    paint.rect_filled(desk, 9, look.color(look.palette.surface_sunken));
    for (i, rect) in windows(desk.shrink(6.0), progress).into_iter().enumerate() {
        let (border, fill) = if i == 2 {
            (accent, panel.lerp_to_gamma(accent, 0.18))
        } else {
            (look.faint(), panel)
        };
        paint.rect_filled(rect, 4, fill);
        paint.rect_stroke(rect, 4, Stroke::new(1.0, border), ui::StrokeKind::Inside);
        paint.rect_filled(
            Rect::from_min_size(rect.min + vec2(5.0, 5.0), vec2(12.0, 2.0)),
            1,
            border,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{kittest::Queryable, Harness};
    use nodalix_nui::Shell;

    #[test]
    fn preview_windows_stay_inside_and_separate_when_tiled() {
        let area = Rect::from_min_size(ui::pos2(14.0, 16.0), vec2(96.0, 52.0));
        for frame in 0..=10 {
            for window in windows(area, frame as f32 / 10.0) {
                assert!(window.is_positive() && area.contains_rect(window));
            }
        }
        let [a, b, front] = windows(area, 0.0);
        assert!(a.intersects(front) && b.intersects(front));
        let [a, b, front] = windows(area, 1.0);
        assert!(!a.intersects(b) && !a.intersects(front) && !b.intersects(front));
    }

    #[test]
    fn reduced_motion_shows_the_final_layout_on_the_first_frame() {
        let mut view = Harness::builder().build_ui_state(
            |ui: &mut Ui, state: &mut (bool, bool, f32)| {
                state.2 = preview_progress(ui, state.0, state.1);
            },
            (false, false, 0.0),
        );
        view.step();
        view.state_mut().1 = true;
        for tiled in [true, false] {
            view.state_mut().0 = tiled;
            view.step();
            assert_eq!(view.state_mut().2, f32::from(tiled));
        }
    }

    #[test]
    fn tiling_switch_works_at_both_widths_and_respects_managed_settings() {
        for width in [320.0, 680.0] {
            let mut view = Harness::builder().with_size([width, 260.0]).build_ui_state(
                |ui: &mut Ui, state: &mut (Option<Shell>, bool, bool)| {
                    let shell = state
                        .0
                        .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                    if let Some(new) = tiling_row(ui, &shell.look, state.1, state.2) {
                        state.1 = new;
                    }
                },
                (None, false, true),
            );
            for writable in [true, false] {
                view.state_mut().2 = writable;
                view.run_steps(3);
                let toggle = view.get_by_role_and_label(ui::Role::Switch, tr("Automatic tiling"));
                assert!(toggle.rect().right() <= width);
                toggle.click();
                view.run_steps(3);
                assert!(view.state_mut().1);
            }
        }
    }

    #[test]
    fn nested_and_missing_schema_offer_no_foreign_controls() {
        for (page, message) in [
            (Multitasking::Nested, "Alt+T"),
            (
                Multitasking::Nodalix(None),
                tr("These settings are not available on this system."),
            ),
        ] {
            let mut view = Harness::builder().with_size([400.0, 220.0]).build_ui_state(
                move |ui: &mut Ui, shell: &mut Option<Shell>| {
                    let shell = shell.get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                    page.draw(ui, &shell.look);
                },
                None,
            );
            view.run_steps(3);
            view.get_by_label_contains(message);
            assert!(view.query_all_by_role(ui::Role::Switch).next().is_none());
            assert!(view.query_by_label(tr("Window shortcuts")).is_none());
        }
    }

    #[test]
    fn delay_choices_are_translated_and_store_milliseconds() {
        for (index, ms) in [260, 420, 650].into_iter().enumerate() {
            let (label, value) = DELAYS[index];
            assert_eq!(value, gs::Val::I(ms));
            assert!(crate::i18n::has_translation(label));
        }
    }
}
