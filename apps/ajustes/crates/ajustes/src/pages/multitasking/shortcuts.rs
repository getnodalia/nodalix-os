// SPDX-License-Identifier: GPL-3.0-or-later
//! The native shell's shortcuts. A disclosure, never a shortcut recorder.

use nodalix_nui::{
    theme::{focus_ring, row_fill, Look},
    ui::{self, collapsing_header::CollapsingState, vec2, Role, Sense, Ui, UiBuilder, WidgetInfo},
    widgets,
};

use crate::{i18n::tr, kit};

const TITLE: &str = "Window shortcuts";
const GUIDE: &[(&str, &str)] = &[
    ("Find an open window", "Press Super+Space, then Ctrl+4."),
    (
        "Bring a window to this desktop",
        "Choose a window with Alt+Tab. Keep Alt held and press Shift+Enter.",
    ),
    (
        "Select windows in the overview",
        "Press Super. Ctrl+click or M toggles a window. Ctrl+A selects all and Esc clears the selection.",
    ),
    (
        "Move a group to another desktop",
        "In the overview, press Shift+1–9 or drag a selected window to a desktop in the top strip.",
    ),
    (
        "Visit a desktop",
        "In the overview, press 1–9 to choose a desktop or 0 to return to the previous one.",
    ),
];

pub(super) fn show(ui: &mut Ui, look: &Look) {
    kit::group(ui, look, "", "", |rows| {
        let ui = rows.next();
        let id = ui.make_persistent_id("window-shortcuts");
        let mut state = CollapsingState::load_with_default_open(ui.ctx(), id, false);
        let back = ui.painter().add(ui::Shape::Noop);
        let header = ui
            .scope_builder(UiBuilder::new().sense(Sense::click()), |ui| {
                kit::row(ui, look, "keyboard", tr(TITLE), "", |ui| {
                    let (area, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                    let icon = if state.is_open() {
                        "chevron-up"
                    } else {
                        "chevron-down"
                    };
                    widgets::icon(ui, area, icon, look.quiet());
                });
            })
            .response;
        if header.clicked() {
            state.toggle(ui);
            // The disclosure is the last row. Reveal the guide even when the
            // keyboard brought just the header into view on a short screen.
            if state.is_open() {
                header.scroll_to_me_animation(
                    Some(ui::Align::Min),
                    ui::style::ScrollAnimation::duration(ui.style().animation_time),
                );
            }
        }
        header.widget_info(|| {
            WidgetInfo::labeled(Role::DisclosureTriangle, ui.is_enabled(), tr(TITLE))
        });
        ui.ctx()
            .accesskit_node_builder(header.id, |node| node.set_expanded(state.is_open()));
        if header.hovered() || header.has_focus() {
            ui.painter().set(
                back,
                ui::Shape::rect_filled(header.rect, 12, row_fill(look, 1.0, false)),
            );
        }
        if header.has_focus() {
            ui.painter()
                .rect_stroke(header.rect, 12, focus_ring(look), ui::StrokeKind::Inside);
        }

        state.show_body_unindented(ui, |ui| {
            for &(action, keys) in GUIDE {
                kit::row(ui, look, "", tr(action), tr(keys), |_| {});
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::{
        kittest::{NodeT, Queryable},
        Harness,
    };
    use nodalix_nui::Shell;

    #[test]
    fn disclosure_works_by_keyboard_and_pointer_and_wraps_its_instructions() {
        for width in [320.0, 680.0] {
            let mut view = Harness::builder().with_size([width, 800.0]).build_ui_state(
                |ui: &mut Ui, shell: &mut Option<Shell>| {
                    let shell = shell.get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                    show(ui, &shell.look);
                },
                None,
            );
            view.run_steps(3);
            let role = Role::DisclosureTriangle;
            assert!(view.query_by_label(tr(GUIDE[0].0)).is_none());
            view.key_press(ui::Key::Tab);
            view.run_steps(3);
            let header = view.get_by_role_and_label(role, tr(TITLE));
            assert!(header.is_focused());
            assert_eq!(header.accesskit_node().data().is_expanded(), Some(false));
            view.key_press(ui::Key::Enter);
            view.run_steps(20);
            for &(action, keys) in GUIDE {
                for text in [action, keys] {
                    let label = view.get_by_label(tr(text));
                    assert!(label.rect().right() <= width, "{text}");
                }
            }
            let header = view.get_by_role_and_label(role, tr(TITLE));
            assert_eq!(header.accesskit_node().data().is_expanded(), Some(true));
            header.click();
            view.run_steps(20);
            assert!(view.query_by_label(tr(GUIDE[0].0)).is_none());
        }
    }

    #[test]
    fn opening_the_last_row_reveals_its_first_action_on_a_short_screen() {
        let mut view = Harness::builder().with_size([320.0, 250.0]).build_ui_state(
            |ui: &mut Ui, shell: &mut Option<Shell>| {
                let shell = shell.get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                kit::page(ui, "multitasking", |ui| {
                    ui.add_space(180.0);
                    show(ui, &shell.look);
                });
            },
            None,
        );
        view.run_steps(3);
        view.key_press(ui::Key::Tab);
        view.run_steps(3);
        view.key_press(ui::Key::Enter);
        view.run_steps(30);
        let hint = view.get_by_label(tr(GUIDE[0].1)).rect();
        assert!(hint.top() >= 0.0 && hint.bottom() <= 250.0, "{hint:?}");
    }

    #[test]
    fn guide_has_spanish_text_for_every_action_and_shortcut() {
        assert!(crate::i18n::has_translation(TITLE));
        for &(action, keys) in GUIDE {
            assert!(crate::i18n::has_translation(action));
            assert!(crate::i18n::has_translation(keys));
        }
    }
}
