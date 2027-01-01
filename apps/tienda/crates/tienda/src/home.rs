//! The Discover page, the Terminal page and the page of AppImages and binaries.
//!
//! Discover opens on one app of the suite, in that app's own Nodalia colour, with the whole
//! suite on a shelf under it: choosing an icon there puts that app up front.

use nodalix_nui::ndl::Accent;
use nodalix_nui::theme::focus_ring;
use nodalix_nui::ui::{self, pos2, vec2, CornerRadius, Rect, Role, Sense, Ui, WidgetInfo};
use tienda_core::catalog::{self, Catalog};
use tienda_core::model::{App, Source};

use crate::app::{Command, Flathub, Page};
use crate::cards::{self, cut, Cards, Tone};
use crate::i18n::tr;
use crate::service::IMPORT;

/// The height of the app up front.
const SPOTLIGHT: f32 = 196.0;
const SHELF: f32 = 44.0;
/// How long the app up front takes to change.
const FADE: f64 = 0.22;
/// The tools shown on Discover, best known first.
const PICKED_TOOLS: [&str; 6] = [
    "vendor:claude-code",
    "tool:codex",
    "tool:git",
    "tool:nodejs",
    "tool:docker",
    "tool:ollama",
];

/// The apps of other makers shown on Discover, best known first.
const PICKED_DIRECT: [&str; 8] = [
    "vendor:claude",
    "vendor:chatgpt",
    "vendor:vscode",
    "release:obsidian",
    "release:telegram",
    "release:zed",
    "release:localsend",
    "release:heroic",
];

/// The colour a suite app is known by.
pub fn accent(app: &App) -> Accent {
    let slug = app.id.split_once(':').map_or("", |(_, s)| s);
    Accent::ALL
        .into_iter()
        .find(|a| a.name() == slug)
        .unwrap_or(Accent::Nodalix)
}

/// The app up front: the one chosen, or else the first of the suite that can be installed.
fn featured<'a>(suite: &[&'a App], chosen: Option<&str>) -> Option<&'a App> {
    chosen
        .and_then(|id| suite.iter().find(|a| a.id == id))
        .or_else(|| suite.iter().find(|a| !a.installed && !a.unpublished))
        .or_else(|| suite.first())
        .copied()
}

/// From 0 to 1 just after the app up front changes.
fn arriving(ui: &Ui, app: &App, still: bool) -> f32 {
    let key = ui::Id::unique("spotlight-shown");
    let now = ui.input(|i| i.time);
    let shown: Option<(String, f64)> = ui.data(|d| d.get_temp(key));
    let since = match shown {
        Some((id, since)) if id == app.id => since,
        // Nothing to move from the first time.
        other => {
            let since = if other.is_some() { now } else { now - FADE };
            ui.data_mut(|d| d.insert_temp(key, (app.id.clone(), since)));
            since
        }
    };
    let done = ((now - since) / FADE).clamp(0.0, 1.0) as f32;
    if still || done >= 1.0 {
        return 1.0;
    }
    ui.ctx().request_repaint();
    done
}

fn spotlight(ui: &mut Ui, cards: &mut Cards, app: &App) {
    let look = cards.look;
    let palette = look.mode.palette_with(accent(app));
    let room = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(room, look.size(SPOTLIGHT)), Sense::hover());
    let id = ui.scope_id().with(("spotlight", app.id.as_str()));
    let response = ui.interact(rect, id, Sense::click());
    let spoken = format!("{}: {}", tr("Featured"), app.name);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &spoken));
    let corner = CornerRadius::same(16);
    let shown = arriving(ui, app, look.system.reduced_motion);
    ui.painter()
        .rect_filled(rect, corner, look.color(palette.accent_subtle));
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, corner, focus_ring(look), ui::StrokeKind::Inside);
    }
    let before = ui.opacity();
    ui.multiply_opacity(shown);

    let side = 120.0;
    let icon = Rect::from_min_size(
        pos2(rect.left() + 32.0, rect.center().y - side / 2.0),
        vec2(side, side),
    );
    cards.pictures.icon(ui, look, icon, app);

    let left = icon.right() + 28.0;
    let width = (rect.right() - 28.0 - left).max(120.0);
    let name = cut(ui, &app.name, look.strong(32.0), look.ink(), width, 1);
    let summary = cut(ui, &app.summary, look.regular(15.0), look.ink(), width, 2);
    let buttons = 32.0;
    let height = name.size().y + 4.0 + summary.size().y + 16.0 + buttons;
    let mut top = rect.center().y - height / 2.0;
    let next = top + name.size().y + 4.0;
    ui.painter().galley(pos2(left, top), name, look.ink());
    top = next;
    let next = top + summary.size().y + 16.0;
    ui.painter().galley(pos2(left, top), summary, look.ink());
    top = next;

    let main = Rect::from_min_size(pos2(left, top), vec2(124.0, buttons));
    cards.button_in(ui, main, id.with("button"), app, &palette, true);
    let more = Rect::from_min_size(pos2(main.right() + 10.0, top), vec2(148.0, buttons));
    let label = tr("More information");
    let spoken = format!("{label}: {}", app.name);
    let id = id.with("more");
    if cards::pill(ui, look, more, id, label, &spoken, Tone::Quiet, &palette).clicked()
        || response.clicked()
    {
        cards.commands.push(Command::Show(app.id.clone()));
    }
    ui.set_opacity(before);
}

