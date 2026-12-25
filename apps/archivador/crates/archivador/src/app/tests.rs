// SPDX-License-Identifier: GPL-3.0-or-later
//! The window driven as a person would, without a display. Files are real, in a temporary folder.

use std::time::Instant;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::ui::{self, Key, Modifiers};

use super::*;
use crate::pane::tests::Scratch;

struct State {
    app: Archivador,
    shell: Option<Shell>,
    start: PathBuf,
}

type Window = Harness<'static, State>;

/// A window on `folder`, with nothing of the real desktop behind it.
fn window(folder: &Path) -> Window {
    let state = State {
        app: Archivador::with(Gio::detached(), Settings::default()),
        shell: None,
        start: folder.to_path_buf(),
    };
    let mut harness = Harness::builder()
        .with_size([1100.0, 720.0])
        .build_ui_state(
            |ui, state: &mut State| {
                if state.shell.is_none() {
                    let mut shell = Shell::detached(ui.ctx().clone());
                    let launch = Launch {
                        folder: Some(choose::bytes(&state.start)),
                        ..Launch::default()
                    };
                    state.app.start(&mut shell, launch);
                    state.shell = Some(shell);
                }
                if let Some(shell) = &mut state.shell {
                    state.app.ui(ui, shell);
                }
            },
            state,
        );
    wait(&mut harness, |app| {
        app.pane().is_some_and(|p| !p.rows().is_empty())
    });
    harness
}

