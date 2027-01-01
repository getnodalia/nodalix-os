// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
use egui::{Event, Modifiers, PointerButton, RawInput};
use nodalia_theme::{Accent, Mode};

fn key(key: Key, modifiers: Modifiers) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers,
    }
}

fn ctrl(key_code: Key) -> Event {
    key(key_code, Modifiers::CTRL | Modifiers::COMMAND)
}

fn file(name: &str) -> File {
    File {
        path: PathBuf::from("/datos").join(name),
        key: apps::plain(name),
    }
}

#[derive(Default)]
struct Screen {
    ctx: egui::Context,
    view: Spotlight,
    grid: Grid,
    list: Vec<Entry>,
}

impl Screen {
    fn frame(&mut self, events: Vec<Event>) -> Outcome {
        let mut action = Outcome::Stay;
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, vec2(320., 240.))),
            events,
            ..Default::default()
        };
        let palette = Mode::Light.palette_with(Accent::Nodalix);
        let mut output = self.ctx.run_ui(input, |ui| {
            action = self
                .view
                .show(ui, &palette, &mut self.grid, &self.list, &mut |_, _| None);
        });
        output.textures_delta.clear();
        let (card, screen) = self.view.card.unwrap();
        assert!(screen.contains_rect(card), "{card:?} in {screen:?}");
        action
    }

    fn click(&mut self, offset: egui::Vec2) {
        let pos = self.view.card.unwrap().0.min + offset;
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            assert_eq!(
                self.frame(vec![Event::PointerButton {
                    pos,
                    pressed,
                    button: PointerButton::Primary,
                    modifiers: Modifiers::NONE,
                }]),
                Outcome::Stay
            );
        }
    }
}

#[test]
fn filters_keep_text_but_reset_the_page_and_never_submit_a_local_query() {
    let mut s = Screen::default();
    s.grid.web = true;
    s.list = (0..10)
        .map(|i| {
            apps::parse(
                &format!("[Desktop Entry]\nType=Application\nName=Ángulo {i}\nExec=angulo"),
                "es",
            )
            .unwrap()
        })
        .collect();
    s.frame(vec![ctrl(Key::Num2)]);
    s.frame(vec![Event::Text("angulo".into())]);
    assert_eq!(s.view.hits, (0..10).map(Hit::App).collect::<Vec<_>>());
    assert!(s.view.scanning.is_none() && s.view.files.is_none());
    s.frame(vec![key(Key::PageDown, Modifiers::NONE)]);
    assert!(s.view.first > 0);
    assert_eq!(s.frame(vec![ctrl(Key::Enter)]), Outcome::Stay);
    s.view.files = Some(
        (0..120)
            .map(|i| file(&format!("Ángulo {i:03}.pdf")))
            .collect(),
    );
    s.frame(vec![ctrl(Key::Num3)]);
    assert_eq!(s.grid.query, "angulo");
    assert_eq!((s.view.first, s.view.selected), (0, 0));
    assert_eq!(s.view.hits, (0..80).map(Hit::File).collect::<Vec<_>>());
    assert_eq!(s.frame(vec![ctrl(Key::Enter)]), Outcome::Stay);
    s.frame(vec![key(Key::PageDown, Modifiers::NONE)]);
    let i = s.view.selected;
    assert!(i > 0);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Open(PathBuf::from(format!("/datos/Ángulo {i:03}.pdf")))
    );
    s.frame(vec![ctrl(Key::Num1)]);
    assert_eq!(s.view.hits.len(), 8);
    assert_eq!(s.view.hits[6..], [Hit::Web, Hit::Ask]);
    assert_eq!(
        s.frame(vec![ctrl(Key::Enter)]),
        Outcome::Search("angulo".into())
    );
}

