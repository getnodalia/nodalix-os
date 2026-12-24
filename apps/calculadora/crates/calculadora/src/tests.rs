//! The window driven as a person would, without a display.

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::{ui, Screen, Shell};

use crate::app::{Calculator, Command};
use crate::i18n::tr;

struct State {
    calculator: Calculator,
    shell: Option<Shell>,
}

fn window() -> Harness<'static, State> {
    let state = State {
        calculator: Calculator::with(false),
        shell: None,
    };
    let mut harness = Harness::builder().with_size([380.0, 620.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            state.calculator.ui(ui, shell);
        },
        state,
    );
    settle(&mut harness);
    harness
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

fn press(harness: &mut Harness<'static, State>, modifiers: ui::Modifiers, key: ui::Key) {
    harness.key_press_modifiers(modifiers, key);
    settle(harness);
}

fn type_text(harness: &mut Harness<'static, State>, text: &str) {
    harness.event(ui::Event::Text(text.into()));
    settle(harness);
}

#[test]
fn the_keys_write_and_calculate() {
    let mut harness = window();
    for label in ["7", "×", "6"] {
        click(&mut harness, label);
    }
    assert_eq!(harness.state().calculator.answer().0, "42");
    click(&mut harness, tr("Calculate"));
    assert_eq!(harness.state().calculator.expression, "42");
    assert_eq!(harness.state().calculator.history[0].0, "7×6");
    click(&mut harness, tr("Delete"));
    assert_eq!(harness.state().calculator.expression, "4");
    click(&mut harness, tr("Clear"));
    assert_eq!(harness.state().calculator.expression, "");
}

#[test]
fn what_is_typed_is_calculated_with_enter_and_cleared_with_escape() {
    let mut harness = window();
    type_text(&mut harness, "2+3*4");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert_eq!(harness.state().calculator.expression, "14");
    // Typing goes on at the end.
    type_text(&mut harness, "/0");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    let answer = harness.state().calculator.answer();
    assert_eq!(answer, (tr("Cannot divide by zero").to_string(), true));
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Escape);
    assert_eq!(harness.state().calculator.expression, "");
}

#[test]
fn a_key_writes_where_the_cursor_is() {
    let mut harness = window();
    type_text(&mut harness, "19");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::ArrowLeft);
    click(&mut harness, "+");
    assert_eq!(harness.state().calculator.expression, "1+9");
    type_text(&mut harness, "0");
    assert_eq!(harness.state().calculator.expression, "1+09");
}

#[test]
fn the_history_brings_a_result_back_and_scientific_keys_show() {
    let mut harness = window();
    assert!(harness.query_by_label("sin").is_none());
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::S);
    click(&mut harness, "sin");
    type_text(&mut harness, "30)");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Enter);
    assert_eq!(harness.state().calculator.expression, "0.5");
    press(&mut harness, ui::Modifiers::NONE, ui::Key::Escape);
    harness.set_size(ui::vec2(620.0, 620.0));
    press(&mut harness, ui::Modifiers::COMMAND, ui::Key::H);
    click(&mut harness, "sin(30) = 0.5");
    assert_eq!(harness.state().calculator.expression, "0.5");
}

#[test]
fn units_are_converted_under_what_is_typed() {
    let mut harness = window();
    let state = harness.state_mut();
    let shell = state.shell.as_ref().expect("a shell").ctx.clone();
    state.calculator.run(&shell, Command::Convert);
    settle(&mut harness);
    type_text(&mut harness, "1");
    // Kilometres to miles, the pair it starts with.
    assert!(harness.state().calculator.answer().0.starts_with("0.6213"));
    click(&mut harness, tr("Swap units"));
    assert!(harness.state().calculator.answer().0.starts_with("1.6093"));
}

#[test]
fn enter_counts_what_was_typed_just_before_it() {
    let mut harness = window();
    harness.event(ui::Event::Text("(2+3)".into()));
    harness.key_press(ui::Key::Enter);
    settle(&mut harness);
    assert_eq!(harness.state().calculator.expression, "5");
    // The keyboard is still there.
    type_text(&mut harness, "0");
    assert_eq!(harness.state().calculator.expression, "50");
}
