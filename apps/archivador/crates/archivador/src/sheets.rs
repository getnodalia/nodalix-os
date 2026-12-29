// SPDX-License-Identifier: GPL-3.0-or-later
//! The cards over the window: naming, connecting, more information, a folder's look, the apps
//! that open a file, the devices to send to and the preferences.

use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use archivador_core::entry::Entry;
use archivador_core::settings::{Appearance, Settings, View};
use archivador_core::{format, localsend, names, ops, servers};
use egui::{vec2, Context, CornerRadius, Id, Key, Modifiers, Rect, RichText, Sense, Ui};
use gio::prelude::*;
use nodalia_theme::creator;
use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::theme::Look;
use nodalix_nui::{forms, widgets};

use crate::folders::{self, Color, Kind};
use crate::giothread::{self, App};
use crate::i18n::{fmt, items, tr};
use crate::icons::{Icons, FOLDER_COLOR};
use crate::views::picture;

const CUSTOM_ICON: &str = "metadata::custom-icon";
/// What a folder's picture can be.
pub const PICTURES: &[&str] = &[
    "image/png",
    "image/jpeg",
    "image/svg+xml",
    "image/webp",
    "image/gif",
];

/// What a name is asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Naming {
    Folder(PathBuf),
    File(PathBuf),
    Rename(PathBuf),
    Compress(PathBuf, Vec<PathBuf>),
}

pub struct Name {
    pub naming: Naming,
    pub text: String,
    fresh: bool,
}

pub struct Mount {
    pub id: u64,
    pub ask: giothread::Ask,
    user: String,
    domain: String,
    password: String,
    anonymous: bool,
    remember: bool,
    fresh: bool,
}

pub struct Properties {
    entries: Vec<Entry>,
    totals: mpsc::Receiver<(u64, u64)>,
    total: Option<(u64, u64)>,
}

pub struct Customize {
    pub path: PathBuf,
    error: Option<String>,
}

pub struct OpenWith {
    pub path: PathBuf,
    pub apps: Option<Vec<App>>,
    chosen: Option<usize>,
}

pub struct Send {
    pub paths: Vec<PathBuf>,
    /// `None` while asking; `Some(None)` when LocalSend is not running.
    pub devices: Option<Option<Vec<localsend::Device>>>,
}

pub enum Sheet {
    Name(Name),
    Server { text: String, fresh: bool },
    Mount(Mount),
    Properties(Properties),
    Customize(Customize),
    OpenWith(OpenWith),
    Send(Send),
    Preferences,
}

impl Sheet {
    pub fn name(naming: Naming, text: String) -> Self {
        Self::Name(Name {
            naming,
            text,
            fresh: true,
        })
    }

    pub fn server() -> Self {
        Self::Server {
            text: String::new(),
            fresh: true,
        }
    }

    pub fn mount(id: u64, ask: giothread::Ask) -> Self {
        let (user, domain) = match &ask {
            giothread::Ask::Password { user, domain, .. } => (user.clone(), domain.clone()),
            giothread::Ask::Question { .. } => Default::default(),
        };
        Self::Mount(Mount {
            id,
            ask,
            user,
            domain,
            password: String::new(),
            anonymous: false,
            remember: true,
            fresh: true,
        })
    }

    /// The information of `entries`; a folder's size is added up on a thread.
    pub fn properties(ctx: &Context, entries: Vec<Entry>) -> Self {
        let (send, totals) = mpsc::channel();
        let paths: Vec<PathBuf> = entries.iter().map(|e| e.path.clone()).collect();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let total = paths.iter().fold((0, 0), |(bytes, files), path| {
                let (b, f) = ops::tree_size(path);
                (bytes + b, files + f)
            });
            if send.send(total).is_ok() {
                ctx.request_repaint();
            }
        });
        Self::Properties(Properties {
            entries,
            totals,
            total: None,
        })
    }

    pub fn customize(path: PathBuf) -> Self {
        Self::Customize(Customize { path, error: None })
    }

    pub fn open_with(path: PathBuf) -> Self {
        Self::OpenWith(OpenWith {
            path,
            apps: None,
            chosen: None,
        })
    }

    pub fn send(paths: Vec<PathBuf>) -> Self {
        Self::Send(Send {
            paths,
            devices: None,
        })
    }
}

