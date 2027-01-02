//! The window driven as a person would, without a display, NXPM or a network.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicU32, Ordering};

use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use nodalix_nui::{ui, Screen, Shell};
use tienda_core::appstream::Component;
use tienda_core::catalog::Row;
use tienda_core::model::{Category, Info};
use tienda_core::permissions::Permission;
use tienda_core::webapps;

use crate::app::{Command, Flathub, Page, Store};
use crate::i18n::tr;
use crate::service::{Change, Event, Job, SYSTEM};

struct State {
    store: Store,
    shell: Option<Shell>,
}

type Sent = Rc<RefCell<Vec<Job>>>;

/// A data folder of its own for each test.
fn data() -> PathBuf {
    static COUNT: AtomicU32 = AtomicU32::new(0);
    let folder = std::env::temp_dir().join(format!(
        "nodalix-store-test-{}-{}",
        std::process::id(),
        COUNT.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = std::fs::remove_dir_all(&folder);
    folder
}

fn window() -> (Harness<'static, State>, Sent) {
    let sent = Sent::default();
    let jobs = sent.clone();
    let store = Store::with(Box::new(move |job| jobs.borrow_mut().push(job)), data());
    let state = State { store, shell: None };
    let mut harness = Harness::builder()
        .with_size([1120.0, 760.0])
        .build_ui_state(
            |ui, state: &mut State| {
                let shell = state
                    .shell
                    .get_or_insert_with(|| Shell::detached(ui.ctx().clone()));
                state.store.ui(ui, shell);
            },
            state,
        );
    settle(&mut harness);
    (harness, sent)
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

fn tell(harness: &mut Harness<'static, State>, event: Event) {
    let ctx = harness.ctx.clone();
    harness.state_mut().store.handle(&ctx, event);
    settle(harness);
}

fn run(harness: &mut Harness<'static, State>, command: Command) {
    let ctx = harness.ctx.clone();
    harness.state_mut().store.run(&ctx, command);
    settle(harness);
}

fn row(id: &str, name: &str, installed: bool) -> Row {
    Row {
        id: id.into(),
        name: name.into(),
        source: id.split(':').next().unwrap_or("").into(),
        summary: format!("About {name}."),
        installed,
        version: if installed {
            "1.0".into()
        } else {
            String::new()
        },
        ..Row::default()
    }
}

/// What NXPM answers on a computer with nothing of ours installed.
fn state() -> Event {
    Event::State {
        listed: vec![
            row("nodalia:brujula", "Brújula", false),
            row("nodalia:letra", "Letra", false),
            row("vendor:claude", "Claude", false),
        ],
        installed: Vec::new(),
    }
}

fn components() -> Vec<Component> {
    (0..300)
        .map(|n| Component {
            id: format!("org.example.App{n:03}"),
            name: format!("Example {n:03}"),
            summary: "An app.".into(),
            categories: vec![Category::Games],
            bundle: format!("app/org.example.App{n:03}/x86_64/stable"),
            info: Info::default(),
            ..Component::default()
        })
        .collect()
}

fn ready(harness: &mut Harness<'static, State>) {
    tell(harness, state());
    tell(harness, Event::Web(webapps::apps(&data())));
    tell(harness, Event::Updates(Vec::new()));
}

fn label(verb: &'static str, name: &str) -> String {
    format!("{} {name}", tr(verb))
}

fn changes(sent: &Sent) -> Vec<(String, Change)> {
    sent.borrow()
        .iter()
        .filter_map(|job| match job {
            Job::Change { id, change } => Some((id.clone(), change.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn the_suite_and_other_makers_are_installed_one_after_another() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    click(&mut harness, &label("Install", "Claude"));
    // Choosing Letra on the suite's shelf puts it up front.
    click(&mut harness, "Letra");
    click(&mut harness, &label("Install", "Letra"));
    assert_eq!(
        changes(&sent),
        [("vendor:claude".to_string(), Change::Install)],
        "the second waits its turn"
    );
    assert!(harness.state().store.queued("nodalia:letra"));
    tell(
        &mut harness,
        Event::Progress {
            id: "vendor:claude".into(),
            progress: 0.5,
            message: "Downloading".into(),
        },
    );
    assert!(shows(&harness, &format!("{} Claude", tr("Installing…"))));
    tell(
        &mut harness,
        Event::Finished {
            id: "vendor:claude".into(),
            error: None,
        },
    );
    assert_eq!(changes(&sent).len(), 2);
    assert_eq!(changes(&sent)[1].0, "nodalia:letra");
    assert!(shows(
        &harness,
        &tr("{name} is installed").replace("{name}", "Claude")
    ));
}

#[test]
fn an_app_with_nothing_published_yet_is_not_offered_to_install() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    tell(
        &mut harness,
        Event::State {
            listed: vec![
                Row {
                    unpublished: true,
                    ..row("nodalia:letra", "Letra", false)
                },
                row("nodalia:brujula", "Brújula", false),
            ],
            installed: Vec::new(),
        },
    );
    // The first of the suite that can be installed goes up front.
    assert!(shows(&harness, &format!("{}: Brújula", tr("Featured"))));
    click(&mut harness, "Letra");
    assert!(shows(&harness, &format!("{}: Letra", tr("Coming soon"))));
    assert!(!shows(&harness, &label("Install", "Letra")));
    assert_eq!(changes(&sent), []);
}

#[test]
fn a_failure_says_why() {
    let (mut harness, _) = window();
    ready(&mut harness);
    click(&mut harness, &label("Install", "Claude"));
    tell(
        &mut harness,
        Event::Finished {
            id: "vendor:claude".into(),
            error: Some("The signature does not match.".into()),
        },
    );
    assert!(shows(&harness, "The signature does not match."));
    assert!(harness.state().store.busy.is_empty());
}

#[test]
fn the_search_finds_and_the_page_of_an_app_opens() {
    let (mut harness, _) = window();
    ready(&mut harness);
    harness.state_mut().store.query = "letr".into();
    settle(&mut harness);
    assert!(!shows(&harness, "Claude"));
    click(&mut harness, "Letra");
    assert_eq!(
        harness.state().store.current_app().map(|a| a.id.as_str()),
        Some("nodalia:letra")
    );
    assert!(shows(&harness, &format!("Letra, {}", tr("Nodalia"))));
    click(&mut harness, tr("Back"));
    assert!(harness.state().store.detail.is_none());
}

#[test]
fn removing_is_asked_first() {
    let (mut harness, sent) = window();
    tell(
        &mut harness,
        Event::State {
            listed: vec![row("nodalia:letra", "Letra", true)],
            installed: Vec::new(),
        },
    );
    run(&mut harness, Command::Show("nodalia:letra".into()));
    click(&mut harness, &label("Remove", "Letra"));
    assert!(changes(&sent).is_empty());
    click(&mut harness, tr("Remove"));
    assert_eq!(
        changes(&sent),
        [("nodalia:letra".to_string(), Change::Remove)]
    );
}

#[test]
fn updates_of_apps_and_of_the_system_are_applied_from_one_page() {
    let (mut harness, sent) = window();
    tell(
        &mut harness,
        Event::State {
            listed: vec![
                row("nodalia:letra", "Letra", true),
                row("nodalia:celdas", "Celdas", true),
            ],
            installed: Vec::new(),
        },
    );
    tell(
        &mut harness,
        Event::Updates(vec![
            row("nodalia:letra", "Letra", true),
            row("nodalia:celdas", "Celdas", true),
            row("pacman:linux", "linux", true),
        ]),
    );
    assert_eq!(harness.state().store.update_count(), 3);
    run(&mut harness, Command::Page(Page::Updates));
    click(&mut harness, tr("Update all"));
    assert_eq!(changes(&sent).len(), 1);
    click(&mut harness, tr("Update system"));
    for id in ["nodalia:celdas", "nodalia:letra"] {
        tell(
            &mut harness,
            Event::Finished {
                id: id.into(),
                error: None,
            },
        );
    }
    assert_eq!(changes(&sent).len(), 2);
    assert_eq!(sent.borrow().last(), Some(&Job::UpgradeSystem));
    tell(
        &mut harness,
        Event::Finished {
            id: SYSTEM.into(),
            error: None,
        },
    );
    assert_eq!(harness.state().store.update_count(), 0);
    assert!(shows(&harness, tr("Everything is up to date")));
}

#[test]
fn a_check_that_failed_does_not_say_everything_is_up_to_date() {
    let (mut harness, _) = window();
    tell(&mut harness, state());
    run(&mut harness, Command::Page(Page::Updates));
    run(&mut harness, Command::CheckUpdates);
    tell(&mut harness, Event::CheckFailed);
    assert!(shows(&harness, tr("Couldn't look for updates.")));
    assert!(!shows(&harness, tr("Everything is up to date")));
}

#[test]
fn a_web_app_asks_for_brujula_first() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    run(&mut harness, Command::Page(Page::Web));
    click(&mut harness, &label("Add", "WhatsApp"));
    assert!(shows(&harness, tr("Web apps need Brújula")));
    click(&mut harness, tr("Install Brújula"));
    assert_eq!(
        changes(&sent),
        [("nodalia:brujula".to_string(), Change::Install)]
    );
}

#[test]
fn a_web_app_is_added_when_brujula_is_there() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    harness.state_mut().store.browser_present = true;
    run(&mut harness, Command::Page(Page::Web));
    click(&mut harness, &label("Add", "WhatsApp"));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::AddWeb { url, .. }) if url == "https://web.whatsapp.com/"
    ));
    run(&mut harness, Command::AddWeb);
    harness.event(ui::Event::Text("example.org/app".into()));
    settle(&mut harness);
    harness.key_press(ui::Key::Enter);
    settle(&mut harness);
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::AddWeb { url, .. }) if url == "https://example.org/app"
    ));
}

