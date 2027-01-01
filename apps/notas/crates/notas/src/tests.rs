//! The window driven without a display: what is clicked and typed reaches the files.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_base::Settings;
use nodalix_nui::{ui, Reply, Screen, Shell};
use notas_core::ink::{Drawing, Pen};

use crate::app::{Notes, Shelf};
use crate::i18n::tr;

struct State {
    notes: Notes,
    shell: Option<Shell>,
}

/// A notes folder of its own, and settings that are written nowhere else.
struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!("notas-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write(&self, name: &str, text: &str) {
        let path = self.0.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn read(&self, name: &str) -> String {
        std::fs::read_to_string(self.0.join(name)).unwrap()
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn window(folder: &Folder) -> Harness<'static, State> {
    let settings = Settings::at(folder.0.join(".settings.ini"));
    let state = State {
        notes: Notes::with(settings, folder.0.clone()),
        shell: None,
    };
    let mut harness = Harness::builder()
        .with_size([1040.0, 680.0])
        .build_ui_state(
            |ui, state: &mut State| {
                let shell = state.shell.get_or_insert_with(|| {
                    let mut shell = Shell::detached(ui.ctx().clone());
                    state.notes.scan(&mut shell);
                    shell
                });
                state.notes.ui(ui, shell);
            },
            state,
        );
    until(&mut harness, |state| state.notes.scanned);
    harness
}

/// Draws frames until something is so: the folder is read on another thread.
fn until(harness: &mut Harness<'static, State>, done: impl Fn(&State) -> bool) {
    let start = Instant::now();
    loop {
        harness.step();
        if done(harness.state()) {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(10),
            "it never happened"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.step();
    harness.step();
}

fn settle(harness: &mut Harness<'static, State>) {
    for _ in 0..4 {
        harness.step();
    }
}

/// Clicks the first of what is called `label`: the list comes before the notes that link here.
fn click(harness: &mut Harness<'static, State>, label: &str) {
    harness.get_all_by_label(label).next().unwrap().click();
    settle(harness);
}

fn press(harness: &mut Harness<'static, State>, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn type_text(harness: &mut Harness<'static, State>, text: &str) {
    harness.event(ui::Event::Text(text.into()));
    settle(harness);
}

fn open_path(harness: &Harness<'static, State>) -> Option<PathBuf> {
    harness.state().notes.open.as_ref().map(|o| o.path.clone())
}

#[test]
fn an_empty_folder_says_what_to_do() {
    let folder = Folder::new("empty");
    let harness = window(&folder);
    assert!(harness.state().notes.rows.is_empty());
    harness.get_by_label(tr("All notes"));
    assert_eq!(open_path(&harness), None);
}

#[test]
fn what_is_typed_in_a_new_note_reaches_its_file() {
    let folder = Folder::new("new");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Groceries");
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::S);
    let path = open_path(&harness).unwrap();
    assert_eq!(path.file_name().unwrap(), "Groceries.md");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "Groceries");
}

#[test]
fn a_checklist_goes_on_with_enter_and_the_keys_take_its_box_away() {
    let folder = Folder::new("checklist");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "- [ ] milk");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "bread");
    assert_eq!(harness.state().notes.text, "- [ ] milk\n- [ ] bread");
    let shift = ui::Modifiers::COMMAND | ui::Modifiers::SHIFT;
    press(&mut harness, shift, ui::Key::L);
    assert_eq!(harness.state().notes.text, "- [ ] milk\nbread");
}

#[test]
fn leaving_a_note_saves_it_and_opening_another_shows_it() {
    let folder = Folder::new("switch");
    folder.write("First.md", "First\nthe first one");
    folder.write("Second.md", "Second\nthe second one");
    let mut harness = window(&folder);
    let newest = open_path(&harness).unwrap();
    let other = if newest.ends_with("First.md") {
        "Second"
    } else {
        "First"
    };
    click(&mut harness, other);
    assert!(open_path(&harness)
        .unwrap()
        .ends_with(format!("{other}.md")));
    harness.state_mut().notes.text.push_str(" and more");
    harness.state_mut().notes.edited();
    click(&mut harness, newest.file_stem().unwrap().to_str().unwrap());
    assert!(folder.read(&format!("{other}.md")).ends_with(" and more"));
}