/// What a card answered.
#[derive(Debug)]
pub enum Done {
    Named(Naming, String),
    Server(String),
    Answer(u64, giothread::Reply),
    Copy(String),
    /// A folder's look changed.
    Redraw,
    ChooseImage(PathBuf),
    Launch(String, PathBuf),
    SendTo(localsend::Device, Vec<PathBuf>),
    Settings(Settings),
    CloudSettings,
}

/// Writes one metadata attribute of a folder. An empty value takes it off.
pub fn set_attribute(path: &Path, attribute: &str, value: &str) -> Result<(), glib::Error> {
    gio::File::for_path(path).set_attribute_string(
        attribute,
        value,
        gio::FileQueryInfoFlags::NONE,
        gio::Cancellable::NONE,
    )
}

/// Gives the folder this colour, and drops any picture of its own it had.
pub fn set_color(path: &Path, color: Color) -> Result<(), glib::Error> {
    set_attribute(path, FOLDER_COLOR, color.id())?;
    set_attribute(path, CUSTOM_ICON, "")
}

/// Gives the folder this picture in place of its icon.
pub fn set_picture(path: &Path, image: &Path) -> Result<(), glib::Error> {
    set_attribute(path, CUSTOM_ICON, &image.to_string_lossy())
}

/// Takes the folder's colour and picture off again.
pub fn reset(path: &Path) -> Result<(), glib::Error> {
    set_attribute(path, FOLDER_COLOR, "")?;
    set_attribute(path, CUSTOM_ICON, "")
}

/// The day and time of a file, as the information card writes it.
fn date(secs: i64) -> String {
    glib::DateTime::from_unix_local(secs)
        .ok()
        .and_then(|d| d.format("%e %b %Y, %H:%M").ok())
        .map(|s| s.trim().to_owned())
        .unwrap_or_default()
}

fn kind(entry: &Entry) -> String {
    if entry.is_dir {
        return tr("Folder").to_owned();
    }
    gio::content_type_get_description(&crate::thumbs::content_type(&entry.name)).to_string()
}

fn size_text(bytes: u64, files: u64) -> String {
    let size = format::size(bytes);
    if files > 1 {
        format!("{size} · {}", fmt("{} files", &files.to_string()))
    } else {
        size
    }
}

/// What one of the three sets of permission bits allows, in words.
fn access(bits: u32) -> &'static str {
    match (bits & 0o4 != 0, bits & 0o2 != 0) {
        (true, true) => tr("Read and write"),
        (true, false) => tr("Read only"),
        (false, true) => tr("Write only"),
        (false, false) => tr("No access"),
    }
}

/// A heading inside a card.
fn part(ui: &mut Ui, look: &Look, title: &'static str) {
    ui.add_space(12.0);
    ui.label(
        RichText::new(tr(title))
            .font(look.strong(12.0))
            .color(look.quiet()),
    );
    ui.add_space(2.0);
}

/// A name and its value, the value at the right and cut where it does not fit.
fn fact(ui: &mut Ui, look: &Look, label: &str, value: &str) {
    forms::row(ui, look, label, |ui| {
        ui.add(
            egui::Label::new(RichText::new(value).color(look.quiet()))
                .truncate()
                .selectable(true),
        )
        .on_hover_text(value);
    });
}

/// The buttons at the foot: the main one last. `None` while neither was pressed.
fn answers(ui: &mut Ui, look: &Look, accept: &str, ready: bool) -> Option<bool> {
    let pressed = forms::foot(
        ui,
        look,
        forms::Buttons {
            accept,
            cancel: tr("Cancel"),
            delete: None,
        },
        ready,
    );
    if pressed.accept {
        Some(true)
    } else {
        pressed.cancel.then_some(false)
    }
}

