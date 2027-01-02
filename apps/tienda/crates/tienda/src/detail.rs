//! The page of one app.

use nodalix_base::dates;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{self, pos2, vec2, CornerRadius, Rect, Role, Sense, Ui, WidgetInfo};
use tienda_core::model::{App, Block, Info, Source};
use tienda_core::permissions::Permission;

use crate::app::Command;
use crate::cards::{self, Act, Cards};
use crate::i18n::tr;

/// The widest the page's column gets, so that text stays readable.
const COLUMN: f32 = 760.0;
const SHOT: f32 = 240.0;

pub fn show(
    ui: &mut Ui,
    cards: &mut Cards,
    app: &App,
    permissions: Option<&[Permission]>,
    mut ask: impl FnMut(String),
) {
    ui::ScrollArea::vertical()
        .id_salt(("detail", app.id.as_str()))
        .auto_shrink(false)
        .show(ui, |ui| {
            let room = ui.available_width();
            let width = room.min(COLUMN);
            ui.horizontal(|ui| {
                ui.add_space(((room - width) / 2.0).max(0.0));
                ui.vertical(|ui| {
                    ui.set_width(width);
                    body(ui, cards, app, permissions, &mut ask);
                });
            });
        });
}

fn body(
    ui: &mut Ui,
    cards: &mut Cards,
    app: &App,
    permissions: Option<&[Permission]>,
    ask: &mut dyn FnMut(String),
) {
    let look = cards.look;
    head(ui, cards, app);
    if let Some(copy) = cards.external.get(&app.id) {
        let owner = if copy.launcher {
            tr("Managed by Nodalia Launcher")
        } else {
            tr("Managed outside the Store")
        };
        ui.label(ui::RichText::new(owner).color(look.quiet()));
    }
    if !app.note.is_empty() {
        ui.add_space(12.0);
        ui::Frame::NONE
            .fill(look.color(look.palette.surface_sunken))
            .corner_radius(CornerRadius::same(12))
            .inner_margin(ui::Margin::symmetric(14, 10))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.label(ui::RichText::new(&app.note).color(look.ink()));
            });
    }
    if !app.command.is_empty() {
        ui.add_space(14.0);
        terminal(ui, cards, app);
    }
    let empty = Info::default();
    let info = app.info.as_deref().unwrap_or(&empty);
    if !info.screenshots.is_empty() {
        ui.add_space(14.0);
        screenshots(ui, cards, info, ask);
    }
    ui.add_space(14.0);
    if info.description.is_empty() {
        ui.label(ui::RichText::new(&app.summary).color(look.ink()));
    } else {
        blocks(ui, cards, &info.description);
    }
    if let Some(release) = info.releases.iter().find(|r| !r.notes.is_empty()) {
        ui.add_space(18.0);
        let mut title = format!("{} {}", tr("What's new"), release.version);
        if release.timestamp > 0 {
            if let Some(date) = day(release.timestamp) {
                title = format!("{title} · {date}");
            }
        }
        heading(ui, cards, &title);
        blocks(ui, cards, &release.notes);
    }
    if let Some(permissions) = permissions {
        ui.add_space(18.0);
        heading(ui, cards, tr("What it can access"));
        access(ui, cards, permissions);
    }
    ui.add_space(18.0);
    heading(ui, cards, tr("Details"));
    details(ui, cards, app, info);
    ui.add_space(12.0);
}

/// What a Flatpak may reach, in plain words.
fn access(ui: &mut Ui, cards: &Cards, permissions: &[Permission]) {
    let look = cards.look;
    if permissions.is_empty() {
        let text = tr("Only its own files, and what you open with it.");
        ui.add(ui::Label::new(ui::RichText::new(text).color(look.ink())).wrap());
        return;
    }
    for permission in permissions {
        let text = match permission {
            Permission::Unrestricted => {
                tr("Everything: it can run programs outside its sandbox").into()
            }
            Permission::AllFiles => tr("All the files on this computer").into(),
            Permission::HomeFiles => tr("All your files").into(),
            Permission::Folders(folders) => {
                let names: Vec<&str> = folders.iter().map(|f| folder_name(f)).collect();
                tr("Some folders: {folders}").replace("{folders}", &names.join(", "))
            }
            Permission::Devices => tr("Your devices, including the camera and microphone").into(),
            Permission::Network => tr("The network").into(),
            Permission::OldWindows => {
                tr("Other windows: it uses the old X11 way of drawing").into()
            }
            Permission::SystemServices => tr("Services of the system").into(),
        };
        ui.horizontal_top(|ui| {
            ui.label(ui::RichText::new("•").color(look.quiet()));
            ui.add(ui::Label::new(ui::RichText::new(text).color(look.ink())).wrap());
        });
    }
}