#[test]
fn flathub_is_turned_on_and_a_long_category_only_draws_what_is_seen() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    // Without the apps known by name, which go first: this is about a long catalogue.
    harness.state_mut().store.catalog.set_popular(Vec::new());
    tell(&mut harness, Event::NoFlathub);
    click(&mut harness, tr("Turn on Flathub"));
    assert_eq!(sent.borrow().last(), Some(&Job::SetUpFlathub));
    assert_eq!(harness.state().store.flathub, Flathub::SettingUp);
    tell(
        &mut harness,
        Event::Flathub(components(), PathBuf::from("/nowhere")),
    );
    assert_eq!(harness.state().store.flathub, Flathub::Ready);
    run(&mut harness, Command::Page(Page::Category(Category::Games)));
    assert!(shows(&harness, "Example 000"));
    assert!(!shows(&harness, "Example 299"), "far below");
}

#[test]
fn the_best_known_apps_are_offered_before_flathub_is_there() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    tell(&mut harness, Event::NoFlathub);
    run(&mut harness, Command::Page(Page::Popular));
    assert!(shows(&harness, tr("Messages and meetings")));
    assert!(shows(&harness, "Discord"));
    let id = harness
        .state()
        .store
        .catalog
        .by_app_id("com.discordapp.Discord");
    let id = id.expect("Discord is listed").id.clone();
    run(&mut harness, Command::Get(id.clone()));
    assert!(matches!(
        sent.borrow().last(),
        Some(Job::Change { id: asked, .. }) if *asked == id
    ));
}