fn close_button(ui: &mut Ui, look: &Look, close: &mut bool) {
    ui.add_space(14.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if creator::secondary_button(ui, &look.shared(), tr("Close"), true).clicked() {
            *close = true;
        }
    });
}

/// What the cards need to draw.
pub struct Cx<'a> {
    pub look: &'a Look,
    pub icons: &'a mut Icons,
    pub settings: Settings,
    pub clouds: &'a [archivador_core::cloud::Account],
    pub mounted: &'a dyn Fn(&archivador_core::cloud::Account) -> bool,
}

/// Draws the card. `done` gets what was asked; `true` when the card goes.
/// What a card's scrolling part leaves free at the right.
const SCROLLBAR: f32 = 14.0;

pub fn show(
    ctx: &Context,
    sheet_on: &mut Sheet,
    turn: u64,
    cx: &mut Cx,
    done: &mut Vec<Done>,
) -> bool {
    let id = Id::unique(("archivador-card", turn));
    let mut close = false;
    let width = match sheet_on {
        Sheet::Name(_) | Sheet::Server { .. } | Sheet::Mount(_) => 400.0,
        // Wide enough for a label and a control of three choices in Spanish.
        Sheet::Preferences => 580.0,
        _ => 440.0,
    };
    let left = sheet(ctx, cx.look, id, width, |ui| match sheet_on {
        Sheet::Name(name) => name_card(ui, cx.look, name, done, &mut close),
        Sheet::Server { text, fresh } => server_card(ui, cx.look, text, fresh, done, &mut close),
        Sheet::Mount(mount) => mount_card(ui, cx.look, mount, done, &mut close),
        Sheet::Properties(properties) => properties_card(ui, cx, properties, done, &mut close),
        Sheet::Customize(customize) => customize_card(ui, cx, customize, done, &mut close),
        Sheet::OpenWith(open) => open_with_card(ui, cx, open, done, &mut close),
        Sheet::Send(send) => send_card(ui, cx.look, send, done, &mut close),
        Sheet::Preferences => preferences_card(ui, cx, done, &mut close),
    });
    // Leaving the password question answers it, so the mount does not wait for ever.
    if left {
        close = true;
        if let Sheet::Mount(mount) = sheet_on {
            done.push(Done::Answer(mount.id, giothread::Reply::Cancel));
        }
    }
    if close {
        ctx.request_repaint();
    }
    close
}

fn name_card(ui: &mut Ui, look: &Look, name: &mut Name, done: &mut Vec<Done>, close: &mut bool) {
    let (title, accept) = match &name.naming {
        Naming::Folder(_) => ("New folder", "Create"),
        Naming::File(_) => ("New text file", "Create"),
        Naming::Rename(_) => ("Rename", "Rename"),
        Naming::Compress(..) => ("Compress", "Compress"),
    };
    heading(ui, look, tr(title));
    let field = forms::field(ui, look, &mut name.text, tr("Name"), 1);
    if std::mem::take(&mut name.fresh) {
        field.request_focus();
        // A file keeps its extension: only the name before it is selected.
        let keep_extension = match &name.naming {
            Naming::File(_) => true,
            Naming::Rename(path) => path.is_file(),
            Naming::Compress(..) => true,
            Naming::Folder(_) => false,
        };
        let end = name
            .text
            .rfind('.')
            .filter(|&dot| keep_extension && dot > 0)
            .map_or_else(
                || name.text.chars().count(),
                |dot| name.text[..dot].chars().count(),
            );
        let mut state =
            egui::text_edit::TextEditState::load(ui.ctx(), field.id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(end),
            )));
        state.store(ui.ctx(), field.id);
    }
    let valid = names::validate(&name.text).is_ok();
    let entered = forms::enter(ui, &field);
    match answers(ui, look, tr(accept), valid) {
        Some(false) => *close = true,
        pressed => {
            if valid && (pressed == Some(true) || entered) {
                done.push(Done::Named(name.naming.clone(), name.text.clone()));
                *close = true;
            }
        }
    }
}