#[test]
fn pointer_filter_preserves_editing_and_local_questions_are_literal() {
    let mut s = Screen::default();
    s.view.files = Some(vec![file("? Dónde.pdf")]);
    s.grid.web = true;
    s.frame(vec![]);
    s.frame(vec![Event::Text("consulta".into())]);
    s.click(vec2(238., 72.));
    assert_eq!(s.view.scope, Scope::Files);
    s.frame(vec![ctrl(Key::A), Event::Text("? donde".into())]);
    assert_eq!(s.grid.query, "? donde");
    assert_eq!(s.view.hits, [Hit::File(0)]);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Open(PathBuf::from("/datos/? Dónde.pdf"))
    );
    s.frame(vec![ctrl(Key::Z)]);
    assert_eq!(s.grid.query, "consulta");
    s.frame(vec![ctrl(Key::Y)]);
    assert_eq!(s.grid.query, "? donde");
    s.click(vec2(145., 72.));
    assert_eq!(s.view.scope, Scope::Apps);
    assert!(s.view.hits.is_empty());
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Stay
    );
    assert!(s.view.waiting.is_none());
}

#[test]
fn scan_finishing_with_enter_cannot_open_an_unseen_file() {
    let mut s = Screen::default();
    let (tx, rx) = mpsc::channel();
    s.view.scanning = Some(rx);
    s.grid.query = "ala".into();
    s.frame(vec![]);
    assert_eq!(s.view.hits, [Hit::Ask]);
    tx.send(vec![file("Ala.pdf")]).unwrap();
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Stay
    );
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Open(PathBuf::from("/datos/Ala.pdf"))
    );
    assert!(s.view.waiting.is_none());
}

#[test]
fn late_scan_is_cached_in_apps_and_local_send_has_no_scope_switcher() {
    let mut s = Screen::default();
    let (tx, rx) = mpsc::channel();
    s.view.scanning = Some(rx);
    s.frame(vec![ctrl(Key::Num2)]);
    tx.send(vec![file("Ala.pdf")]).unwrap();
    s.frame(vec![]);
    assert!(s.view.hits.is_empty());
    s.frame(vec![ctrl(Key::Num3)]);
    assert_eq!(s.view.hits, [Hit::File(0)]);
    assert!(s.view.scanning.is_none());

    let mut s = Screen {
        view: Spotlight::new(true),
        ..Screen::default()
    };
    s.view.files = Some(vec![file("Ala.pdf")]);
    s.grid.web = true;
    s.frame(vec![ctrl(Key::Num2)]);
    assert!(s.view.filters.is_none());
    assert_eq!(s.view.hits, [Hit::File(0)]);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Send(PathBuf::from("/datos/Ala.pdf"))
    );
}

#[test]
fn the_opening_key_is_delivered_once_and_clear_preserves_the_scope() {
    let mut s = Screen::default();
    s.view.files = Some(vec![file("Avión.pdf"), file("Perfil.pdf")]);
    s.frame(vec![ctrl(Key::Num3), Event::Text("avión".into())]);
    assert_eq!(s.grid.query, "avión");
    assert_eq!(s.view.hits, [Hit::File(0)]);
    s.frame(vec![]);
    s.click(vec2(264., 32.));
    assert!(s.grid.query.is_empty());
    assert_eq!(s.view.scope, Scope::Files);
    assert_eq!(s.view.hits, [Hit::File(0), Hit::File(1)]);
    s.frame(vec![ctrl(Key::Z)]);
    assert_eq!(s.grid.query, "avión");
    s.frame(vec![ctrl(Key::A), Event::Paste("ñ".repeat(1200))]);
    assert_eq!(s.grid.query, "ñ".repeat(1024));
}

#[test]
fn a_scope_switch_cannot_turn_enter_into_a_web_search_or_question() {
    let mut s = Screen::default();
    s.grid.web = true;
    s.view.files = Some(Vec::new());
    s.frame(vec![ctrl(Key::Num3), Event::Text("local".into())]);
    assert_eq!(
        s.frame(vec![ctrl(Key::Num1), ctrl(Key::Enter)]),
        Outcome::Stay
    );
    s.frame(vec![
        ctrl(Key::Num2),
        ctrl(Key::A),
        Event::Text("? texto".into()),
    ]);
    assert_eq!(
        s.frame(vec![ctrl(Key::Num1), key(Key::Enter, Modifiers::NONE)]),
        Outcome::Stay
    );
    assert!(s.view.waiting.is_none());
}