/// The suite's icons in a line: choosing one puts it up front.
fn shelf(ui: &mut Ui, cards: &mut Cards, suite: &[&App], chosen: &str) {
    let look = cards.look;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
        for app in suite {
            let size = vec2(SHELF + 8.0, SHELF + 14.0);
            let (rect, response) = ui.allocate_exact_size(size, Sense::click());
            let selected = app.id == chosen;
            response
                .widget_info(|| WidgetInfo::selected(Role::RadioButton, true, selected, &app.name));
            let lift = ui.ctx().animate_bool_responsive(
                response.id.with("lift"),
                response.hovered() || response.has_focus(),
            );
            let icon = Rect::from_min_size(
                pos2(rect.left() + 4.0, rect.top() + 4.0 - 3.0 * lift),
                vec2(SHELF, SHELF),
            );
            cards.pictures.icon(ui, look, icon, app);
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    CornerRadius::same(10),
                    focus_ring(look),
                    ui::StrokeKind::Inside,
                );
            }
            if selected {
                let palette = look.mode.palette_with(accent(app));
                let mark = Rect::from_center_size(
                    pos2(rect.center().x, rect.bottom() - 3.0),
                    vec2(16.0, 4.0),
                );
                ui.painter().rect_filled(
                    mark,
                    CornerRadius::same(2),
                    look.color(palette.accent_default),
                );
            }
            let response = response.on_hover_text(&app.name);
            if response.clicked() {
                cards.commands.push(Command::Feature(app.id.clone()));
            }
        }
    });
}

fn heading(cards: &mut Cards, ui: &mut Ui, title: &str, page: Option<Page>) {
    ui.add_space(22.0);
    let more = page.map(|_| tr("See all"));
    if cards.section(ui, title, more) {
        if let Some(page) = page {
            cards.commands.push(Command::Page(page));
        }
    }
}

pub fn discover(
    ui: &mut Ui,
    cards: &mut Cards,
    catalog: &Catalog,
    flathub: Flathub,
    loaded: bool,
    chosen: Option<&str>,
) {
    ui::ScrollArea::vertical()
        .id_salt("discover")
        .auto_shrink(false)
        .show(ui, |ui| {
            cards::clear_of_the_bar(ui);
            let suite = catalog.of_source(Source::Nodalia);
            match featured(&suite, chosen) {
                Some(app) => {
                    spotlight(ui, cards, app);
                    heading(cards, ui, tr("The Nodalia suite"), Some(Page::Nodalia));
                    shelf(ui, cards, &suite, &app.id);
                }
                None if !loaded => {
                    ui.label(
                        ui::RichText::new(tr("Reading the catalogue…")).color(cards.look.quiet()),
                    );
                }
                None => {}
            }
            if matches!(flathub, Flathub::Missing | Flathub::SettingUp) {
                ui.add_space(16.0);
                cards.flathub_banner(ui, flathub);
            }
            let tools: Vec<&App> = PICKED_TOOLS
                .iter()
                .filter_map(|id| catalog.get(id))
                .collect();
            if !tools.is_empty() {
                heading(cards, ui, tr("For the terminal"), Some(Page::Tools));
                cards.chips = true;
                cards.grid(ui, &tools);
                cards.chips = false;
            }
            let direct: Vec<&App> = PICKED_DIRECT
                .iter()
                .filter_map(|id| catalog.get(id))
                .collect();
            if !direct.is_empty() {
                heading(cards, ui, tr("AppImage and binaries"), Some(Page::Direct));
                cards.grid(ui, &direct);
            }
            let popular: Vec<&App> = catalog::PICKS
                .iter()
                .filter_map(|id| catalog.by_app_id(id))
                .take(8)
                .collect();
            if !popular.is_empty() {
                heading(cards, ui, tr("Popular"), Some(Page::Popular));
                cards.grid(ui, &popular);
            } else if flathub == Flathub::Loading {
                ui.add_space(18.0);
                ui.label(ui::RichText::new(tr("Reading the catalogue…")).color(cards.look.quiet()));
            }
            let web = catalog.of_source(Source::Web);
            if !web.is_empty() {
                heading(cards, ui, tr("On the web"), Some(Page::Web));
                cards.grid(ui, &web[..web.len().min(6)]);
            }
            ui.add_space(12.0);
        });
}