fn server_card(
    ui: &mut Ui,
    look: &Look,
    text: &mut String,
    fresh: &mut bool,
    done: &mut Vec<Done>,
    close: &mut bool,
) {
    heading(ui, look, tr("Connect to a server"));
    ui.label(
        RichText::new(tr(
            "Type the address, like smb://server/share, sftp://host or ftp://host.",
        ))
        .color(look.quiet()),
    );
    ui.add_space(8.0);
    let field = forms::field(ui, look, text, "smb://server/share", 1);
    if std::mem::take(fresh) {
        field.request_focus();
    }
    let uri = servers::normalize(text);
    let entered = forms::enter(ui, &field);
    match answers(ui, look, tr("Connect"), uri.is_some()) {
        Some(false) => *close = true,
        pressed => {
            if let Some(uri) = uri {
                if pressed == Some(true) || entered {
                    done.push(Done::Server(uri));
                    *close = true;
                }
            }
        }
    }
}

/// A field whose text is shown as dots.
fn secret(ui: &mut Ui, look: &Look, text: &mut String, label: &str) -> egui::Response {
    let response = creator::field_frame(&look.shared())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .password(true)
                    .frame(egui::Frame::NONE)
                    .margin(egui::Margin::ZERO)
                    .hint_text(label)
                    .desired_width(f32::INFINITY),
            )
        })
        .inner;
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_label(label));
    response
}

fn mount_card(ui: &mut Ui, look: &Look, mount: &mut Mount, done: &mut Vec<Done>, close: &mut bool) {
    match &mount.ask {
        giothread::Ask::Question { message, choices } => {
            heading(ui, look, tr("Connect to a server"));
            ui.label(RichText::new(message.as_str()).color(look.quiet()));
            ui.add_space(12.0);
            for (at, choice) in choices.iter().enumerate() {
                if creator::secondary_button(ui, &look.shared(), choice, true).clicked() {
                    let choice = i32::try_from(at).unwrap_or(0);
                    done.push(Done::Answer(mount.id, giothread::Reply::Choice(choice)));
                    *close = true;
                }
            }
        }
        giothread::Ask::Password {
            message,
            need_user,
            need_domain,
            anonymous,
            ..
        } => {
            heading(ui, look, tr("Password needed"));
            ui.label(RichText::new(message.as_str()).color(look.quiet()));
            ui.add_space(8.0);
            if *anonymous {
                forms::row(ui, look, tr("Connect anonymously"), |ui| {
                    widgets::switch(ui, look, &mut mount.anonymous, tr("Connect anonymously"));
                });
            }
            let mut focus = std::mem::take(&mut mount.fresh);
            let mut last = None;
            if !mount.anonymous {
                if *need_user {
                    let field = forms::field(ui, look, &mut mount.user, tr("User"), 1);
                    if focus && mount.user.is_empty() {
                        field.request_focus();
                        focus = false;
                    }
                    ui.add_space(6.0);
                }
                if *need_domain {
                    forms::field(ui, look, &mut mount.domain, tr("Domain"), 1);
                    ui.add_space(6.0);
                }
                let field = secret(ui, look, &mut mount.password, tr("Password"));
                if focus {
                    field.request_focus();
                }
                last = Some(field);
                forms::row(ui, look, tr("Remember password"), |ui| {
                    widgets::switch(ui, look, &mut mount.remember, tr("Remember password"));
                });
            }
            let entered = last.is_some_and(|field| forms::enter(ui, &field));
            let pressed = answers(ui, look, tr("Connect"), true);
            if pressed == Some(false) {
                done.push(Done::Answer(mount.id, giothread::Reply::Cancel));
                *close = true;
            } else if pressed == Some(true) || entered {
                done.push(Done::Answer(
                    mount.id,
                    giothread::Reply::Password {
                        user: mount.user.clone(),
                        domain: mount.domain.clone(),
                        password: std::mem::take(&mut mount.password),
                        anonymous: mount.anonymous,
                        remember: mount.remember,
                    },
                ));
                *close = true;
            }
        }
    }
}

