//! The window driven as a person would, without a display.

use std::cell::RefCell;
use std::rc::Rc;

use capturas_core::Mode;
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::{ui, Screen, Shell};

use crate::app::Shot;
use crate::i18n::tr;

struct State {
    shot: Shot,
    shell: Option<Shell>,
    open: Vec<String>,
}

type Taken = Rc<RefCell<Vec<Mode>>>;

fn window() -> (Harness<'static, State>, Taken) {
    let taken = Taken::default();
    let modes = taken.clone();
    let state = State {
        shot: Shot::with(Box::new(move |mode| modes.borrow_mut().push(mode))),
        shell: None,
        open: Vec::new(),
    };
    let mut harness = Harness::builder().with_size([560.0, 600.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            if !state.open.is_empty() {
                state.shot.open(&std::mem::take(&mut state.open), shell);
            }
            state.shot.ui(ui, shell);
        },
        state,
    );
    settle(&mut harness);
    (harness, taken)
}

fn settle(harness: &mut Harness<'static, State>) {
    for _ in 0..4 {
        harness.step();
    }
}

fn click(harness: &mut Harness<'static, State>, label: &str) {
    harness.get_by_label(label).click();
    settle(harness);
}

fn shows(harness: &Harness<'static, State>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn open(harness: &mut Harness<'static, State>, argument: String) {
    harness.state_mut().open = vec![argument];
    settle(harness);
}

#[test]
fn the_buttons_take_at_once_or_after_the_wait() {
    let (mut harness, taken) = window();
    click(&mut harness, tr("Entire screen"));
    assert_eq!(*taken.borrow(), [Mode::Screen]);

    click(&mut harness, tr("3 seconds"));
    click(&mut harness, tr("Area or window…"));
    assert_eq!(taken.borrow().len(), 1, "it counts first");
    let step = harness.ctx.input(|i| i.predicted_dt).max(0.01);
    for _ in 0..(3.0 / step) as usize + 4 {
        harness.step();
    }
    assert_eq!(*taken.borrow(), [Mode::Screen, Mode::Interactive]);
}

#[test]
fn escape_stops_the_count() {
    let (mut harness, taken) = window();
    click(&mut harness, tr("10 seconds"));
    click(&mut harness, tr("Entire screen"));
    harness.key_press(ui::Key::Escape);
    settle(&mut harness);
    for _ in 0..100 {
        harness.step();
    }
    assert!(taken.borrow().is_empty());
}

#[test]
fn a_picture_is_shown_and_left() {
    let dir = std::env::temp_dir().join(format!("nodalix-shot-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("a folder");
    let path = dir.join("shot.png");
    image::RgbaImage::from_pixel(32, 20, image::Rgba([9, 9, 9, 255]))
        .save(&path)
        .expect("a picture");
    let (mut harness, _) = window();
    open(&mut harness, path.to_string_lossy().into_owned());
    assert_eq!(harness.state().shot.shown(), Some(path.as_path()));
    assert!(shows(&harness, "shot.png"));
    // Read on another thread.
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(5));
        harness.step();
        if harness.state().shot.read_done() {
            break;
        }
    }
    assert!(harness.state().shot.read_done(), "the picture was read");
    click(&mut harness, tr("Copy"));
    assert!(shows(&harness, tr("Copied")));
    click(&mut harness, tr("New screenshot"));
    assert!(harness.state().shot.shown().is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn what_went_wrong_is_said() {
    let (mut harness, _) = window();
    open(&mut harness, "/tmp/--failed=no portal".into());
    assert!(harness.state().shot.message.ends_with("no portal"));
    open(&mut harness, "/tmp/--failed=save".into());
    assert_eq!(
        harness.state().shot.message,
        tr("The screenshot could not be saved.")
    );
}