#[test]
fn an_installed_app_opens_the_way_its_source_does() {
    let (mut harness, _) = window();
    tell(
        &mut harness,
        Event::State {
            listed: vec![
                row("vendor:claude", "Claude", true),
                row("nodalia:brujula", "Brújula", true),
            ],
            installed: vec![Row {
                appstream_id: "org.example.Thing".into(),
                ..row(
                    "flatpak:system:app/org.example.Thing/x86_64/stable",
                    "Thing",
                    true,
                )
            }],
        },
    );
    let store = &harness.state().store;
    let launch = |id: &str| {
        store
            .catalog
            .get(id)
            .and_then(|app| store.launcher(app))
            .expect("a command")
    };
    assert_eq!(
        launch("flatpak:system:app/org.example.Thing/x86_64/stable"),
        ["flatpak", "run", "org.example.Thing"]
    );
    assert!(
        launch("vendor:claude")[2].ends_with("applications/os.nodalix.nxpm.vendor-claude.desktop")
    );
    assert_eq!(launch("nodalia:brujula"), ["brujula"]);
    assert!(store.has_browser());
}

#[test]
fn a_link_from_the_desktop_opens_the_app_once_it_is_read() {
    let (mut harness, _) = window();
    {
        let state = harness.state_mut();
        let shell = state.shell.as_mut().expect("drawn");
        state
            .store
            .open(&["appstream://org.example.App007".into()], shell);
    }
    tell(
        &mut harness,
        Event::Flathub(components(), PathBuf::from("/nowhere")),
    );
    assert_eq!(
        harness.state().store.current_app().map(|a| a.name.as_str()),
        Some("Example 007")
    );
}

