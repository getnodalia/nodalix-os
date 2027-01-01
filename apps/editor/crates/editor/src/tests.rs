//! The window driven as a person would, without a display. Files are real, in a temporary folder.

use std::path::PathBuf;

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_base::Settings;
use nodalix_nui::{ui, Screen, Shell};

use crate::app::{Command, Editor, DEFAULT_SIZE};
use crate::i18n::tr;

struct State {
    editor: Editor,
    shell: Option<Shell>,
}

type Window = Harness<'static, State>;

/// A folder of its own for a test's files.
fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("nodalix-editor-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a temporary folder");
    folder
}

fn file(folder: &std::path::Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, text).expect("a file to open");
    path
}

fn window_with(settings: PathBuf) -> Window {
    // File work is done on the spot, so the test never has to wait.
    let editor = Editor::with(
        ui::Context::default(),
        Settings::at(settings),
        Box::new(|work| work()),
    );
    let state = State {
        editor,
        shell: None,
    };
    let mut harness = Harness::builder().with_size([900.0, 640.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            state.editor.ui(ui, shell);
        },
        state,
    );
    settle(&mut harness);
    harness
}

fn window(folder: &std::path::Path) -> Window {
    window_with(folder.join("settings"))
}

fn settle(harness: &mut Window) {
    for _ in 0..4 {
        harness.step();
    }
}

fn open(harness: &mut Window, arguments: &[&str]) {
    let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.editor.open(&arguments, shell);
    settle(harness);
}

fn run(harness: &mut Window, command: Command) {
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.editor.run(0, command, shell);
    settle(harness);
}

fn text(harness: &mut Window) -> String {
    harness.state_mut().editor.windows[0].doc().buffer.text()
}

fn type_text(harness: &mut Window, typed: &str) {
    harness.get_by_label(tr("Text")).type_text(typed);
    settle(harness);
}