/// The big icon of a card: the file's own, or a picture of several.
fn head_icon(ui: &mut Ui, cx: &mut Cx, entries: &[Entry], side: f32) {
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
        match entries {
            [one] => {
                let pixels = (side * ui.ctx().pixels_per_point()) as u32;
                if let Some(texture) = cx.icons.entry(ui.ctx(), one, pixels) {
                    picture(ui, texture, rect, false);
                }
            }
            _ => widgets::icon(ui, rect.shrink(side / 5.0), "copy", cx.look.quiet()),
        }
    });
}

fn properties_card(
    ui: &mut Ui,
    cx: &mut Cx,
    properties: &mut Properties,
    done: &mut Vec<Done>,
    close: &mut bool,
) {
    if properties.total.is_none() {
        properties.total = properties.totals.try_recv().ok();
    }
    let look = cx.look;
    let entries = &properties.entries;
    let Some(first) = entries.first() else {
        *close = true;
        return;
    };
    let single = entries.len() == 1;
    heading(ui, look, tr("More information"));
    let height = ui.ctx().content_rect().height() * 0.7;
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height(height)
        .show(ui, |ui| {
            // Room for the scroll bar, which floats over the content.
            ui.set_max_width(ui.available_width() - SCROLLBAR);
            head_icon(ui, cx, entries, 80.0);
            let name = if single {
                first.name.clone()
            } else {
                items(entries.len())
            };
            let size = properties
                .total
                .map_or_else(|| tr("Calculating…").to_owned(), |(b, f)| size_text(b, f));
            ui.vertical_centered(|ui| {
                ui.add(egui::Label::new(RichText::new(name).font(look.strong(16.0))).wrap());
                let under = if single {
                    format!("{} · {size}", kind(first))
                } else {
                    size.clone()
                };
                ui.label(RichText::new(under).color(look.quiet()));
            });
            part(ui, look, "General");
            if single {
                fact(ui, look, tr("Type"), &kind(first));
            }
            fact(ui, look, tr("Size"), &size);
            let parent = first.path.parent();
            if let Some(dir) = parent.filter(|_| entries.iter().all(|e| e.path.parent() == parent))
            {
                let dir = dir.to_string_lossy().into_owned();
                forms::row(ui, look, tr("Location"), |ui| {
                    if widgets::icon_button(ui, look, "copy", tr("Copy location")).clicked() {
                        done.push(Done::Copy(dir.clone()));
                    }
                    ui.add(egui::Label::new(RichText::new(&dir).color(look.quiet())).truncate())
                        .on_hover_text(&dir);
                });
            }
            let Some(meta) = single.then(|| first.path.symlink_metadata().ok()).flatten() else {
                return;
            };
            part(ui, look, "Dates");
            fact(ui, look, tr("Modified"), &date(meta.mtime()));
            // Not every file system keeps the day a file was made.
            if let Some(made) = meta
                .created()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .and_then(|d| i64::try_from(d.as_secs()).ok())
            {
                fact(ui, look, tr("Created"), &date(made));
            }
            fact(ui, look, tr("Accessed"), &date(meta.atime()));
            part(ui, look, "Permissions");
            let mode = meta.permissions().mode();
            for (who, shift) in [("Owner", 6), ("Group", 3), ("Others", 0)] {
                fact(ui, look, tr(who), access(mode >> shift));
            }
            ui.label(RichText::new(format::permissions(mode)).color(look.faint()));
        });
    close_button(ui, look, close);
}