#[test]
fn discover_opens_on_one_app_of_the_suite_and_the_shelf_changes_it() {
    let (mut harness, _) = window();
    ready(&mut harness);
    let featured = |name: &str| format!("{}: {name}", tr("Featured"));
    assert!(shows(&harness, &featured("Brújula")));
    click(&mut harness, "Letra");
    assert!(shows(&harness, &featured("Letra")));
    click(&mut harness, &featured("Letra"));
    assert_eq!(
        harness.state().store.current_app().map(|a| a.id.as_str()),
        Some("nodalia:letra")
    );
}

/// NXPM's tool source, as it lists two of the catalogue's tools and a terminal program.
fn with_tools(harness: &mut Harness<'static, State>, git_installed: bool) {
    tell(
        harness,
        Event::State {
            listed: vec![
                row("nodalia:letra", "Letra", false),
                row("vendor:claude-code", "Claude Code", false),
                row("tool:git", "Git", git_installed),
                row("tool:docker", "Docker", false),
            ],
            installed: Vec::new(),
        },
    );
}

#[test]
fn a_terminal_tool_says_the_system_moves_with_it_before_installing() {
    let (mut harness, sent) = window();
    with_tools(&mut harness, false);
    run(&mut harness, Command::Page(Page::Tools));
    click(&mut harness, &label("Install", "Docker"));
    assert!(changes(&sent).is_empty(), "asked first");
    assert!(shows(
        &harness,
        &tr("Install {name}?").replace("{name}", "Docker")
    ));
    click(&mut harness, tr("Install"));
    assert_eq!(
        changes(&sent),
        [("tool:docker".to_string(), Change::Install)]
    );
    // A terminal program of its maker's goes to the person's account: nothing to warn about.
    tell(
        &mut harness,
        Event::Finished {
            id: "tool:docker".into(),
            error: None,
        },
    );
    click(&mut harness, &label("Install", "Claude Code"));
    assert_eq!(changes(&sent)[1].0, "vendor:claude-code");
}

#[test]
fn an_installed_tool_has_nothing_to_open_and_is_found_by_its_command() {
    let (mut harness, _) = window();
    with_tools(&mut harness, true);
    run(&mut harness, Command::Page(Page::Tools));
    assert!(shows(
        &harness,
        &format!("{}: Git", tr("Already installed"))
    ));
    assert!(!shows(&harness, &label("Open", "Git")));
    let store = &harness.state().store;
    let git = store.catalog.get("tool:git").expect("git");
    assert_eq!(git.command, "git");
    assert!(store.launcher(git).is_none());
    assert_eq!(
        store.catalog.search("claude")[0].name,
        "Claude Code",
        "typing the command finds it"
    );
    run(&mut harness, Command::Show("tool:git".into()));
    assert!(shows(&harness, "$ git"));
    click(&mut harness, &label("Remove", "Git"));
    assert!(shows(
        &harness,
        &tr("Remove {name}?").replace("{name}", "Git")
    ));
}

#[test]
fn every_shipped_tool_has_a_group_the_page_knows() {
    let tools =
        tienda_core::catalog::extras(include_str!("../../../../../nxpm/share/tools.json"), "tool");
    assert!(tools.len() > 20);
    for (id, extra) in tools {
        assert!(
            tienda_core::catalog::GROUPS.contains(&extra.group.as_str()),
            "{id}: {}",
            extra.group
        );
        assert!(!extra.command.is_empty(), "{id}");
    }
    let vendor = tienda_core::catalog::extras(
        include_str!("../../../../../nxpm/share/vendor-apps.json"),
        "vendor",
    );
    for (id, extra) in vendor.into_iter().filter(|(_, e)| !e.command.is_empty()) {
        assert!(
            tienda_core::catalog::GROUPS.contains(&extra.group.as_str()),
            "{id}"
        );
    }
}