#[test]
fn a_new_note_left_blank_leaves_no_file() {
    let folder = Folder::new("blank");
    folder.write("Kept.md", "Kept");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    let blank = open_path(&harness).unwrap();
    click(&mut harness, "Kept");
    assert!(!blank.exists());
    assert_eq!(folder.read("Kept.md"), "Kept");
}

#[test]
fn search_and_folders_narrow_the_list_and_pinned_notes_lead() {
    let folder = Folder::new("search");
    folder.write("Alpha.md", "Alpha\nabout ships");
    folder.write("Work/Beta.md", "Beta\nabout budgets");
    let mut harness = window(&folder);
    assert_eq!(harness.state().notes.rows.len(), 2);

    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::F);
    type_text(&mut harness, "budget");
    let titles = |h: &Harness<'static, State>| -> Vec<String> {
        h.state()
            .notes
            .rows
            .iter()
            .map(|r| r.title.clone())
            .collect()
    };
    assert_eq!(titles(&harness), ["Beta"]);

    harness.state_mut().notes.query.clear();
    harness.state_mut().notes.refresh_rows();
    settle(&mut harness);
    click(&mut harness, "Work");
    assert_eq!(harness.state().notes.shelf, Shelf::Folder("Work".into()));
    assert_eq!(titles(&harness), ["Beta"]);

    click(&mut harness, tr("All notes"));
    let last = harness.state().notes.rows[1].title.clone();
    click(&mut harness, &last);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::D);
    assert_eq!(titles(&harness)[0], last);
    assert!(harness.state().notes.rows[0].pinned);
}

#[test]
fn moving_to_a_folder_keeps_the_pin() {
    let folder = Folder::new("move");
    folder.write("Note.md", "Note\nbody");
    std::fs::create_dir(folder.0.join("Archive")).unwrap();
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::D);
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state.notes.move_to(shell, &folder.0.join("Archive"));
    until(&mut harness, |s| {
        s.notes
            .rows
            .first()
            .is_some_and(|r| r.path.ends_with("Archive/Note.md") && r.pinned)
    });
    assert_eq!(folder.read("Archive/Note.md"), "Note\nbody");
}

#[test]
fn a_change_from_outside_is_read_again_and_a_clash_keeps_both() {
    let folder = Folder::new("clash");
    folder.write("Shared.md", "Shared\nfirst");
    let mut harness = window(&folder);

    folder.write("Shared.md", "Shared\nfrom outside");
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state.notes.reply(Reply::Changed, shell);
    until(&mut harness, |s| s.notes.text == "Shared\nfrom outside");

    harness.state_mut().notes.text = "Shared\nmine".into();
    folder.write("Shared.md", "Shared\ntheirs again");
    harness.state_mut().notes.flush();
    assert_eq!(folder.read("Shared.md"), "Shared\ntheirs again");
    assert!(harness.state().notes.dialogs.is_open());
    let copy = open_path(&harness).unwrap();
    assert!(copy.starts_with(&folder.0) && copy != Path::new(&folder.0).join("Shared.md"));
    assert_eq!(std::fs::read_to_string(copy).unwrap(), "Shared\nmine");
}

#[test]
fn closing_the_window_writes_what_is_pending() {
    let folder = Folder::new("close");
    folder.write("Last.md", "Last");
    let mut harness = window(&folder);
    harness.state_mut().notes.text.push_str("\nwords");
    harness.state_mut().notes.edited();
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    assert!(state.notes.close(shell));
    assert_eq!(folder.read("Last.md"), "Last\nwords");
}