/// Draws frames until `done`: folders are read and files changed on threads.
fn wait(harness: &mut Window, done: impl Fn(&Archivador) -> bool) {
    let started = Instant::now();
    loop {
        harness.step();
        if done(&harness.state().app) {
            harness.step();
            return;
        }
        assert!(started.elapsed() < Duration::from_secs(5), "too long");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn frames(harness: &mut Window) {
    for _ in 0..4 {
        harness.step();
    }
}

fn press(harness: &mut Window, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    frames(harness);
}

fn send(harness: &mut Window, event: ui::Event) {
    harness.input_mut().events.push(event);
    frames(harness);
}

fn click(harness: &mut Window, label: &str) {
    harness.get_by_label(label).click();
    frames(harness);
}

fn names(app: &Archivador) -> Vec<String> {
    app.pane()
        .map(|p| p.rows().iter().map(|r| r.entry.name.clone()).collect())
        .unwrap_or_default()
}

fn selected(app: &Archivador) -> Vec<String> {
    app.pane()
        .map(|p| p.selected().into_iter().map(|e| e.name).collect())
        .unwrap_or_default()
}

/// Ctrl, as the keyboard sends it.
const CTRL: Modifiers = Modifiers {
    alt: false,
    ctrl: true,
    shift: false,
    mac_cmd: false,
    command: true,
};

#[test]
fn a_file_is_selected_a_folder_is_entered_and_back_returns() {
    let scratch = Scratch::new("app-go");
    scratch.file("a.txt", "a");
    scratch.file("docs/inside.txt", "");
    let mut harness = window(&scratch.0);
    assert_eq!(names(&harness.state().app), ["docs", "a.txt"]);
    click(&mut harness, "a.txt");
    assert_eq!(selected(&harness.state().app), ["a.txt"]);
    press(&mut harness, CTRL, Key::A);
    assert_eq!(selected(&harness.state().app), ["docs", "a.txt"]);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(selected(&harness.state().app).is_empty());
    click(&mut harness, "docs");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    wait(&mut harness, |app| names(app) == ["inside.txt"]);
    press(&mut harness, Modifiers::ALT, Key::ArrowLeft);
    wait(&mut harness, |app| names(app).len() == 2);
}

#[test]
fn a_text_box_keeps_its_keys() {
    let scratch = Scratch::new("app-typing");
    let file = scratch.file("a.txt", "a");
    scratch.file("docs/inside.txt", "");
    let mut harness = window(&scratch.0);
    click(&mut harness, "a.txt");
    press(&mut harness, CTRL, Key::L);
    assert!(harness.state().app.pane().unwrap().location.is_some());
    // Delete and Ctrl+A edit the text: nothing happens to the files.
    press(&mut harness, CTRL, Key::A);
    press(&mut harness, Modifiers::NONE, Key::Delete);
    assert!(harness.state().app.jobs.running.is_empty());
    assert!(file.exists());
    assert_eq!(selected(&harness.state().app), ["a.txt"]);
    send(&mut harness, ui::Event::Text("docs".into()));
    press(&mut harness, Modifiers::NONE, Key::Enter);
    wait(&mut harness, |app| names(app) == ["inside.txt"]);
}

#[test]
fn a_file_is_renamed_from_its_menu_and_ctrl_z_gives_the_name_back() {
    let scratch = Scratch::new("app-rename");
    let file = scratch.file("a.txt", "a");
    let mut harness = window(&scratch.0);
    harness.get_by_label("a.txt").click_secondary();
    frames(&mut harness);
    click(&mut harness, "Rename…");
    assert!(harness.state().app.sheet.is_some());
    // The name is selected, not the extension, so typing replaces only that.
    send(&mut harness, ui::Event::Text("b".into()));
    press(&mut harness, Modifiers::NONE, Key::Enter);
    let renamed = scratch.0.join("b.txt");
    wait(&mut harness, |app| names(app) == ["b.txt"]);
    assert!(renamed.exists() && !file.exists());
    assert_eq!(selected(&harness.state().app), ["b.txt"]);
    press(&mut harness, CTRL, Key::Z);
    wait(&mut harness, |app| names(app) == ["a.txt"]);
}

#[test]
fn a_copy_is_pasted_into_another_folder() {
    let scratch = Scratch::new("app-paste");
    scratch.file("a.txt", "a");
    scratch.file("docs/inside.txt", "");
    let mut harness = window(&scratch.0);
    click(&mut harness, "a.txt");
    send(&mut harness, ui::Event::Copy);
    click(&mut harness, "docs");
    press(&mut harness, Modifiers::NONE, Key::Enter);
    wait(&mut harness, |app| names(app) == ["inside.txt"]);
    send(&mut harness, ui::Event::Paste("ignored".into()));
    wait(&mut harness, |app| names(app) == ["a.txt", "inside.txt"]);
    assert!(
        scratch.0.join("a.txt").exists(),
        "a copy leaves the original"
    );
}

#[test]
fn tabs_and_the_split_view_open_and_close() {
    let scratch = Scratch::new("app-tabs");
    scratch.file("a.txt", "");
    let mut harness = window(&scratch.0);
    press(&mut harness, CTRL, Key::T);
    assert_eq!(harness.state().app.tabs.len(), 2);
    press(&mut harness, CTRL, Key::W);
    assert_eq!(harness.state().app.tabs.len(), 1);
    press(&mut harness, Modifiers::NONE, Key::F3);
    assert_eq!(harness.state().app.tabs[0].panes.len(), 2);
    press(&mut harness, Modifiers::NONE, Key::F3);
    assert_eq!(harness.state().app.tabs[0].panes.len(), 1);
}

#[test]
fn searching_narrows_the_files_and_escape_brings_them_back() {
    let scratch = Scratch::new("app-search");
    scratch.file("notes.txt", "");
    scratch.file("other.txt", "");
    let mut harness = window(&scratch.0);
    press(&mut harness, CTRL, Key::F);
    send(&mut harness, ui::Event::Text("note".into()));
    assert_eq!(names(&harness.state().app), ["notes.txt"]);
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert_eq!(names(&harness.state().app).len(), 2);
}

#[test]
fn a_right_click_within_one_frame_keeps_its_menu_open() {
    let scratch = Scratch::new("app-menu");
    scratch.file("a.txt", "");
    let mut harness = window(&scratch.0);
    // Far to the right: until the menu has been measured, it is placed further left than this.
    let row = harness.get_by_label("a.txt").rect();
    let pos = ui::pos2(row.right() - 20.0, row.center().y);
    let button = |pressed| ui::Event::PointerButton {
        pos,
        button: ui::PointerButton::Secondary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let events = &mut harness.input_mut().events;
    events.push(ui::Event::PointerMoved(pos));
    events.push(button(true));
    events.push(button(false));
    frames(&mut harness);
    assert!(harness.state().app.menu.is_some());
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(harness.state().app.menu.is_none());
}

#[test]
fn an_open_menu_keeps_the_keys_from_the_files() {
    let scratch = Scratch::new("app-menu-keys");
    let file = scratch.file("a.txt", "");
    let mut harness = window(&scratch.0);
    click(&mut harness, "a.txt");
    click(&mut harness, "Main menu");
    press(&mut harness, Modifiers::NONE, Key::Delete);
    assert!(file.exists() && harness.state().app.jobs.running.is_empty());
    press(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!egui::Popup::is_any_open(&harness.ctx));
    assert_eq!(selected(&harness.state().app), ["a.txt"]);
}

#[test]
fn saving_over_a_file_with_enter_asks_first() {
    let scratch = Scratch::new("app-replace");
    scratch.file("report.pdf", "old");
    let mut harness = window(&scratch.0);
    let question = choose::Question {
        app_id: String::new(),
        parent: String::new(),
        title: "Save".into(),
        kind: choose::Kind::Save {
            name: "report.pdf".into(),
        },
        accept_label: None,
        modal: true,
        filters: Vec::new(),
        current_filter: None,
        choices: Vec::new(),
        folder: Some(choose::bytes(&scratch.0)),
    };
    harness.state_mut().app.chooser = Some(Chooser::new(question));
    frames(&mut harness);
    press(&mut harness, Modifiers::NONE, Key::Enter);
    assert!(
        harness.state().app.dialogs.is_open(),
        "the question must stay until it is answered"
    );
}
