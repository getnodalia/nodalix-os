//! The window driven as a person would, without a display. Files are real, in a temporary folder.

use std::path::{Path, PathBuf};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::ui::{self, Key, Modifiers};
use nodalix_nui::{Reply, Screen, Shell};
use vista_core::raster::Raster;

use crate::app::{Command, Content, Vista};
use crate::i18n::tr;
use crate::pixels;

struct State {
    vista: Vista,
    shell: Option<Shell>,
}

type Window = Harness<'static, State>;

/// A folder of its own for a test's files.
fn folder(name: &str) -> PathBuf {
    let folder =
        std::env::temp_dir().join(format!("nodalix-vista-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).expect("a temporary folder");
    folder
}

fn file(folder: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = folder.join(name);
    std::fs::write(&path, bytes).expect("a file to open");
    path
}

fn picture(folder: &Path, name: &str, width: usize, height: usize) -> PathBuf {
    let path = folder.join(name);
    let raster = Raster::new(width, height, vec![200; width * height * 4]).expect("a picture");
    pixels::save(&raster, &path).expect("written");
    path
}

fn document(folder: &Path) -> PathBuf {
    file(folder, "paper.pdf", crate::markup::tests::PDF.as_bytes())
}

fn window() -> Window {
    // Files are read on the spot and nothing is heard, so the test never has to wait.
    let vista = Vista::with(ui::Context::default(), Box::new(|work| work()), true);
    let state = State { vista, shell: None };
    let mut harness = Harness::builder()
        .with_size([1000.0, 720.0])
        .build_ui_state(
            |ui, state: &mut State| {
                let shell = state
                    .shell
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                state.vista.ui(ui, shell);
            },
            state,
        );
    settle(&mut harness);
    harness
}

fn settle(harness: &mut Window) {
    for _ in 0..4 {
        harness.step();
    }
}

fn open(harness: &mut Window, paths: &[&Path]) {
    let arguments: Vec<String> = paths
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.vista.open(&arguments, shell);
    settle(harness);
}

fn run(harness: &mut Window, command: Command) {
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.vista.run(command, shell);
    settle(harness);
}

fn reply(harness: &mut Window, reply: Reply) {
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    state.vista.reply(reply, shell);
    settle(harness);
}

fn key(harness: &mut Window, modifiers: Modifiers, key: Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn click(harness: &mut Window, label: &str) {
    harness.get_by_label(label).click();
    settle(harness);
}

fn shown(harness: &Window) -> String {
    harness.state().vista.title()
}

fn subtitle(harness: &Window) -> String {
    harness.state().vista.subtitle()
}

#[test]
fn an_empty_window_offers_to_open_a_file() {
    let mut harness = window();
    assert_eq!(shown(&harness), tr("Preview"));
    harness.get_by_label(tr("Nothing to preview"));
    harness.get_by_label(tr("Open file…"));
    run(&mut harness, Command::Info);
    assert!(harness.state().vista.sheet.is_none());
}

#[test]
fn the_arrows_move_through_the_pictures_of_a_folder() {
    let folder = folder("arrows");
    let first = picture(&folder, "a.png", 40, 20);
    picture(&folder, "b.png", 30, 30);
    let mut harness = window();
    open(&mut harness, &[&first]);
    assert_eq!(shown(&harness), "a.png");
    assert_eq!(subtitle(&harness), format!("1 {} 2 · 40 × 20", tr("of")));
    harness.get_by_label(tr("Picture"));

    key(&mut harness, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(shown(&harness), "b.png");
    key(&mut harness, Modifiers::NONE, Key::ArrowRight);
    assert_eq!(shown(&harness), "b.png", "there is no more");
    click(&mut harness, tr("Previous"));
    assert_eq!(shown(&harness), "a.png");

    run(&mut harness, Command::Info);
    harness.get_by_label(tr("Information"));
    harness.get_by_label(tr("Dimensions"));
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(harness.state().vista.sheet.is_none());
}

#[test]
fn changes_to_a_picture_are_asked_about_before_leaving_it() {
    let folder = folder("unsaved");
    let first = picture(&folder, "a.png", 40, 20);
    picture(&folder, "b.png", 30, 30);
    let mut harness = window();
    open(&mut harness, &[&first]);
    run(&mut harness, Command::Edit);
    click(&mut harness, tr("Rotate right"));
    assert!(harness.state().vista.modified());
    assert!(subtitle(&harness).ends_with(tr("Edited")));

    key(&mut harness, Modifiers::NONE, Key::ArrowRight);
    harness.get_by_label(tr("Save changes?"));
    click(&mut harness, tr("Cancel"));
    assert_eq!(shown(&harness), "a.png");

    // The window does not close over them either.
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(!state.vista.close(shell));
    settle(&mut harness);
    click(&mut harness, tr("Cancel"));

    key(&mut harness, Modifiers::COMMAND, Key::S);
    assert!(!harness.state().vista.modified());
    let written = pixels::open(&first).expect("the picture");
    assert_eq!((written.width(), written.height()), (20, 40));

    click(&mut harness, tr("Rotate right"));
    key(&mut harness, Modifiers::NONE, Key::ArrowRight);
    click(&mut harness, tr("Discard"));
    assert_eq!(shown(&harness), "b.png");
    let kept = pixels::open(&first).expect("the picture");
    assert_eq!((kept.width(), kept.height()), (20, 40));
}

#[test]
fn a_copy_is_saved_where_asked_and_then_shown() {
    let folder = folder("copy");
    let first = picture(&folder, "a.png", 40, 20);
    let mut harness = window();
    open(&mut harness, &[&first]);
    run(&mut harness, Command::SaveAs);
    let copy = folder.join("copy.png");
    reply(&mut harness, Reply::Files(vec![copy.clone()]));
    assert!(copy.exists());
    assert_eq!(shown(&harness), "copy.png");
}

#[test]
fn a_pdf_is_read_searched_and_given_pages() {
    let folder = folder("pdf");
    let paper = document(&folder);
    let mut harness = window();
    open(&mut harness, &[&paper]);
    let page = format!("{} 1 {} 1", tr("Page"), tr("of"));
    assert_eq!(subtitle(&harness), page);

    key(&mut harness, Modifiers::COMMAND, Key::F);
    harness
        .get_by_label(tr("Find in document"))
        .type_text("Nodalix");
    settle(&mut harness);
    harness.get_by_label(&format!("1 {} 1", tr("of")));
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(harness.query_by_label(tr("Find in document")).is_none());

    run(&mut harness, Command::Page(crate::pdf::PageAction::Insert));
    reply(&mut harness, Reply::Files(vec![paper.clone()]));
    assert!(subtitle(&harness).starts_with(&format!("{} 2 {} 2", tr("Page"), tr("of"))));
    assert!(harness.state().vista.modified());

    key(&mut harness, Modifiers::COMMAND, Key::Z);
    assert!(subtitle(&harness).starts_with(&page));
    assert!(!harness.state().vista.modified());

    run(&mut harness, Command::Page(crate::pdf::PageAction::Right));
    key(&mut harness, Modifiers::COMMAND, Key::S);
    assert!(!harness.state().vista.modified());
    let saved = crate::document::Document::open(&paper).expect("still a PDF");
    assert_eq!(saved.size(0), (792.0, 612.0));
}

#[test]
fn text_is_shown_and_what_cannot_be_is_said() {
    let folder = folder("text");
    let notes = file(&folder, "notes.txt", b"first line\r\nsecond line\r\n");
    let blob = file(&folder, "data.bin", &[0, 1, 2, 3, 0, 0]);
    let mut harness = window();
    open(&mut harness, &[&notes]);
    let Content::Text(reading) = &harness.state().vista.content else {
        panic!("not shown as text");
    };
    assert_eq!(reading.buffer.text(), "first line\nsecond line\n");
    assert!(!reading.truncated && reading.wrap);

    open(&mut harness, &[&blob]);
    harness.get_by_label(tr("There is no preview for this kind of file."));
    open(&mut harness, &[&folder]);
    harness.get_by_label(tr("Folder"));
    harness.get_by_label(&format!("2 {}", tr("items")));
    open(&mut harness, &[&folder.join("gone.png")]);
    harness.get_by_label(tr("This file could not be read."));
}

#[test]
fn space_closes_the_window_and_escape_leaves_full_screen_first() {
    let folder = folder("close");
    let first = picture(&folder, "a.png", 8, 8);
    let mut harness = window();
    open(&mut harness, &[&first]);
    run(&mut harness, Command::Fullscreen);
    assert!(harness.state().vista.fullscreen);
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(!harness.state().vista.fullscreen);
    key(&mut harness, Modifiers::NONE, Key::Space);
    let state = harness.state_mut();
    let shell = state.shell.as_mut().expect("shown once");
    assert!(state.vista.close(shell));
}

#[test]
fn a_slideshow_goes_full_screen_on_a_picture_until_stopped() {
    let folder = folder("slides");
    let notes = file(&folder, "a.txt", b"words");
    picture(&folder, "b.png", 8, 8);
    let mut harness = window();
    open(&mut harness, &[&notes]);
    run(&mut harness, Command::Slideshow);
    assert_eq!(shown(&harness), "b.png");
    assert!(harness.state().vista.fullscreen);
    assert!(harness.state().vista.slideshow.is_some());
    key(&mut harness, Modifiers::NONE, Key::Escape);
    assert!(harness.state().vista.slideshow.is_none());
    assert!(!harness.state().vista.fullscreen);
}

/// A second of silence as a WAV file.
fn silence() -> Vec<u8> {
    let data = 8000u32;
    let mut wav = b"RIFF".to_vec();
    wav.extend((36 + data).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(8000u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(8u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend(data.to_le_bytes());
    wav.resize(wav.len() + data as usize, 128);
    wav
}

#[test]
fn a_sound_plays_and_pauses() {
    let folder = folder("sound");
    let sound = file(&folder, "quiet.wav", &silence());
    let mut harness = window();
    open(&mut harness, &[&sound]);
    let Content::Media(player) = &harness.state().vista.content else {
        panic!("GStreamer's base and good plugins are needed to play a sound");
    };
    assert!(player.is_playing() && !player.failed());
    click(&mut harness, tr("Pause"));
    let Content::Media(player) = &harness.state().vista.content else {
        panic!("the player went away");
    };
    assert!(!player.is_playing());
    assert!(harness.state().vista.sheet.is_none());
}