/// NXPM's release source, beside a maker's own package.
fn with_direct(harness: &mut Harness<'static, State>) {
    tell(
        harness,
        Event::State {
            listed: vec![
                row("vendor:claude", "Claude", false),
                row("release:obsidian", "Obsidian", false),
                row("release:zed", "Zed", true),
            ],
            installed: Vec::new(),
        },
    );
}

#[test]
fn appimages_and_binaries_have_a_page_and_their_own_icons() {
    let (mut harness, sent) = window();
    with_direct(&mut harness);
    run(&mut harness, Command::Page(Page::Direct));
    let store = &harness.state().store;
    let names: Vec<&str> = store
        .catalog
        .direct()
        .iter()
        .map(|a| a.name.as_str())
        .collect();
    assert_eq!(names, ["Claude", "Obsidian", "Zed"], "by group");
    for id in ["vendor:claude", "release:obsidian", "release:zed"] {
        let app = store.catalog.get(id).expect(id);
        assert!(
            matches!(app.icon, tienda_core::model::Icon::Suite(_)),
            "{id}"
        );
    }
    let zed = store.catalog.get("release:zed").expect("zed");
    assert!(store.launcher(zed).expect("opens")[2]
        .ends_with("applications/os.nodalix.nxpm.release-zed.desktop"));
    click(&mut harness, &label("Install", "Obsidian"));
    assert_eq!(
        changes(&sent),
        [("release:obsidian".to_string(), Change::Install)]
    );
}

#[test]
fn a_downloaded_file_is_asked_about_before_it_is_added() {
    let (mut harness, sent) = window();
    with_direct(&mut harness);
    {
        let state = harness.state_mut();
        let shell = state.shell.as_mut().expect("drawn");
        state.store.reply(
            nodalix_nui::Reply::Files(vec![PathBuf::from("/home/x/Downloads/Thing.AppImage")]),
            shell,
        );
    }
    settle(&mut harness);
    assert!(changes(&sent).is_empty(), "asked first");
    assert!(shows(
        &harness,
        &tr("Add {name} to your apps?").replace("{name}", "Thing.AppImage")
    ));
    click(&mut harness, tr("Add"));
    assert_eq!(
        changes(&sent),
        [(
            "import:/home/x/Downloads/Thing.AppImage".to_string(),
            Change::Install
        )]
    );
}

#[test]
fn other_files_are_not_added() {
    let (mut harness, sent) = window();
    harness
        .state_mut()
        .store
        .ask_import(std::path::Path::new("/home/x/setup.sh"));
    settle(&mut harness);
    assert!(shows(
        &harness,
        tr("Only AppImage files and Debian packages can be added.")
    ));
    assert!(changes(&sent).is_empty());
    assert_eq!(
        crate::service::import_kind("/a/B.APPIMAGE"),
        Some("appimage")
    );
    assert_eq!(crate::service::import_kind("/a/b.deb"), Some("deb"));
    assert_eq!(crate::service::import_kind("/a/b.tar.gz"), None);
}

#[test]
fn every_shipped_appimage_has_a_group_the_page_knows() {
    for (json, source) in [
        (
            include_str!("../../../../../nxpm/share/release-apps.json"),
            "release",
        ),
        (
            include_str!("../../../../../nxpm/share/vendor-apps.json"),
            "vendor",
        ),
    ] {
        for (id, extra) in tienda_core::catalog::extras(json, source) {
            if !extra.command.is_empty() {
                continue;
            }
            assert!(
                tienda_core::catalog::DIRECT_GROUPS.contains(&extra.group.as_str()),
                "{id}: {}",
                extra.group
            );
            assert!(!extra.categories.is_empty(), "{id}");
        }
    }
}

/// Writes `text` to a file of this name in a folder of the test's own.
fn file(name: &str, text: &str) -> String {
    let folder = data();
    std::fs::create_dir_all(&folder).unwrap();
    let path = folder.join(name);
    std::fs::write(&path, text).unwrap();
    path.to_string_lossy().into_owned()
}

fn open(harness: &mut Harness<'static, State>, argument: &str) {
    let state = harness.state_mut();
    let shell = state.shell.as_mut().unwrap();
    state.store.open(&[argument.to_string()], shell);
    settle(harness);
}