fn group_name(group: &str) -> &'static str {
    match group {
        "ai" => tr("Artificial intelligence"),
        "code" | "dev" => tr("Programming"),
        "terminal" => tr("Everyday terminal"),
        "containers" => tr("Containers and virtual machines"),
        "media" => tr("Video and audio"),
        "network" => tr("Network and sync"),
        "work" => tr("Notes and office"),
        "chat" => tr("Messages and files"),
        "create" => tr("Creation"),
        "games" => tr("Games"),
        "tools" => tr("Utilities"),
        _ => tr("More"),
    }
}

/// A page of apps in groups, under one line saying what it is. `page` is its name and that line.
fn grouped(
    ui: &mut Ui,
    cards: &mut Cards,
    page: (&str, &str),
    found: &[&App],
    title: fn(&str) -> &'static str,
    loaded: bool,
    before: impl FnOnce(&mut Ui, &mut Cards),
) {
    if found.is_empty() {
        let rect = ui.available_rect_before_wrap();
        let text = if loaded {
            tr("Nothing here yet.")
        } else {
            tr("Reading the catalogue…")
        };
        nodalix_nui::widgets::empty(ui, cards.look, rect, "package", text);
        return;
    }
    ui::ScrollArea::vertical()
        .id_salt(page.0)
        .auto_shrink(false)
        .show(ui, |ui| {
            cards::clear_of_the_bar(ui);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                ui.add(ui::Label::new(ui::RichText::new(page.1).color(cards.look.quiet())).wrap());
            });
            before(ui, cards);
            let mut start = 0;
            // The list is already in the groups' order.
            for end in 1..=found.len() {
                if end < found.len() && found[end].group == found[start].group {
                    continue;
                }
                heading(cards, ui, title(&found[start].group), None);
                cards.grid(ui, &found[start..end]);
                start = end;
            }
            ui.add_space(12.0);
        });
}

fn popular_group(group: &str) -> &'static str {
    match group {
        "chat" => tr("Messages and meetings"),
        "internet" => tr("Internet"),
        "media" => tr("Video and audio"),
        "create" => tr("Creation"),
        "office" => tr("Notes and office"),
        "dev" => tr("Programming"),
        "games" => tr("Games"),
        "tools" => tr("Utilities"),
        "science" => tr("Science and learning"),
        "ai" => tr("Artificial intelligence"),
        _ => tr("More"),
    }
}

/// The well-known apps, ready to install.
pub fn popular(ui: &mut Ui, cards: &mut Cards, catalog: &Catalog, loaded: bool) {
    let said = tr("The best known apps, ready to install with one button. They come from Flathub.");
    grouped(
        ui,
        cards,
        ("popular", said),
        &catalog.popular(),
        popular_group,
        loaded,
        |_, _| {},
    );
}

/// Everything run from a terminal, by what it is for.
pub fn tools(ui: &mut Ui, cards: &mut Cards, catalog: &Catalog, loaded: bool) {
    cards.chips = true;
    let said = tr("What you would install by typing commands, with one button.");
    grouped(
        ui,
        cards,
        ("tools", said),
        &catalog.tools(),
        group_name,
        loaded,
        |_, _| {},
    );
    cards.chips = false;
}

/// Apps you would otherwise download from their websites, and the file you already did.
pub fn direct(ui: &mut Ui, cards: &mut Cards, catalog: &Catalog, loaded: bool) {
    let said = tr("Downloaded from the people who make them, with their own icons, and kept up to date from here.");
    grouped(
        ui,
        cards,
        ("direct", said),
        &catalog.direct(),
        group_name,
        loaded,
        |ui, cards| {
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                ui.add_space(8.0);
                if cards::link(ui, cards.look, tr("Add a file you downloaded")) {
                    cards.commands.push(Command::ImportFile);
                }
                let adding = cards.busy.keys().any(|id| id.starts_with(IMPORT));
                if adding {
                    ui.add_space(8.0);
                    ui.label(ui::RichText::new(tr("Installing…")).color(cards.look.quiet()));
                }
            });
        },
    );
}