/// The folder's colour now, to ring its swatch.
fn customize_card(
    ui: &mut Ui,
    cx: &mut Cx,
    customize: &mut Customize,
    done: &mut Vec<Done>,
    close: &mut bool,
) {
    let look = cx.look;
    let path = customize.path.clone();
    let entry = Entry {
        name: path
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned()),
        path: path.clone(),
        is_dir: true,
        ..Default::default()
    };
    heading(ui, look, tr("Customize folder"));
    head_icon(ui, cx, std::slice::from_ref(&entry), 96.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(RichText::new(&entry.name).font(look.strong(15.0))).truncate());
    });
    ui.add_space(10.0);
    let current = Icons::color(&path).unwrap_or(Color::Teal);
    let mut applied = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for color in Color::ALL {
            let (rect, response) = ui.allocate_exact_size(vec2(42.0, 42.0), Sense::click());
            let label = tr(color.title());
            response.widget_info(|| {
                egui::WidgetInfo::selected(egui::Role::RadioButton, true, current == color, label)
            });
            if current == color || response.hovered() || response.has_focus() {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(10),
                    look.color(look.palette.control_bg_hover),
                );
            }
            let file = folders::icon(Kind::Plain, color, false);
            let pixels = (36.0 * ui.ctx().pixels_per_point()) as u32;
            if let Some(texture) = cx.icons.file(ui.ctx(), &file, pixels) {
                picture(
                    ui,
                    texture,
                    Rect::from_center_size(rect.center(), vec2(36.0, 36.0)),
                    false,
                );
            }
            if response.on_hover_text(label).clicked() {
                applied = Some(set_color(&path, color));
            }
        }
    });
    ui.add_space(10.0);
    let shared = look.shared();
    ui.horizontal(|ui| {
        if creator::secondary_button(ui, &shared, tr("Choose image…"), true).clicked() {
            done.push(Done::ChooseImage(path.clone()));
        }
        if creator::secondary_button(ui, &shared, tr("Reset"), true).clicked() {
            applied = Some(reset(&path));
        }
    });
    match applied {
        Some(Ok(())) => {
            customize.error = None;
            done.push(Done::Redraw);
        }
        Some(Err(error)) => customize.error = Some(error.to_string()),
        None => {}
    }
    if let Some(error) = &customize.error {
        ui.label(RichText::new(error).color(look.color(look.palette.status_danger_fg)));
    }
    close_button(ui, look, close);
}

fn open_with_card(
    ui: &mut Ui,
    cx: &mut Cx,
    open: &mut OpenWith,
    done: &mut Vec<Done>,
    close: &mut bool,
) {
    let look = cx.look;
    heading(ui, look, tr("Open With"));
    let Some(apps) = &open.apps else {
        ui.add(egui::Spinner::new());
        close_button(ui, look, close);
        return;
    };
    if apps.is_empty() {
        ui.label(RichText::new(tr("No applications found")).color(look.quiet()));
        close_button(ui, look, close);
        return;
    }
    let chosen = open
        .chosen
        .or_else(|| apps.iter().position(|a| a.default))
        .unwrap_or(0);
    let mut launch = None;
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .max_height(320.0)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.set_max_width(ui.available_width() - SCROLLBAR);
            for (title, recommended) in [("Recommended", true), ("Other applications", false)] {
                if !apps.iter().any(|a| a.recommended == recommended) {
                    continue;
                }
                part(ui, look, title);
                for (at, app) in apps.iter().enumerate() {
                    if app.recommended != recommended {
                        continue;
                    }
                    let note = if app.default { tr("Default") } else { "" };
                    let response = widgets::row(ui, look, "", &app.name, note, at == chosen);
                    let spot = Rect::from_center_size(
                        egui::pos2(response.rect.left() + 17.0, response.rect.center().y),
                        vec2(20.0, 20.0),
                    );
                    let pixels = (20.0 * ui.ctx().pixels_per_point()) as u32;
                    let drawn = app
                        .icon
                        .as_deref()
                        .and_then(|file| cx.icons.file(ui.ctx(), file, pixels));
                    match drawn {
                        Some(texture) => picture(ui, texture, spot, false),
                        None => widgets::icon(ui, spot.shrink(2.0), "package", look.quiet()),
                    }
                    if response.double_clicked() {
                        launch = Some(at);
                    } else if response.clicked() {
                        open.chosen = Some(at);
                    }
                }
            }
        });
    let enter = ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter));
    match answers(ui, look, tr("Open"), true) {
        Some(false) => *close = true,
        Some(true) => launch = Some(chosen),
        None if enter => launch = Some(chosen),
        None => {}
    }
    if let Some(app) = launch.and_then(|at| apps.get(at)) {
        done.push(Done::Launch(app.id.clone(), open.path.clone()));
        *close = true;
    }
}