/// The person's own folders by the name they know them by; any other as it is written.
fn folder_name(folder: &str) -> &str {
    match folder {
        "xdg-desktop" => tr("Desktop"),
        "xdg-documents" => tr("Documents"),
        "xdg-download" => tr("Downloads"),
        "xdg-music" => tr("Music"),
        "xdg-pictures" => tr("Pictures"),
        "xdg-videos" => tr("Videos"),
        _ => folder,
    }
}

/// A heading flush with the page's text, not inset like those over a list.
fn heading(ui: &mut Ui, cards: &Cards, title: &str) {
    let text = ui::RichText::new(title)
        .font(cards.look.strong(17.0))
        .color(cards.look.ink());
    ui.label(text);
    ui.add_space(4.0);
}

/// The command that runs it, and where it goes.
fn terminal(ui: &mut Ui, cards: &Cards, app: &App) {
    let look = cards.look;
    let room = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(room, look.size(44.0)), Sense::hover());
    cards::command(ui, look, rect, &app.command, 16.0);
    ui.interact(rect, ui.scope_id().with("command"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, format!("$ {}", app.command)));
    ui.add_space(6.0);
    let how = if app.source() == Source::Tool {
        tr("Type it in the Terminal once installed. It comes from the official repositories and is updated with the system.")
    } else {
        tr("Type it in the Terminal once installed. It is added only for your account; if the Terminal does not find it, sign out and back in once.")
    };
    ui.add(ui::Label::new(ui::RichText::new(how).color(look.quiet())).wrap());
}

fn head(ui: &mut Ui, cards: &mut Cards, app: &App) {
    let look = cards.look;
    let room = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(vec2(room, 104.0), Sense::hover());
    let icon = Rect::from_min_size(pos2(rect.left(), rect.top() + 4.0), vec2(96.0, 96.0));
    cards.pictures.icon(ui, look, icon, app);

    let act = cards.act(app);
    let buttons = 130.0;
    let left = icon.right() + 18.0;
    let width = (rect.right() - buttons - 16.0 - left).max(120.0);
    let line = |ui: &Ui, text: &str, font: ui::FontId, ink| {
        let mut job = ui::text::LayoutJob::simple_singleline(text.to_owned(), font, ink);
        job.wrap = ui::text::TextWrapping::truncate_at_width(width);
        ui.painter().layout_job(job)
    };
    let name = line(ui, &app.name, look.strong(24.0), look.ink());
    let maker = line(ui, app.developer(), look.regular(13.5), look.quiet());
    let source = line(
        ui,
        source_name(app.source()),
        look.medium(11.5),
        look.faint(),
    );
    let height = name.size().y + maker.size().y + source.size().y + 4.0;
    let mut top = rect.center().y - height / 2.0;
    for (galley, ink) in [
        (name, look.ink()),
        (maker, look.quiet()),
        (source, look.faint()),
    ] {
        let next = top + galley.size().y + 2.0;
        ui.painter().galley(pos2(left, top), galley, ink);
        top = next;
    }
    ui.interact(
        Rect::from_min_size(pos2(left, rect.top()), vec2(width, rect.height())),
        ui.scope_id().with("head"),
        Sense::hover(),
    )
    .widget_info(|| {
        WidgetInfo::labeled(
            Role::Label,
            true,
            format!("{}, {}", app.name, source_name(app.source())),
        )
    });

    let removable =
        app.installed && app.source() != Source::System && !cards.external.contains_key(&app.id);
    let second = removable && !matches!(act, Act::Working(_) | Act::Waiting);
    let offset = if second { 36.0 } else { 16.0 };
    let main = Rect::from_min_size(
        pos2(rect.right() - buttons, rect.center().y - offset),
        vec2(buttons, 32.0),
    );
    let id = ui.scope_id().with("detail-button");
    cards.button(ui, main, id, app);
    if second {
        let spot = main.translate(vec2(0.0, 40.0));
        let spoken = format!("{} {}", tr("Remove"), app.name);
        let id = id.with("remove");
        let tone = cards::Tone::Quiet;
        if cards::pill(
            ui,
            look,
            spot,
            id,
            tr("Remove"),
            &spoken,
            tone,
            &look.palette,
        )
        .clicked()
        {
            cards.commands.push(Command::Remove(app.id.clone()));
        }
    }
    if let Some(progress) = cards.busy.get(&app.id) {
        if !progress.message.is_empty() {
            ui.label(
                ui::RichText::new(&progress.message)
                    .font(look.regular(12.0))
                    .color(look.quiet()),
            );
        }
    }
}