#[test]
fn a_link_is_completed_from_the_names_of_the_other_notes() {
    let folder = Folder::new("complete");
    folder.write("Lisbon.md", "Lisbon\ntrip");
    folder.write("Libraries.md", "Libraries\nlist");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Plan [[Lis");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, " soon");
    assert_eq!(harness.state().notes.text, "Plan [[Lisbon]] soon");
}

#[test]
fn a_slash_at_the_start_of_a_line_puts_a_block_there() {
    let folder = Folder::new("slash");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Plan");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    // Found by its name in either language.
    type_text(&mut harness, "/checkl");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "milk");
    assert_eq!(harness.state().notes.text, "Plan\n- [ ] milk");
    // In the middle of a line it is only a slash.
    type_text(&mut harness, " and/or");
    assert_eq!(harness.state().notes.text, "Plan\n- [ ] milk and/or");
}

#[test]
fn nothing_is_offered_inside_a_code_block() {
    let folder = Folder::new("code");
    folder.write("Lisbon.md", "Lisbon\ntrip");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Plan");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "/code");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "[[Lis");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "x");
    assert_eq!(harness.state().notes.text, "Plan\n```\n[[Lis\nx\n```");
}

#[test]
fn a_clicked_link_opens_its_note_and_back_returns() {
    let folder = Folder::new("follow");
    folder.write("Start.md", "Start\n[[Ahead]]");
    let mut harness = window(&folder);
    let field = harness.get_by_label(tr("Note")).rect();
    // The second line: under the title, at its first letters.
    let at = ui::pos2(field.left() + 12.0, field.top() + 39.0 + 11.0);
    harness.hover_at(at);
    settle(&mut harness);
    harness.drag_at(at);
    harness.drop_at(at);
    settle(&mut harness);
    // It was not there yet, so it was made.
    assert!(open_path(&harness).unwrap().ends_with("Ahead.md"));
    assert_eq!(folder.read("Ahead.md"), "Ahead");
    until(&mut harness, |s| {
        s.notes.backlinks.iter().any(|(_, title)| title == "Start")
    });
    press(&mut harness, ui::Modifiers::ALT, ui::Key::ArrowLeft);
    assert!(open_path(&harness).unwrap().ends_with("Start.md"));
}

#[test]
fn links_follow_a_note_that_is_renamed() {
    let folder = Folder::new("rename");
    folder.write("Old.md", "Old");
    folder.write("Index.md", "Index\nsee [[Old]] and [[old|that one]]");
    let mut harness = window(&folder);
    click(&mut harness, "Old");
    harness.state_mut().notes.text = "New name".into();
    harness.state_mut().notes.edited();
    click(&mut harness, "Index");
    assert_eq!(
        folder.read("Index.md"),
        "Index\nsee [[New name]] and [[New name|that one]]"
    );
    assert_eq!(folder.read("New name.md"), "New name");
}

#[test]
fn a_table_is_inserted_filled_with_tab_and_left_with_enter() {
    let folder = Folder::new("table");
    folder.write("Shop.md", "Shop");
    let mut harness = window(&folder);
    click(&mut harness, tr("Menu"));
    click(&mut harness, tr("Insert a table"));
    for (words, then) in [
        ("Item", ui::Key::Tab),
        ("Qty", ui::Key::Tab),
        ("Bread", ui::Key::Tab),
        ("2", ui::Key::Enter),
    ] {
        type_text(&mut harness, words);
        press(&mut harness, ui::Modifiers::NONE, then);
    }
    // Enter on the empty row ends the table.
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    type_text(&mut harness, "done");
    assert_eq!(
        harness.state().notes.text,
        "Shop\n| Item  | Qty |\n| ----- | --- |\n| Bread | 2   |\ndone\n"
    );
}

#[test]
fn a_clicked_cell_takes_the_cursor_to_its_words() {
    let folder = Folder::new("cell");
    folder.write(
        "Trip.md",
        "Trip\n| Place | Days |\n| --- | --- |\n| Porto | 2 |",
    );
    let mut harness = window(&folder);
    let field = harness.get_by_label(tr("Note")).rect();
    // The header cell of the first column, under the title.
    let at = ui::pos2(field.left() + 14.0, field.top() + 39.0 + 12.0);
    harness.hover_at(at);
    settle(&mut harness);
    harness.drag_at(at);
    harness.drop_at(at);
    settle(&mut harness);
    type_text(&mut harness, "s");
    let text = &harness.state().notes.text;
    assert!(text.contains("| Places | Days |"), "{text:?}");
}

/// The drawing the open note shows, as its file has it.
fn drawing(harness: &Harness<'static, State>, folder: &Folder) -> Drawing {
    let text = &harness.state().notes.text;
    let address = text
        .lines()
        .find_map(notas_core::attach::picture)
        .expect("the note shows it");
    Drawing::read(&folder.0.join(address)).expect("the file holds it")
}

fn drag(harness: &mut Harness<'static, State>, from: ui::Pos2, to: ui::Pos2) {
    harness.hover_at(from);
    harness.step();
    harness.drag_at(from);
    harness.step();
    harness.hover_at(from.lerp(to, 0.5));
    harness.step();
    harness.hover_at(to);
    harness.step();
    harness.drop_at(to);
    settle(harness);
}

#[test]
fn a_drawing_is_added_drawn_on_rubbed_out_and_kept() {
    let folder = Folder::new("draw");
    folder.write("Sketch.md", "Sketch");
    let mut harness = window(&folder);
    click(&mut harness, tr("Menu"));
    click(&mut harness, tr("Add a drawing"));
    let canvas = harness.get_by_label(tr("Drawing")).rect();
    let at = |x: f32, y: f32| canvas.min + ui::vec2(x, y);
    drag(&mut harness, at(30.0, 40.0), at(200.0, 40.0));
    drag(&mut harness, at(30.0, 90.0), at(200.0, 90.0));
    assert_eq!(drawing(&harness, &folder).strokes.len(), 2);
    // Ctrl+Z takes the last stroke back.
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::Z);
    assert_eq!(drawing(&harness, &folder).strokes.len(), 1);
    click(&mut harness, tr("Eraser"));
    drag(&mut harness, at(100.0, 20.0), at(100.0, 60.0));
    assert!(drawing(&harness, &folder).strokes.is_empty());
    click(&mut harness, tr("Undo stroke"));
    assert_eq!(drawing(&harness, &folder).strokes.len(), 1);
    click(&mut harness, tr("Done"));
    assert!(harness.query_by_label(tr("Eraser")).is_none());
    // A click on it goes back to drawing.
    click(&mut harness, tr("Draw on it"));
    click(&mut harness, tr("Highlighter"));
    let canvas = harness.get_by_label(tr("Drawing")).rect();
    drag(
        &mut harness,
        canvas.min + ui::vec2(40.0, 100.0),
        canvas.min + ui::vec2(150.0, 210.0),
    );
    let kept = drawing(&harness, &folder);
    assert_eq!(kept.strokes.last().unwrap().pen, Pen::Marker);
    // Near the bottom there is more room.
    assert!(kept.height > 240.0, "{}", kept.height);
}

/// Where the pictures of a note are kept, in the language the tests run in.
fn attachments(folder: &Folder) -> PathBuf {
    let spanish = folder.0.join("adjuntos");
    if spanish.is_dir() {
        spanish
    } else {
        folder.0.join("attachments")
    }
}

#[test]
fn a_pasted_picture_is_kept_beside_the_note_and_shown() {
    let folder = Folder::new("paste");
    let mut harness = window(&folder);
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::N);
    type_text(&mut harness, "Map\n");
    let image = ui::ColorImage::filled([20, 10], ui::Color32::RED);
    harness.event(ui::Event::PasteImage(std::sync::Arc::new(image)));
    until(&mut harness, |s| s.notes.text.contains("![]("));
    type_text(&mut harness, "after");
    let text = harness.state().notes.text.clone();
    assert!(
        text.starts_with("Map\n![](") && text.ends_with(".png)\nafter"),
        "{text:?}"
    );
    let kept: Vec<_> = std::fs::read_dir(attachments(&folder))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(kept.len(), 1);
    assert_eq!(image::open(kept[0].path()).unwrap().width(), 20);
    // The pictures' folder is not a notebook.
    until(&mut harness, |s| s.notes.folders.is_empty());
}

#[test]
fn a_picture_added_from_a_file_moves_with_its_note() {
    let folder = Folder::new("drop");
    folder.write("Trip.md", "Trip\n");
    std::fs::create_dir(folder.0.join("Archive")).unwrap();
    let outside = Folder::new("drop-source");
    let picture = outside.0.join("Old town.png");
    image::RgbaImage::new(8, 8).save(&picture).unwrap();
    let mut harness = window(&folder);
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state.notes.add_pictures(shell, &[picture]);
    settle(&mut harness);
    assert!(attachments(&folder).join("Old-town.png").is_file());
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state.notes.move_to(shell, &folder.0.join("Archive"));
    settle(&mut harness);
    let moved = folder.read("Archive/Trip.md");
    let address = notas_core::attach::picture(moved.lines().nth(1).unwrap()).unwrap();
    assert!(folder.0.join("Archive").join(address).is_file());
}