#[test]
fn reveal_preserves_the_path_and_is_never_an_open_or_a_send() {
    let reveal = || key(Key::Enter, Modifiers::SHIFT);
    let mut s = Screen::default();
    s.view.files = Some(vec![file("Ala 01.pdf"), file("Ángulo final.pdf")]);
    assert_eq!(s.frame(vec![ctrl(Key::Num3), reveal()]), Outcome::Stay);
    s.frame(vec![key(Key::ArrowDown, Modifiers::NONE)]);
    let path = PathBuf::from("/datos/Ángulo final.pdf");
    assert_eq!(s.frame(vec![reveal()]), Outcome::Reveal(path.clone()));
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Open(path)
    );
    assert_eq!(
        s.frame(vec![Event::Text("ala".into()), reveal()]),
        Outcome::Stay
    );
    s.view.open_failed();
    assert_eq!(s.frame(vec![]), Outcome::Stay);
    assert!(s.view.unavailable);
    assert_eq!(s.frame(vec![Event::Text("x".into())]), Outcome::Stay);
    assert!(!s.view.unavailable);
    let mut picker = Screen {
        view: Spotlight::new(true),
        ..Screen::default()
    };
    picker.view.files = Some(vec![file("Perfil.svg")]);
    picker.frame(vec![]);
    assert_eq!(picker.frame(vec![reveal()]), Outcome::Stay);
    assert_eq!(
        picker.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Send(PathBuf::from("/datos/Perfil.svg"))
    );
}

#[test]
fn secondary_click_reveals_only_the_file_pressed() {
    for edit in [false, true] {
        let mut s = Screen::default();
        s.view.files = Some(vec![file("Ala 01.pdf"), file("Perfil.pdf")]);
        s.frame(vec![ctrl(Key::Num3)]);
        let pos = s.view.card.unwrap().0.min + vec2(92., 128.);
        let button = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Secondary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        s.frame(vec![Event::PointerMoved(pos)]);
        assert_eq!(s.frame(vec![button(true)]), Outcome::Stay);
        if edit {
            s.frame(vec![Event::Text("perfil".into())]);
        }
        let expected = if edit {
            Outcome::Stay
        } else {
            Outcome::Reveal(PathBuf::from("/datos/Ala 01.pdf"))
        };
        assert_eq!(s.frame(vec![button(false)]), expected);
    }
}

#[test]
fn file_search_and_send_respect_hidden_names_and_unreadable_lists() {
    let root = env::temp_dir().join(format!("nodalix-find-hidden-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    for dir in ["Público", "Privado", "Con enlace", "Mal formado", "Grande"] {
        let dir = root.join(dir);
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join("Prueba.txt"), b"").unwrap();
    }
    fs::write(root.join(".hidden"), "  Privado\r\n\n").unwrap();
    fs::write(root.join("Público/secreto.pdf"), b"").unwrap();
    fs::write(root.join("Público/.hidden"), "secreto.pdf\n").unwrap();
    std::os::unix::fs::symlink(root.join(".hidden"), root.join("Con enlace/.hidden")).unwrap();
    fs::write(root.join("Mal formado/.hidden"), [0xff]).unwrap();
    fs::File::create(root.join("Grande/.hidden"))
        .unwrap()
        .set_len(1024 * 1024 + 1)
        .unwrap();
    let files = index(&root);
    let mut limit = 3;
    assert!(hidden_names(&root, &mut limit).is_none());
    assert_eq!(limit, 3);
    assert!(hidden_names(&root.join("Mal formado"), &mut limit).is_none());
    assert_eq!(limit, 2);
    fs::remove_dir_all(&root).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].path, root.join("Público/Prueba.txt"));
}

fn windows(s: &mut Screen, revision: u64, rows: &[(u64, &str, bool)]) {
    let list: Vec<_> = rows
        .iter()
        .map(|(token, title, minimized)| {
            (
                *token,
                nodalix_shell::windows::Window {
                    title: (*title).into(),
                    app_id: "os.nodalix.Torno".into(),
                    ..Default::default()
                },
                *minimized,
            )
        })
        .collect();
    s.view.windows.update(
        revision,
        true,
        list.iter().map(|(t, w, m)| (*t, w, *m)),
        &s.list,
    );
}

