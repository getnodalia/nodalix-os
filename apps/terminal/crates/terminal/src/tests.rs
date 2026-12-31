// SPDX-License-Identifier: GPL-3.0-or-later
//! The window driven as a person would, without a display, over real shells.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::{ui, Screen, Shell};
use terminal_core::alacritty_terminal::grid::Dimensions;
use terminal_core::alacritty_terminal::index::{Column, Line};
use terminal_core::{Launch, Settings};

use crate::app::{Command, Terminal};
use crate::i18n::tr;

struct State {
    app: Terminal,
    shell: Option<Shell>,
}

type Window = Harness<'static, State>;

const CTRL: ui::Modifiers = ui::Modifiers::COMMAND;
const NONE: ui::Modifiers = ui::Modifiers::NONE;

fn ctrl_shift() -> ui::Modifiers {
    CTRL.plus(ui::Modifiers::SHIFT)
}

/// A settings file of its own for a test.
fn settings(name: &str) -> PathBuf {
    let folder = std::env::temp_dir().join(format!(
        "nodalix-terminal-test-{}-{name}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&folder);
    folder.join("terminal.json")
}

fn window_with(name: &str, asked: Option<&Launch>) -> Window {
    let app = Terminal::with(
        ui::Context::default(),
        Some(settings(name)),
        vec!["/bin/sh".into()],
        Box::new(|_| {}),
    );
    let state = State { app, shell: None };
    let word = asked.map(|launch| launch.encode(Some(std::path::Path::new("/"))));
    let mut harness = Harness::builder().with_size([900.0, 560.0]).build_ui_state(
        move |ui, state: &mut State| {
            if state.shell.is_none() {
                let mut shell = Shell::detached(ui.ctx().clone());
                // As the window does before its first frame.
                if let Some(word) = &word {
                    state.app.open(std::slice::from_ref(word), &mut shell);
                }
                state.shell = Some(shell);
            }
            if let Some(shell) = &mut state.shell {
                state.app.ui(ui, shell);
            }
        },
        state,
    );
    settle(&mut harness);
    harness
}

fn window(name: &str) -> Window {
    let harness = window_with(name, None);
    wait(harness, |h| {
        screen(h).contains('$') || screen(h).contains('#')
    })
}

fn settle(harness: &mut Window) {
    for _ in 0..3 {
        harness.step();
    }
}

/// Runs frames until `done`, while the programs do their work.
fn wait(mut harness: Window, done: impl Fn(&Window) -> bool) -> Window {
    until(&mut harness, done);
    harness
}

fn until(harness: &mut Window, done: impl Fn(&Window) -> bool) {
    let start = Instant::now();
    while !done(harness) {
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "nothing:\n{}",
            screen(harness)
        );
        std::thread::sleep(Duration::from_millis(10));
        harness.step();
    }
}

/// The text on the screen of the pane in use.
fn screen(harness: &Window) -> String {
    let app = &harness.state().app;
    let Some(pane) = app.tabs.get(app.active).and_then(|t| t.current()) else {
        return String::new();
    };
    let term = pane.session.term.lock();
    let offset = term.grid().display_offset() as i32;
    let mut out = String::new();
    for row in 0..term.screen_lines() as i32 {
        let line = &term.grid()[Line(row - offset)];
        for column in 0..term.columns() {
            out.push(line[Column(column)].c);
        }
        out.push('\n');
    }
    out
}

fn panes(harness: &Window) -> usize {
    let app = &harness.state().app;
    app.tabs.get(app.active).map_or(0, |t| t.panes.len())
}

fn key(harness: &mut Window, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn event(harness: &mut Window, event: ui::Event) {
    harness.input_mut().events.push(event);
    settle(harness);
}

fn type_text(harness: &mut Window, text: &str) {
    event(harness, ui::Event::Text(text.to_string()));
}

fn key_down(key: ui::Key, modifiers: ui::Modifiers) -> ui::Event {
    ui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

/// Types a command and Enter.
fn enter(harness: &mut Window, command: &str) {
    type_text(harness, command);
    key(harness, NONE, ui::Key::Enter);
}

fn click(harness: &mut Window, label: &str) {
    harness
        .get_all_by_label(label)
        // What is over the window is drawn, and listed, after it.
        .last()
        .expect("no such control")
        .click();
    settle(harness);
}

fn copied(harness: &Window) -> Option<String> {
    harness
        .output()
        .platform_output
        .commands
        .iter()
        .find_map(|c| match c {
            ui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        })
}

#[test]
fn what_is_typed_runs_in_the_shell() {
    let mut harness = window("typing");
    enter(&mut harness, "echo hi-$((40+2)) $TERM_PROGRAM");
    until(&mut harness, |h| {
        screen(h).contains("hi-42 nodalix-terminal")
    });
    // Control keys are the program's, also those that other apps take as shortcuts.
    type_text(&mut harness, "rubbish");
    key(&mut harness, CTRL, ui::Key::T);
    key(&mut harness, CTRL, ui::Key::U);
    assert_eq!(harness.state().app.tabs.len(), 1);
    enter(&mut harness, "echo clean-$?");
    until(&mut harness, |h| screen(h).contains("clean-0"));
}

#[test]
fn tabs_are_opened_chosen_and_closed_from_the_keyboard() {
    let mut harness = window("tabs");
    enter(&mut harness, "cd /tmp");
    until(&mut harness, |h| h.state().app.title() == "tmp");
    key(&mut harness, ctrl_shift(), ui::Key::T);
    assert_eq!(harness.state().app.tabs.len(), 2);
    assert_eq!(harness.state().app.active, 1);
    // The new one starts where the old one was.
    until(&mut harness, |h| h.state().app.title() == "tmp");

    // As a window system sends them: the key and its digit together.
    let events = &mut harness.input_mut().events;
    events.push(ui::Event::Key {
        key: ui::Key::Num1,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: ui::Modifiers::ALT,
    });
    events.push(ui::Event::Text("1".into()));
    settle(&mut harness);
    assert_eq!(harness.state().app.active, 0);
    enter(&mut harness, "echo first");
    until(&mut harness, |h| screen(h).contains("\nfirst"));

    key(&mut harness, CTRL, ui::Key::PageDown);
    assert_eq!(harness.state().app.active, 1);
    key(&mut harness, ctrl_shift(), ui::Key::W);
    assert_eq!(harness.state().app.tabs.len(), 1);
    // A shell that ends takes its tab, and the last tab the window.
    enter(&mut harness, "exit");
    until(&mut harness, |h| h.state().app.tabs.is_empty());
}

#[test]
fn a_shortcut_in_a_batch_keeps_each_command_in_its_own_tab() {
    let mut harness = window("batched-tabs");
    key(&mut harness, ctrl_shift(), ui::Key::T);
    until(&mut harness, |h| {
        screen(h).contains('$') || screen(h).contains('#')
    });
    harness.input_mut().events.extend([
        ui::Event::Text("echo old-$((8+2))".into()),
        key_down(ui::Key::Enter, NONE),
        key_down(ui::Key::Num1, ui::Modifiers::ALT),
        ui::Event::Text("1".into()),
        ui::Event::Text("echo new-$((8+3))".into()),
        key_down(ui::Key::Enter, NONE),
    ]);
    until(&mut harness, |h| {
        h.state().app.active == 0 && screen(h).contains("\nnew-11")
    });
    assert!(!screen(&harness).contains("old-"));
    key(&mut harness, ui::Modifiers::ALT, ui::Key::Num2);
    until(&mut harness, |h| screen(h).contains("\nold-10"));
    assert!(!screen(&harness).contains("new-"));
}

#[test]
fn a_batched_tab_shortcut_without_a_digit_echo_leaves_unrelated_text_alone() {
    let mut harness = window("batched-no-echo");
    harness.input_mut().events.extend([
        key_down(ui::Key::Num1, ui::Modifiers::ALT),
        ui::Event::Text("echo kept-$((4+3))".into()),
        key_down(ui::Key::Enter, NONE),
    ]);
    until(&mut harness, |h| screen(h).contains("\nkept-7"));
}

#[test]
fn text_batched_with_find_and_zoom_stays_in_the_search_field() {
    let mut harness = window("batched-find");
    harness.input_mut().events.extend([
        key_down(ui::Key::F, ctrl_shift()),
        ui::Event::Text("needle".into()),
        key_down(ui::Key::Plus, CTRL),
        ui::Event::Text("-after".into()),
    ]);
    until(&mut harness, |h| {
        h.state()
            .app
            .find
            .as_ref()
            .is_some_and(|f| f.query == "needle-after")
    });
    assert!(harness.state().app.zoom > 1.0);
    key(&mut harness, NONE, ui::Key::Escape);
    enter(&mut harness, "echo clean-$((2+3))");
    until(&mut harness, |h| screen(h).contains("\nclean-5"));
    assert!(!screen(&harness).contains("needle"));
}

#[test]
fn a_tab_is_split_moved_through_and_put_back() {
    let mut harness = window("splits");
    key(&mut harness, ctrl_shift(), ui::Key::O);
    key(&mut harness, ctrl_shift(), ui::Key::E);
    assert_eq!(panes(&harness), 3);
    let active = |h: &Window| {
        let app = &h.state().app;
        app.tabs[0].active
    };
    let third = active(&harness);
    key(&mut harness, ctrl_shift(), ui::Key::ArrowUp);
    let second = active(&harness);
    key(&mut harness, ctrl_shift(), ui::Key::ArrowLeft);
    let first = active(&harness);
    assert!(first != second && second != third && first != third);

    key(&mut harness, ctrl_shift(), ui::Key::Enter);
    assert!(harness.state().app.tabs[0].zoomed);
    key(&mut harness, ctrl_shift(), ui::Key::ArrowRight);
    assert!(!harness.state().app.tabs[0].zoomed);

    key(&mut harness, ctrl_shift(), ui::Key::W);
    assert_eq!(panes(&harness), 2);
    key(&mut harness, ctrl_shift(), ui::Key::W);
    assert_eq!(panes(&harness), 1);
    assert_eq!(harness.state().app.tabs.len(), 1);
}

#[test]
fn closing_over_a_running_program_asks() {
    let mut harness = window("busy");
    enter(&mut harness, "sleep 30");
    until(&mut harness, |h| {
        let app = &h.state().app;
        app.tabs[0].current().is_some_and(|p| p.session.is_busy())
    });
    key(&mut harness, ctrl_shift(), ui::Key::W);
    assert!(harness.query_by_label(tr("Cancel")).is_some());
    // Enter is not a yes.
    key(&mut harness, NONE, ui::Key::Enter);
    assert!(harness.query_by_label(tr("Cancel")).is_none());
    assert_eq!(harness.state().app.tabs.len(), 1);

    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(!state.app.close(shell), "the window waits for the answer");
    settle(&mut harness);
    click(&mut harness, tr("Cancel"));

    key(&mut harness, ctrl_shift(), ui::Key::W);
    click(&mut harness, tr("Close"));
    assert!(harness.state().app.tabs.is_empty());
}

#[test]
fn text_is_found_copied_and_pasted() {
    let mut harness = window("find");
    enter(&mut harness, "echo nee''dle");
    until(&mut harness, |h| screen(h).contains("\nneedle"));
    key(&mut harness, ctrl_shift(), ui::Key::F);
    type_text(&mut harness, "NEEDLE");
    let found = |h: &Window| {
        let find = h.state().app.find.as_ref().expect("the bar");
        find.search.current.is_some()
    };
    assert!(found(&harness));
    key(&mut harness, NONE, ui::Key::Enter);
    assert!(found(&harness));
    key(&mut harness, NONE, ui::Key::Escape);
    assert!(harness.state().app.find.is_none());

    // With a selection Ctrl+C copies; without, it interrupts.
    key(&mut harness, ctrl_shift(), ui::Key::A);
    harness.input_mut().events.push(ui::Event::Key {
        key: ui::Key::C,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: CTRL,
    });
    harness.step();
    assert!(copied(&harness).expect("a copy").contains("needle"));
    settle(&mut harness);
    type_text(&mut harness, "half a line");
    key(&mut harness, CTRL, ui::Key::C);
    enter(&mut harness, "echo after-$((1+1))");
    until(&mut harness, |h| screen(h).contains("after-2"));

    // A shell may hold a pasted new line back, so Enter is pressed as a person would.
    event(&mut harness, ui::Event::Paste("echo past''ed".into()));
    key(&mut harness, NONE, ui::Key::Enter);
    until(&mut harness, |h| screen(h).contains("\npasted"));
}

#[test]
fn the_palette_and_the_preferences_work() {
    let mut harness = window("palette");
    key(&mut harness, ctrl_shift(), ui::Key::P);
    type_text(&mut harness, tr("Split down"));
    key(&mut harness, NONE, ui::Key::Enter);
    assert_eq!(panes(&harness), 2);

    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.app.run(Command::Preferences, shell);
    settle(&mut harness);
    click(&mut harness, tr("Copy when selecting"));
    click(&mut harness, tr("Larger letters"));
    let file = std::env::temp_dir()
        .join(format!(
            "nodalix-terminal-test-{}-palette",
            std::process::id()
        ))
        .join("terminal.json");
    let saved = Settings::load(&file);
    assert!(saved.copy_on_select);
    assert_eq!(saved.font_size, 12.0);

    key(&mut harness, CTRL, ui::Key::Plus);
    assert!(harness.state().app.zoom == 1.0, "not under the preferences");
    key(&mut harness, NONE, ui::Key::Escape);
    key(&mut harness, CTRL, ui::Key::Plus);
    assert!(harness.state().app.zoom > 1.0);
    key(&mut harness, CTRL, ui::Key::Num0);
    assert!(harness.state().app.zoom == 1.0);
}

#[test]
fn a_command_that_fails_stays_to_be_read() {
    let asked = Launch {
        command: Some(vec!["/bin/sh".into(), "-c".into(), "exit 3".into()]),
        title: Some("Build".into()),
        ..Launch::default()
    };
    let mut harness = window_with("fails", Some(&asked));
    assert_eq!(harness.state().app.title(), "Build");
    until(&mut harness, |h| screen(h).contains("— 3]"));
    assert_eq!(harness.state().app.tabs.len(), 1);
}

#[test]
fn a_command_that_works_takes_its_tab_with_it() {
    let asked = Launch {
        command: Some(vec!["/bin/true".into()]),
        ..Launch::default()
    };
    let mut harness = window_with("works", Some(&asked));
    until(&mut harness, |h| h.state().app.tabs.is_empty());
}

/// Where a cell of the only terminal is on the window.
fn cell(harness: &Window, column: f32, row: f32) -> ui::Pos2 {
    let rect = harness.get_by_label(tr("Terminal")).rect();
    let app = &harness.state().app;
    let pane = app.tabs[app.active].current().expect("a pane");
    let size = pane.session.size();
    // The padding the view leaves, and a cell as near as the grid's size tells.
    let width = (rect.width() - 16.0) / f32::from(size.columns);
    let height = (rect.height() - 16.0) / f32::from(size.lines);
    rect.min + ui::vec2(8.0 + column * width, 8.0 + row * height)
}

fn button(at: ui::Pos2, button: ui::PointerButton, pressed: bool) -> ui::Event {
    ui::Event::PointerButton {
        pos: at,
        button,
        pressed,
        modifiers: NONE,
    }
}

fn press(harness: &mut Window, at: ui::Pos2, which: ui::PointerButton) {
    let events = &mut harness.input_mut().events;
    events.push(ui::Event::PointerMoved(at));
    events.push(button(at, which, true));
    harness.step();
    harness.input_mut().events.push(button(at, which, false));
    settle(harness);
}

fn selection(harness: &Window) -> Option<String> {
    let app = &harness.state().app;
    app.tabs[app.active].current()?.session.selection()
}

#[test]
fn the_pointer_selects_and_opens_the_menu() {
    let mut harness = window("pointer");
    enter(
        &mut harness,
        r"printf '\033[H\033[2J'; echo alpha beta gamma",
    );
    until(&mut harness, |h| screen(h).starts_with("alpha beta"));

    // Dragging over "beta".
    let from = cell(&harness, 6.1, 0.5);
    let to = cell(&harness, 9.9, 0.5);
    let events = &mut harness.input_mut().events;
    events.push(ui::Event::PointerMoved(from));
    events.push(button(from, ui::PointerButton::Primary, true));
    harness.step();
    harness.input_mut().events.push(ui::Event::PointerMoved(to));
    harness.step();
    harness
        .input_mut()
        .events
        .push(button(to, ui::PointerButton::Primary, false));
    settle(&mut harness);
    assert_eq!(selection(&harness).as_deref(), Some("beta"));

    let right = cell(&harness, 2.0, 0.5);
    press(&mut harness, right, ui::PointerButton::Secondary);
    click(&mut harness, tr("Select all"));
    // Everything, what scrolled away included.
    let all = selection(&harness).expect("all");
    assert!(all.contains("alpha beta gamma") && all.len() > "alpha beta gamma".len() + 4);
}

#[test]
fn a_program_that_asks_for_the_mouse_gets_it() {
    let mut harness = window("mouse");
    // Report presses in the modern form, and show the bytes received.
    enter(
        &mut harness,
        r"printf '\033[H\033[2J\033[?1000h\033[?1006h'; cat -v",
    );
    until(&mut harness, |h| {
        let app = &h.state().app;
        let pane = app.tabs[0].current().expect("a pane");
        pane.session.is_busy()
    });
    let at = cell(&harness, 4.5, 2.5);
    press(&mut harness, at, ui::PointerButton::Primary);
    key(&mut harness, NONE, ui::Key::Enter);
    until(&mut harness, |h| screen(h).contains("^[[<0;5;3M^[[<0;5;3m"));
    assert_eq!(selection(&harness), None);
}
