//! The window driven as a person would, without a display. Nothing is asked of the system: the
//! background is detached, so each page is drawn as it looks before an answer arrives.

use ajustes_core::pages;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_icons::Icons;
use nodalix_nui::{ui, Screen, Shell};

use crate::app::{argument, Settings};
use crate::bg::Bg;
use crate::i18n::tr;

struct State {
    settings: Option<Settings>,
    shell: Option<Shell>,
}

fn window() -> Harness<'static, State> {
    let state = State {
        settings: None,
        shell: None,
    };
    let mut harness = Harness::builder()
        .with_size([1000.0, 1400.0])
        .build_ui_state(
            |ui: &mut ui::Ui, state: &mut State| {
                let ctx = ui.ctx().clone();
                let shell = state
                    .shell
                    .get_or_insert_with(|| Shell::detached(ctx.clone()));
                state
                    .settings
                    .get_or_insert_with(|| {
                        let (bg, toasts) = Bg::detached(ctx.clone());
                        Settings::with(bg, toasts, Icons::new(ctx.clone()))
                    })
                    .ui(ui, shell);
            },
            state,
        );
    harness.run_steps(3);
    harness
}

fn settings<'a>(harness: &'a mut Harness<'static, State>) -> &'a mut Settings {
    harness.state_mut().settings.as_mut().expect("a window")
}

#[test]
fn every_page_is_drawn() {
    let mut harness = window();
    for (_, list) in pages::SECTIONS {
        for page in list.iter() {
            assert!(
                nodalix_nui::ndl::icons::get(crate::app::icon(page.id)).is_some(),
                "{}",
                page.id
            );
            settings(&mut harness).go(page.id);
            harness.run_steps(3);
            assert_eq!(settings(&mut harness).current(), page.id);
        }
    }
}

#[test]
fn a_page_is_chosen_in_the_sidebar() {
    let mut harness = window();
    assert_eq!(settings(&mut harness).current(), "appearance");
    harness.get_by_label(tr("Sound")).click();
    harness.run_steps(3);
    assert_eq!(settings(&mut harness).current(), "sound");
}

#[test]
fn the_sidebar_search_filters_and_enter_opens_the_first_page() {
    let mut harness = window();
    harness.get_by_label(tr("Search settings")).focus();
    harness.run_steps(2);
    harness
        .get_by_label(tr("Search settings"))
        .type_text("volu");
    harness.run_steps(3);
    // Only what was found is listed.
    assert!(harness.query_by_label(tr("Sound")).is_some());
    assert!(harness.query_by_label(tr("Wi-Fi")).is_none());
    harness.key_press(ui::Key::Enter);
    harness.run_steps(3);
    assert_eq!(settings(&mut harness).current(), "sound");
}

#[test]
fn another_launch_opens_the_page_it_names() {
    let mut harness = window();
    let state = harness.state_mut();
    let (settings, shell) = (
        state.settings.as_mut().expect("a window"),
        state.shell.as_mut().expect("a shell"),
    );
    settings.open(&[argument("wifi")], shell);
    assert_eq!(settings.current(), "wifi");
    // What `gapplication action` sends, with the name a GNOME panel has.
    settings.open(&["nodalix-action:open-page:datetime".to_owned()], shell);
    assert_eq!(settings.current(), "datetime");
    settings.open(&["nodalix-settings:no-such-page".to_owned()], shell);
    assert_eq!(settings.current(), "datetime");
}

#[test]
fn the_global_menu_opens_the_cursor_page_and_never_treats_an_argument_as_an_action() {
    let mut harness = window();
    let menu = settings(&mut harness).app_menu();
    assert!(menu.contains(&(tr("Devices"), tr("Mouse and touchpad"), "mouse")));
    let mut keys = std::collections::HashSet::new();
    assert!(menu.iter().all(|item| keys.insert(item.2)));
    for page in pages::all() {
        assert!(keys.contains(page.id));
    }
    let state = harness.state_mut();
    let settings = state.settings.as_mut().expect("a window");
    let shell = state.shell.as_mut().expect("a shell");
    settings.menu_action("mouse", shell);
    assert_eq!(settings.current(), "mouse");
    settings.menu_action("nodalix-action:open-page:users", shell);
    assert_eq!(settings.current(), "mouse");
}