#[test]
fn windows_are_local_and_searchable_by_title_and_program_on_small_screens() {
    let mut s = Screen::default();
    s.grid.web = true;
    s.frame(vec![ctrl(Key::Num4)]);
    assert_eq!(s.view.scope, Scope::All);
    windows(
        &mut s,
        1,
        &[
            (7, "Álabe", true),
            (9, "Estátor", false),
            (10, "? pregunta", false),
        ],
    );
    s.frame(vec![ctrl(Key::Num4)]);
    assert_eq!(s.view.scope, Scope::Windows);
    assert_eq!(
        s.view.hits,
        [Hit::Window(9), Hit::Window(10), Hit::Window(7)]
    );
    s.frame(vec![Event::Text("torno alabe".into())]);
    assert_eq!(s.view.hits, [Hit::Window(7)]);
    assert!(s.view.scanning.is_none() && s.view.files.is_none());
    assert_eq!(s.frame(vec![ctrl(Key::Enter)]), Outcome::Stay);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Activate(7)
    );
    s.grid.query = "?".into();
    s.frame(vec![]);
    assert_eq!(s.view.hits, [Hit::Window(10)]);
    s.view.windows.update(2, false, std::iter::empty(), &s.list);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Stay
    );
    assert_eq!(s.view.scope, Scope::Windows);
    assert!(s.view.hits.is_empty() && s.view.waiting.is_none());
}

#[test]
fn live_results_keep_identity_across_reorder_and_do_not_retarget_after_close() {
    let mut s = Screen::default();
    windows(&mut s, 1, &[(1, "Uno", false), (2, "Dos", false)]);
    s.frame(vec![ctrl(Key::Num4)]);
    s.frame(vec![key(Key::ArrowDown, Modifiers::NONE)]);
    windows(&mut s, 2, &[(1, "Uno", true), (2, "Dos cambiado", false)]);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Activate(2)
    );
    assert_eq!(s.view.selected, 0);
    // A replacement may have the very same title and application.
    windows(&mut s, 3, &[(3, "Dos cambiado", false)]);
    for _ in 0..2 {
        assert_eq!(
            s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
            Outcome::Stay
        );
    }
    s.frame(vec![key(Key::ArrowDown, Modifiers::NONE)]);
    assert_eq!(
        s.frame(vec![key(Key::Enter, Modifiers::NONE)]),
        Outcome::Activate(3)
    );
}

#[test]
fn closing_the_last_window_never_opens_a_file_or_submits_the_query() {
    let mut s = Screen::default();
    s.grid.web = true;
    s.view.files = Some(vec![file("Proyecto.md")]);
    windows(&mut s, 1, &[(1, "Proyecto", false)]);
    s.frame(vec![Event::Text("proyecto".into())]);
    assert_eq!(
        s.view.hits,
        [Hit::Window(1), Hit::File(0), Hit::Web, Hit::Ask]
    );
    windows(&mut s, 2, &[]);
    for modifiers in [Modifiers::NONE, Modifiers::NONE, Modifiers::SHIFT] {
        assert_eq!(s.frame(vec![key(Key::Enter, modifiers)]), Outcome::Stay);
    }
    assert!(s.view.waiting.is_none());
    s.frame(vec![ctrl(Key::Num3)]);
    assert_eq!(s.view.hits, [Hit::File(0)]);
    assert!(!s.view.lost_window);
}

#[test]
fn window_filter_pointer_and_click_follow_the_same_lifetime_only() {
    let mut s = Screen::default();
    windows(&mut s, 1, &[(4, "Boceto", false)]);
    s.frame(vec![]);
    s.click(vec2(247., 73.));
    assert_eq!(s.view.scope, Scope::Windows);
    let pos = s.view.card.unwrap().0.min + vec2(98., 130.);
    let press = |pressed| Event::PointerButton {
        pos,
        pressed,
        button: PointerButton::Primary,
        modifiers: Modifiers::NONE,
    };
    s.frame(vec![Event::PointerMoved(pos)]);
    s.frame(vec![press(true)]);
    windows(&mut s, 2, &[(9, "Boceto", false)]);
    assert_eq!(s.frame(vec![press(false)]), Outcome::Stay);
    s.frame(vec![press(true)]);
    assert_eq!(s.frame(vec![press(false)]), Outcome::Activate(9));
}