#[test]
fn a_flatpakref_says_where_it_comes_from_and_is_installed_only_after_a_yes() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    let path = file(
        "paint.flatpakref",
        "[Flatpak Ref]\nName=org.x.Paint\nTitle=Paint\nUrl=https://repo.example/repo\n",
    );
    open(&mut harness, &path);
    assert!(shows(
        &harness,
        &tr("Install {name}?").replace("{name}", "Paint")
    ));
    assert!(changes(&sent).is_empty());
    click(&mut harness, tr("Install"));
    assert_eq!(changes(&sent), [(format!("ref:{path}"), Change::Install)]);
}

#[test]
fn a_link_to_install_names_the_host_really_asked() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    open(
        &mut harness,
        "flatpak+https://flathub.org@other.example/org.x.Paint.flatpakref",
    );
    let body = tr("It is downloaded from {host} and added only for your account. Only install from sites you trust.");
    assert!(shows(&harness, &body.replace("{host}", "other.example")));
    assert!(changes(&sent).is_empty());
}

#[test]
fn a_file_that_is_not_what_it_says_is_not_installed() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    let path = file("paint.flatpakref", "nothing of the sort");
    open(&mut harness, &path);
    let heading = tr("Couldn't open {name}").replace("{name}", "paint.flatpakref");
    assert!(shows(&harness, &heading));
    assert!(changes(&sent).is_empty());
}

#[test]
fn a_flatpak_page_says_what_the_app_may_reach() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    tell(
        &mut harness,
        Event::Flathub(components(), PathBuf::from("/nowhere")),
    );
    open(&mut harness, "appstream:org.example.App001");
    let asked: Vec<String> = sent
        .borrow()
        .iter()
        .filter_map(|job| match job {
            Job::Permissions {
                id,
                installed: false,
            } => Some(id.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(asked.len(), 1, "asked once");
    tell(
        &mut harness,
        Event::Permissions(asked[0].clone(), Some(vec![Permission::AllFiles])),
    );
    assert!(shows(&harness, tr("All the files on this computer")));
}

#[test]
fn reading_the_catalogues_leaves_the_overview_what_is_not_installed() {
    let (mut harness, sent) = window();
    ready(&mut harness);
    let index = sent
        .borrow()
        .iter()
        .rev()
        .find_map(|job| match job {
            Job::Index(text) => Some(text.clone()),
            _ => None,
        })
        .expect("an index");
    let entries = crate::search_provider::load(&index);
    assert_eq!(
        crate::search_provider::find(&entries, &["claude"]),
        ["vendor:claude"]
    );
}

#[test]
fn a_search_from_the_overview_is_typed_in_and_a_result_opens_its_page() {
    let (mut harness, _sent) = window();
    ready(&mut harness);
    open(&mut harness, "search:claude");
    assert_eq!(harness.state().store.query, "claude");
    open(&mut harness, "store:vendor:claude");
    assert_eq!(
        harness.state().store.current_app().map(|a| a.id.as_str()),
        Some("vendor:claude")
    );
}

#[test]
fn launcher_copy_opens_from_the_store_without_transferring_ownership() {
    let (mut harness, sent) = window();
    let id = "nodalia:pluma";
    let program = "/home/ana/Mis aplicaciones/Pluma.AppImage";
    let mut copies = crate::launcher::Copies::new();
    copies.insert(
        id.into(),
        crate::launcher::Copy {
            program: program.into(),
            launcher: true,
            version: "2.0".into(),
        },
    );
    tell(&mut harness, Event::External(copies));
    tell(
        &mut harness,
        Event::State {
            listed: vec![row(id, "Pluma", false)],
            installed: Vec::new(),
        },
    );
    tell(&mut harness, Event::Updates(vec![row(id, "Pluma", true)]));
    run(&mut harness, Command::Show(id.into()));
    assert!(!shows(&harness, &label("Remove", "Pluma")));
    click(&mut harness, &label("Open", "Pluma"));
    assert!(sent.borrow().contains(&Job::Open(vec![program.into()])));
    run(&mut harness, Command::Get(id.into()));
    run(&mut harness, Command::Update(id.into()));
    assert!(changes(&sent).is_empty());
    tell(&mut harness, Event::External(Default::default()));
    assert!(shows(&harness, &label("Install", "Pluma")));
    tell(
        &mut harness,
        Event::State {
            listed: vec![row(id, "Pluma", true)],
            installed: Vec::new(),
        },
    );
    assert!(shows(&harness, &label("Remove", "Pluma")));
}