fn screenshots(ui: &mut Ui, cards: &mut Cards, info: &Info, ask: &mut dyn FnMut(String)) {
    let look = cards.look;
    ui::ScrollArea::horizontal()
        .id_salt("screenshots")
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                for (at, shot) in info.screenshots.iter().enumerate() {
                    let texture = cards
                        .pictures
                        .remote(&shot.thumbnail, &mut *ask)
                        .map(|t| (t.id(), t.size_vec2()));
                    if texture.is_none() && cards.pictures.failed(&shot.thumbnail) {
                        continue;
                    }
                    let shape = texture.map_or(1.6, |(_, size)| size.x / size.y.max(1.0));
                    let size = vec2((SHOT * shape).clamp(100.0, SHOT * 2.4), SHOT);
                    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
                    let spoken = format!("{} {}", tr("Screenshot"), at + 1);
                    response
                        .widget_info(|| WidgetInfo::labeled(Role::Image, true, spoken.as_str()));
                    cards::picture(ui, look, rect, texture.map(|(id, _)| id));
                    if response.clicked() {
                        cards.commands.push(Command::Screenshot(shot.full.clone()));
                    }
                }
            });
            ui.add_space(8.0);
        });
}

fn blocks(ui: &mut Ui, cards: &Cards, blocks: &[Block]) {
    let ink = cards.look.ink();
    for block in blocks {
        match block {
            Block::Paragraph(text) => {
                ui.label(ui::RichText::new(text).color(ink));
                ui.add_space(6.0);
            }
            Block::Item(text) => {
                ui.horizontal_top(|ui| {
                    ui.label(ui::RichText::new("•").color(cards.look.quiet()));
                    ui.add(ui::Label::new(ui::RichText::new(text).color(ink)).wrap());
                });
            }
        }
    }
}

fn details(ui: &mut Ui, cards: &mut Cards, app: &App, info: &Info) {
    let look = cards.look;
    let mut rows: Vec<(&str, String)> = vec![(tr("Source"), source_name(app.source()).into())];
    if !app.developer().is_empty() {
        rows.push((tr("Developer"), app.developer().into()));
    }
    if !app.version.is_empty() {
        rows.push((tr("Version"), app.version.clone()));
    }
    if app.update && !app.available.is_empty() {
        rows.push((tr("New version"), app.available.clone()));
    }
    if app.size > 0 {
        rows.push((tr("Size"), size(app.size)));
    }
    if !info.license.is_empty() {
        rows.push((tr("License"), info.license.clone()));
    }
    for (label, value) in rows {
        field(ui, look, label, |ui| {
            ui.add(ui::Label::new(ui::RichText::new(value).color(look.ink())).truncate());
        });
    }
    if !info.homepage.is_empty() {
        link(ui, cards, tr("Website"), &info.homepage, &info.homepage);
    }
    if !info.donation.is_empty() {
        link(
            ui,
            cards,
            tr("Support"),
            tr("Donate to its developer"),
            &info.donation,
        );
    }
}

/// A detail that opens a web page.
fn link(ui: &mut Ui, cards: &mut Cards, label: &str, text: &str, address: &str) {
    let look = cards.look;
    field(ui, look, label, |ui| {
        let link = ui.add(
            ui::Label::new(ui::RichText::new(text).color(look.color(look.palette.accent_default)))
                .truncate()
                .sense(Sense::click()),
        );
        if link.clicked() {
            cards.commands.push(Command::Website(address.to_string()));
        }
    });
}

/// A line of the details: what it is in a column of its own, then what there is to say.
fn field(ui: &mut Ui, look: &Look, label: &str, value: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            vec2(130.0, 18.0),
            ui::Layout::left_to_right(ui::Align::Center),
            |ui| {
                ui.set_min_width(130.0);
                ui.add(ui::Label::new(ui::RichText::new(label).color(look.quiet())).truncate());
            },
        );
        value(ui);
    });
}

pub fn source_name(source: Source) -> &'static str {
    match source {
        Source::Nodalia => tr("Nodalia"),
        Source::Vendor => tr("Official package"),
        Source::Release => tr("Official download"),
        Source::Flatpak => tr("Flathub"),
        Source::System => tr("System"),
        Source::Tool => tr("Official repository"),
        Source::AppImage => tr("AppImage"),
        Source::Web => tr("Web app"),
    }
}

/// A size in the units people read.
pub fn size(bytes: u64) -> String {
    let megabytes = bytes as f64 / 1_000_000.0;
    if megabytes >= 1000.0 {
        let number = format!("{:.1}", megabytes / 1000.0);
        format!(
            "{} GB",
            nodalix_base::decimals(number, nodalix_base::spanish())
        )
    } else {
        format!("{} MB", megabytes.ceil() as u64)
    }
}

fn day(timestamp: i64) -> Option<String> {
    let date = glib::DateTime::from_unix_local(timestamp).ok()?;
    Some(dates::short_date((
        date.year(),
        date.month(),
        date.day_of_month(),
    )))
}