fn send_card(ui: &mut Ui, look: &Look, send: &mut Send, done: &mut Vec<Done>, close: &mut bool) {
    heading(ui, look, tr("Send with LocalSend"));
    match &send.devices {
        None => {
            ui.add(egui::Spinner::new());
        }
        Some(None) => {
            ui.label(RichText::new(tr("LocalSend isn't running")).font(look.medium(13.5)));
            ui.label(RichText::new(tr("Switch LocalSend on in Settings.")).color(look.quiet()));
        }
        Some(Some(devices)) if devices.is_empty() => {
            ui.label(RichText::new(tr("No devices nearby")).font(look.medium(13.5)));
            ui.label(
                RichText::new(tr(
                    "Open LocalSend on the other device, or switch it on in Settings.",
                ))
                .color(look.quiet()),
            );
        }
        Some(Some(devices)) => {
            part(ui, look, "Nearby devices");
            for device in devices {
                if widgets::row(ui, look, "send", &device.label(), "", false).clicked() {
                    done.push(Done::SendTo(device.clone(), send.paths.clone()));
                    *close = true;
                }
            }
        }
    }
    close_button(ui, look, close);
}

fn preferences_card(ui: &mut Ui, cx: &mut Cx, done: &mut Vec<Done>, close: &mut bool) {
    let look = cx.look;
    let mut settings = cx.settings;
    ui.horizontal(|ui| {
        heading(ui, look, tr("Preferences"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if widgets::icon_button(ui, look, "close", tr("Close")).clicked() {
                *close = true;
            }
        });
    });
    part(ui, look, "Style");
    forms::row(ui, look, tr("Appearance"), |ui| {
        let mut chosen = match settings.appearance {
            Appearance::System => 0,
            Appearance::Light => 1,
            Appearance::Dark => 2,
        };
        let names = [tr("Follow the system"), tr("Light"), tr("Dark")];
        if widgets::segmented(ui, look, vec2(360.0, 30.0), &names, &mut chosen) {
            settings.appearance = [Appearance::System, Appearance::Light, Appearance::Dark][chosen];
        }
    });
    forms::row(ui, look, tr("Show files as"), |ui| {
        let mut chosen = match settings.view {
            View::List => 0,
            View::Grid => 1,
            View::Columns => 2,
        };
        let names = [tr("List"), tr("Grid"), tr("Columns")];
        if widgets::segmented(ui, look, vec2(360.0, 30.0), &names, &mut chosen) {
            settings.view = [View::List, View::Grid, View::Columns][chosen];
        }
    });
    part(ui, look, "Sidebar");
    forms::row(ui, look, tr("Show the file system"), |ui| {
        widgets::switch(
            ui,
            look,
            &mut settings.show_root,
            tr("Show the file system"),
        );
    });
    part(ui, look, "Cloud");
    for account in cx.clouds {
        let state = if (cx.mounted)(account) {
            tr("Connected")
        } else {
            tr("Not connected")
        };
        fact(
            ui,
            look,
            &format!("{} · {}", account.name, account.provider.title()),
            state,
        );
    }
    let words = if cx.clouds.is_empty() {
        tr("Set up a cloud account…")
    } else {
        tr("Add or manage accounts…")
    };
    if creator::secondary_button(ui, &look.shared(), words, true).clicked() {
        done.push(Done::CloudSettings);
    }
    if settings != cx.settings {
        done.push(Done::Settings(settings));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permission_bits_in_words() {
        assert_eq!(access(0o7), tr("Read and write"));
        assert_eq!(access(0o5), tr("Read only"));
        assert_eq!(access(0o2), tr("Write only"));
        assert_eq!(access(0o1), tr("No access"));
    }
}
