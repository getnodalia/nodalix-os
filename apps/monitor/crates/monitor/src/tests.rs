//! The window driven as a person would, without a display.

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use monitor_core::mem::Memory;
use monitor_core::procs::Process;
use nodalix_nui::{ui, Screen, Shell};

use crate::app::{Monitor, Page};
use crate::i18n::tr;
use crate::processes::Table;
use crate::sampler::Snapshot;

struct State {
    monitor: Monitor,
    shell: Option<Shell>,
}

fn process(pid: u32, name: &str, rss: u64) -> (Process, f64) {
    (
        Process {
            pid,
            name: name.to_string(),
            state: 'S',
            uid: 1000,
            cpu_ticks: 0,
            start_time: 1,
            rss,
            threads: 3,
            cmdline: format!("/usr/bin/{name}"),
        },
        1.5,
    )
}

fn sample() -> Snapshot {
    Snapshot {
        cpu_total: 0.25,
        cores: vec![(0, 0.5), (1, 0.0)],
        memory: Memory {
            total: 8 << 30,
            available: 6 << 30,
            swap_total: 0,
            swap_free: 0,
        },
        net: (2048.0, 0.0),
        disk: (0.0, 0.0),
        processes: vec![process(10, "editor", 100), process(20, "browser", 900)],
    }
}

fn window() -> Harness<'static, State> {
    let mut monitor = Monitor::with(
        Table::new([(1000, "ana".to_string())].into()),
        "Test CPU".into(),
    );
    monitor.take(&sample());
    monitor.take(&sample());
    let state = State {
        monitor,
        shell: None,
    };
    let mut harness = Harness::builder().with_size([960.0, 720.0]).build_ui_state(
        |ui, state: &mut State| {
            let shell = state
                .shell
                .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
            state.monitor.ui(ui, shell);
        },
        state,
    );
    harness.run_steps(4);
    harness
}

#[test]
fn it_opens_on_the_resources() {
    let harness = window();
    assert_eq!(harness.state().monitor.page, Page::Resources);
    harness.get_by_label(&format!("{}: 25 %", tr("CPU")));
    assert!(harness.query_by_label(tr("End process")).is_none());
}

#[test]
fn a_process_is_chosen_searched_for_and_copied() {
    let mut harness = window();
    harness.get_by_label(tr("Processes")).click();
    harness.run_steps(3);
    assert_eq!(harness.state().monitor.page, Page::Processes);
    // Nothing can be acted on until a reading of this visit has arrived.
    assert!(!harness.state().monitor.can_act());
    harness.state_mut().monitor.take(&sample());
    harness.run_steps(2);
    harness.get_by_label_contains("browser, ana").click();
    harness.run_steps(2);
    assert!(harness.state().monitor.can_act());
    harness.key_press_modifiers(ui::Modifiers::COMMAND, ui::Key::F);
    harness.run_steps(3);
    harness.event(ui::Event::Text("edit".into()));
    harness.run_steps(3);
    assert!(harness.query_by_label_contains("browser, ana").is_none());
    harness.get_by_label_contains("editor, ana");
    harness.key_press(ui::Key::Escape);
    harness.run_steps(3);
    assert!(!harness.state().monitor.search_open);
    harness.get_by_label_contains("browser, ana");
}

#[test]
fn the_menu_of_a_process_opens_on_a_right_click() {
    let mut harness = window();
    harness.state_mut().monitor.go(Page::Processes);
    harness.state_mut().monitor.take(&sample());
    harness.run_steps(2);
    harness
        .get_by_label_contains("editor, ana")
        .click_secondary();
    harness.run_steps(3);
    harness.get_by_label(tr("Copy command"));
    assert_eq!(
        harness.state().monitor.table.selected().map(|r| r.pid),
        Some(10)
    );
}

#[test]
fn the_menu_lists_the_keyboard_shortcuts() {
    let mut harness = window();
    harness.get_by_label(tr("More actions")).click();
    harness.run_steps(3);
    harness.get_by_label(tr("Keyboard shortcuts")).click();
    harness.run_steps(3);
    harness.get_by_label_contains(tr("Close search or selection"));
}

#[test]
fn without_swap_there_is_no_graph_of_it() {
    let harness = window();
    harness.get_by_label(tr("This system has no swap"));
    assert!(harness
        .query_by_label(&format!("{}: —", tr("Swap")))
        .is_none());
}