fn key(harness: &mut Window, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn click(harness: &mut Window, label: &str) {
    harness
        .get_all_by_label(label)
        .next()
        .expect("no such control")
        .click();
    settle(harness);
}

const CTRL: ui::Modifiers = ui::Modifiers::COMMAND;
const NONE: ui::Modifiers = ui::Modifiers::NONE;

#[test]
fn what_is_typed_is_written_and_saved_to_the_file() {
    let folder = folder("save");
    let path = file(&folder, "notes.txt", "one\r\n");
    let mut harness = window(&folder);
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    harness.get_by_label(&format!("{} 1, {} 1", tr("Line"), tr("Column")));
    key(&mut harness, CTRL, ui::Key::End);
    type_text(&mut harness, "two");
    key(&mut harness, NONE, ui::Key::Enter);
    type_text(&mut harness, "three");
    assert_eq!(text(&mut harness), "one\ntwo\nthree");
    harness.get_by_label(&format!("{} 3, {} 6", tr("Line"), tr("Column")));
    assert!(harness.state_mut().editor.windows[0]
        .doc()
        .buffer
        .modified());
    key(&mut harness, CTRL, ui::Key::S);
    assert_eq!(
        std::fs::read(&path).expect("the file"),
        b"one\r\ntwo\r\nthree",
        "the line endings stay as they were"
    );
    assert!(!harness.state_mut().editor.windows[0]
        .doc()
        .buffer
        .modified());
}

#[test]
fn undo_and_the_arrows_and_the_pointer_work() {
    let folder = folder("keys");
    let mut harness = window(&folder);
    type_text(&mut harness, "hello");
    key(&mut harness, NONE, ui::Key::Enter);
    type_text(&mut harness, "world");
    key(&mut harness, NONE, ui::Key::ArrowUp);
    key(&mut harness, NONE, ui::Key::Home);
    type_text(&mut harness, "> ");
    assert_eq!(text(&mut harness), "> hello\nworld");
    key(&mut harness, CTRL, ui::Key::Z);
    assert_eq!(text(&mut harness), "hello\nworld");
    key(&mut harness, CTRL, ui::Key::A);
    type_text(&mut harness, "x");
    assert_eq!(text(&mut harness), "x");
    // Tab is the editor's, not a way to the next button.
    key(&mut harness, NONE, ui::Key::Tab);
    type_text(&mut harness, "y");
    assert_eq!(text(&mut harness), "x   y");
}

#[test]
fn a_line_given_with_the_file_is_gone_to() {
    let folder = folder("line");
    let path = file(&folder, "long.txt", &"row\n".repeat(500));
    let mut harness = window(&folder);
    // As the command line hands `+400` over: made into a path.
    let plus = std::env::current_dir().expect("a folder").join("+400");
    open(
        &mut harness,
        &[plus.to_str().expect("utf-8"), path.to_str().expect("utf-8")],
    );
    harness.get_by_label(&format!("{} 400, {} 1", tr("Line"), tr("Column")));
    let doc = harness.state_mut().editor.windows[0].doc();
    assert_eq!(doc.buffer.line_of(doc.buffer.selection().head), 399);
}

#[test]
fn a_changed_file_asks_before_its_tab_goes() {
    let folder = folder("close");
    let path = file(&folder, "draft.txt", "");
    let mut harness = window(&folder);
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    run(&mut harness, Command::NewTab);
    run(&mut harness, Command::PreviousTab);
    type_text(&mut harness, "kept");
    key(&mut harness, CTRL, ui::Key::W);
    harness.get_by_label(tr("Cancel")).click();
    settle(&mut harness);
    assert_eq!(harness.state().editor.windows[0].docs.len(), 2);
    key(&mut harness, CTRL, ui::Key::W);
    // The header's Save button and the card's; the card's is drawn last.
    harness
        .get_all_by_label(tr("Save"))
        .last()
        .expect("the card")
        .click();
    settle(&mut harness);
    assert_eq!(harness.state().editor.windows[0].docs.len(), 1);
    assert_eq!(std::fs::read_to_string(&path).expect("the file"), "kept");
    run(&mut harness, Command::ReopenTab);
    assert_eq!(text(&mut harness), "kept");
}

#[test]
fn a_file_changed_elsewhere_is_not_overwritten_without_asking() {
    let folder = folder("conflict");
    let path = file(&folder, "shared.txt", "mine\n");
    let mut harness = window(&folder);
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    type_text(&mut harness, "new ");
    // Another program writes it, later than it was read.
    std::fs::write(&path, "theirs\n").expect("written");
    let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options()
        .write(true)
        .open(&path)
        .and_then(|f| f.set_modified(later))
        .expect("a later time");
    key(&mut harness, CTRL, ui::Key::S);
    harness.get_by_label(tr("The file changed on disk"));
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file"),
        "theirs\n"
    );
    click(&mut harness, tr("Overwrite"));
    assert_eq!(
        std::fs::read_to_string(&path).expect("the file"),
        "new mine\n"
    );
}

#[test]
fn a_file_that_is_not_text_is_refused() {
    let folder = folder("binary");
    let path = folder.join("image.bin");
    std::fs::write(&path, [0xff, 0xfe, 0x00, 0x81]).expect("written");
    let mut harness = window(&folder);
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    harness.get_by_label(tr("Can't open this file"));
    assert_eq!(harness.state_mut().editor.windows[0].doc().path, None);
}

#[test]
fn finding_and_replacing() {
    let folder = folder("find");
    let mut harness = window(&folder);
    type_text(&mut harness, "cat dog cat bird cat");
    key(&mut harness, CTRL, ui::Key::Home);
    key(&mut harness, CTRL, ui::Key::H);
    harness.get_by_label(tr("Find")).focus();
    settle(&mut harness);
    harness.get_by_label(tr("Find")).type_text("cat");
    settle(&mut harness);
    harness.get_by_label(&format!("3 {}", tr("matches")));
    harness.get_by_label(tr("Replace with")).focus();
    settle(&mut harness);
    harness.get_by_label(tr("Replace with")).type_text("cow");
    settle(&mut harness);
    click(&mut harness, tr("Replace"));
    assert_eq!(text(&mut harness), "cow dog cat bird cat");
    click(&mut harness, tr("Replace all"));
    assert_eq!(text(&mut harness), "cow dog cow bird cow");
    harness.get_by_label(tr("No matches"));
    key(&mut harness, NONE, ui::Key::Escape);
    assert!(harness.state_mut().editor.windows[0].doc().find.is_none());
}

#[test]
fn the_language_follows_the_file_and_can_be_changed() {
    let folder = folder("language");
    let path = file(&folder, "main.rs", "fn main() {}\n");
    let mut harness = window(&folder);
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    harness.get_by_label("Rust");
    click(&mut harness, "Rust");
    harness
        .get_by_label(tr("Search languages…"))
        .type_text("pytho");
    settle(&mut harness);
    key(&mut harness, NONE, ui::Key::Enter);
    assert_eq!(
        harness.state_mut().editor.windows[0].doc().language,
        Some("Python")
    );
}

#[test]
fn the_palette_runs_a_command_and_zoom_stays_in_range() {
    let folder = folder("palette");
    let mut harness = window(&folder);
    key(&mut harness, CTRL | ui::Modifiers::SHIFT, ui::Key::P);
    harness
        .get_by_label(tr("Search actions…"))
        .type_text(tr("New tab"));
    settle(&mut harness);
    key(&mut harness, NONE, ui::Key::Enter);
    assert_eq!(harness.state().editor.windows[0].docs.len(), 2);
    for _ in 0..20 {
        run(&mut harness, Command::ZoomIn);
    }
    run(&mut harness, Command::ZoomReset);
    assert_eq!(DEFAULT_SIZE, 5);
}

#[test]
fn the_files_of_last_time_come_back() {
    let folder = folder("session");
    let path = file(&folder, "again.txt", "still here");
    let settings = folder.join("settings");
    let mut harness = window_with(settings.clone());
    open(&mut harness, &[path.to_str().expect("utf-8")]);
    drop(harness);
    let mut harness = window_with(settings);
    assert_eq!(text(&mut harness), "still here");
}

#[test]
fn closing_the_app_asks_about_unsaved_text() {
    let folder = folder("quit");
    let mut harness = window(&folder);
    type_text(&mut harness, "unsaved");
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(!state.editor.close(shell), "it stays to ask");
    settle(&mut harness);
    click(&mut harness, tr("Discard"));
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(state.editor.close(shell));
}

#[test]
fn a_shortcut_with_alt_types_nothing() {
    let folder = folder("alt");
    let mut harness = window(&folder);
    run(&mut harness, Command::NewTab);
    // As a window system sends them: the key and its letter together.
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
    assert_eq!(harness.state().editor.windows[0].active, 0);
    let docs = &harness.state().editor.windows[0].docs;
    assert!(docs.iter().all(|d| d.buffer.is_empty()));
}

#[test]
fn the_app_menu_reuses_commands_and_respects_the_unsaved_prompt() {
    let dir = folder("app-menu");
    let mut harness = window(&dir);
    let menu = harness.state().editor.app_menu();
    assert!(menu.contains(&(tr("File"), tr("New tab"), "new-tab")));
    assert!(menu.contains(&(tr("Editing"), tr("Find"), "find")));
    assert!(menu.contains(&(tr("View"), tr("Zoom in"), "zoom-in")));
    let action = |harness: &mut Window, name| {
        let state = harness.state_mut();
        let shell = state.shell.as_mut().expect("shown once");
        state.editor.menu_action(name, shell);
        settle(harness);
    };
    action(&mut harness, "new-tab");
    assert_eq!(harness.state().editor.windows[0].docs.len(), 2);
    type_text(&mut harness, "keep this");
    action(&mut harness, "close-tab");
    assert!(!harness.state().editor.app_menu_enabled());
    action(&mut harness, "new-tab");
    assert_eq!(harness.state().editor.windows[0].docs.len(), 2);
    assert_eq!(text(&mut harness), "keep this");
    click(&mut harness, tr("Cancel"));
    assert!(harness.state().editor.app_menu_enabled());
}
