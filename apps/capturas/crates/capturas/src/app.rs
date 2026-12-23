//! The window: choose what to capture, or see what came out.

use std::path::{Path, PathBuf};
use std::process::Command as Process;
use std::sync::mpsc;
use std::time::Duration;

use capturas_core::{Mode, DELAYS};
use gio::prelude::*;
use nodalix_nui::dialogs::{Dialog, Dialogs};
use nodalix_nui::ndl::creator;
use nodalix_nui::theme::Look;
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Key, Modifiers, Rect, Sense, Ui, UiBuilder,
    ViewportCommand,
};
use nodalix_nui::widgets::{self, MenuLine};
use nodalix_nui::{accel, window, Screen, Shell};

use crate::i18n::{tr, SECTIONS};
use crate::shot::{self, AWAY, BACK, FAILED};

/// How long "Copied" stays on the button.
const COPIED: f64 = 1.8;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Command {
    Copy,
    Trash,
    Again,
    Shortcuts,
    About,
    Close,
}

const KEYS: &[(&str, Command)] = &[
    ("<Control>c", Command::Copy),
    ("Delete", Command::Trash),
    ("<Control>n", Command::Again),
    ("<Control>w", Command::Close),
];

/// The picture as the window holds it.
struct Picture {
    path: PathBuf,
    /// `None` while it is read, or if it cannot be.
    image: Option<ui::ColorImage>,
    texture: Option<ui::TextureHandle>,
}

pub struct Shot {
    /// Starts the process that takes the picture.
    take: Box<dyn Fn(Mode)>,
    /// Which of [`DELAYS`].
    pub delay: usize,
    /// What will be taken and when, in the input's clock.
    counting: Option<(Mode, Option<f64>, u32)>,
    pub message: String,
    picture: Option<Picture>,
    read: Option<mpsc::Receiver<Option<ui::ColorImage>>>,
    copied: Option<f64>,
    dialogs: Dialogs<()>,
}

fn read(path: &Path) -> Option<ui::ColorImage> {
    let pixels = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?
        .decode()
        .ok()?
        .into_rgba8();
    let size = [pixels.width() as usize, pixels.height() as usize];
    Some(ui::ColorImage::from_rgba_unmultiplied(
        size,
        pixels.as_raw(),
    ))
}

/// A folder as the window shows it: `~` for the home folder.
fn tidy(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_string(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

/// Opens the picture in Vista, or in whatever the system opens pictures with.
fn open_in_preview(path: &Path, shell: &Shell) {
    match Process::new("nodalix-vista").arg("--").arg(path).spawn() {
        Ok(mut child) => {
            // Reap it when it ends, so that it does not stay a zombie.
            std::thread::spawn(move || {
                let _ = child.wait();
            });
        }
        Err(_) => shell.desktop.open_uri(&gio::File::for_path(path).uri()),
    }
}

impl Shot {
    pub fn new(shell: &mut Shell) -> Self {
        let ctx = shell.ctx.clone();
        Self::with(Box::new(move |mode| {
            let flag = match mode {
                Mode::Screen => "--screen",
                Mode::Interactive => "--area",
            };
            shot::start(&[flag.to_string(), BACK.to_string()]);
            ctx.send_viewport_cmd(ViewportCommand::Close);
        }))
    }

    pub fn with(take: Box<dyn Fn(Mode)>) -> Self {
        Self {
            take,
            delay: 0,
            counting: None,
            message: String::new(),
            picture: None,
            read: None,
            copied: None,
            dialogs: Dialogs::default(),
        }
    }

    /// Whether the picture has been read, and can be copied.
    #[cfg(test)]
    pub fn read_done(&self) -> bool {
        self.picture.as_ref().is_some_and(|p| p.image.is_some())
    }

    pub fn shown(&self) -> Option<&Path> {
        self.picture.as_ref().map(|p| p.path.as_path())
    }

    fn show(&mut self, path: PathBuf, ctx: &ui::Context) {
        let (send, receive) = mpsc::channel();
        let (window, from) = (ctx.clone(), path.clone());
        // Reading a big picture takes long enough to be noticed.
        std::thread::spawn(move || {
            if send.send(read(&from)).is_ok() {
                window.request_repaint();
            }
        });
        self.read = Some(receive);
        self.picture = Some(Picture {
            path,
            image: None,
            texture: None,
        });
        self.message.clear();
        self.copied = None;
    }

    fn start_over(&mut self) {
        self.picture = None;
        self.read = None;
        self.message.clear();
        self.counting = None;
    }

    pub fn run(&mut self, ctx: &ui::Context, command: Command) {
        match command {
            Command::Copy => {
                if let Some(image) = self.picture.as_ref().and_then(|p| p.image.clone()) {
                    ctx.copy_image(image);
                    self.copied = Some(ctx.input(|i| i.time));
                }
            }
            Command::Trash => {
                let Some(path) = self.shown() else { return };
                match gio::File::for_path(path).trash(gio::Cancellable::NONE) {
                    Ok(()) => self.start_over(),
                    Err(error) => {
                        self.dialogs
                            .notice(tr("Move to trash"), error.message().to_string());
                    }
                }
            }
            Command::Again => self.start_over(),
            Command::Shortcuts => self.dialogs.present(Dialog::Shortcuts(SECTIONS)),
            Command::About => self.dialogs.present(Dialog::About {
                name: tr("Screenshot").into(),
                comments: tr("Take pictures of the screen, an area or a window.").into(),
                version: env!("CARGO_PKG_VERSION"),
                icon: "camera",
            }),
            Command::Close => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    pub fn ask(&mut self, mode: Mode) {
        if self.counting.is_none() {
            self.message.clear();
            self.counting = Some((mode, None, DELAYS.get(self.delay).copied().unwrap_or(0)));
        }
    }

    /// Counts down, then takes the picture. Returns the seconds still to go.
    fn count(&mut self, ui: &Ui) -> Option<u32> {
        let (mode, until, seconds) = self.counting?;
        let time = ui.input(|i| i.time);
        let until = until.unwrap_or(time + f64::from(seconds));
        self.counting = Some((mode, Some(until), seconds));
        let left = until - time;
        if left <= 0.0 {
            self.counting = None;
            (self.take)(mode);
            return None;
        }
        ui.ctx()
            .request_repaint_after(Duration::from_secs_f64(left % 1.0 + 0.001));
        Some(left.ceil() as u32)
    }

    fn start_page(&mut self, ui: &mut Ui, look: &Look, area: Rect) {
        let left = self.count(ui);
        let mut child = ui.new_child(UiBuilder::new().id_salt("start").max_rect(area));
        child.vertical_centered(|ui| {
            ui.add_space(((area.height() - 400.0) / 2.0).max(16.0));
            let (badge, _) = ui.allocate_exact_size(vec2(88.0, 88.0), Sense::hover());
            ui.painter().rect_filled(
                badge,
                CornerRadius::same(24),
                look.color(look.palette.accent_default),
            );
            if let Some(left) = left {
                ui.painter().text(
                    badge.center(),
                    Align2::CENTER_CENTER,
                    left,
                    look.strong(40.0),
                    Color32::WHITE,
                );
            } else {
                widgets::icon(ui, badge.shrink(22.0), "camera", Color32::WHITE);
            }
            ui.add_space(8.0);
            ui.label(
                ui::RichText::new(tr("Take a screenshot"))
                    .font(look.strong(22.0))
                    .color(look.ink()),
            );
            ui.label(
                ui::RichText::new(tr("Take pictures of the screen, an area or a window."))
                    .color(look.quiet()),
            );
            ui.add_space(12.0);
            let shared = look.shared();
            let ready = left.is_none();
            if creator::primary_button(ui, &shared, tr("Entire screen"), ready).clicked() {
                self.ask(Mode::Screen);
            }
            ui.add_space(4.0);
            if creator::secondary_button(ui, &shared, tr("Area or window…"), ready).clicked() {
                self.ask(Mode::Interactive);
            }
            ui.add_space(12.0);
            ui.label(
                ui::RichText::new(tr("Delay"))
                    .font(look.strong(12.0))
                    .color(look.quiet()),
            );
            self.delays(ui, look, ready);
            if !self.message.is_empty() {
                ui.add_space(8.0);
                let ink = look.color(look.palette.status_danger_fg);
                ui.label(ui::RichText::new(&self.message).color(ink));
            }
            ui.add_space(14.0);
            ui.label(
                ui::RichText::new(tr(
                    "Screenshots are kept in Pictures, in the Screenshots folder.",
                ))
                .font(look.regular(12.0))
                .color(look.faint()),
            );
        });
    }

    /// The waits to choose from, side by side.
    fn delays(&mut self, ui: &mut Ui, look: &Look, ready: bool) {
        let names = [
            tr("No delay"),
            tr("3 seconds"),
            tr("5 seconds"),
            tr("10 seconds"),
        ];
        let width = (ui.available_width() - 16.0).min(400.0);
        let (rect, _) = ui.allocate_exact_size(vec2(width, 32.0), Sense::hover());
        let round = CornerRadius::same(10);
        ui.painter()
            .rect_filled(rect, round, look.color(look.palette.surface_sunken));
        let each = width / names.len() as f32;
        let at =
            ui.ctx()
                .animate_value_with_time(ui.scope_id().with("delay"), self.delay as f32, 0.14);
        let chosen =
            Rect::from_min_size(rect.min + vec2(at * each, 0.0), vec2(each, rect.height()));
        ui.painter().rect_filled(
            chosen.shrink(3.0),
            CornerRadius::same(8),
            look.color(look.palette.surface_overlay),
        );
        for (index, name) in names.iter().enumerate() {
            let cell = Rect::from_min_size(
                pos2(rect.left() + each * index as f32, rect.top()),
                vec2(each, rect.height()),
            );
            let sense = if ready {
                Sense::click()
            } else {
                Sense::hover()
            };
            let response = ui.interact(cell, ui.scope_id().with(("delay", index)), sense);
            let on = self.delay == index;
            response
                .widget_info(|| ui::WidgetInfo::selected(ui::Role::RadioButton, ready, on, *name));
            ui.painter().text(
                cell.center(),
                Align2::CENTER_CENTER,
                name,
                look.medium(12.5),
                if on { look.ink() } else { look.quiet() },
            );
            if response.clicked() {
                self.delay = index;
            }
        }
    }

    fn done_page(&mut self, ui: &mut Ui, look: &Look, area: Rect, shell_actions: &mut Vec<Act>) {
        let time = ui.input(|i| i.time);
        let copied = self.copied.is_some_and(|since| time - since < COPIED);
        if copied {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(COPIED));
        }
        let Some(picture) = &mut self.picture else {
            return;
        };
        let inner = area.shrink(14.0);
        let frame = Rect::from_min_max(inner.min, pos2(inner.right(), inner.bottom() - 138.0));
        if picture.texture.is_none() {
            if let Some(image) = &picture.image {
                let options = ui::TextureOptions::LINEAR;
                picture.texture = Some(ui.ctx().load_texture("shot", image.clone(), options));
            }
        }
        if let Some(texture) = &picture.texture {
            let size = texture.size_vec2();
            let scale = (frame.width() / size.x)
                .min(frame.height() / size.y)
                .min(1.0);
            let shown = Rect::from_center_size(frame.center(), size * scale);
            let appear = ui
                .ctx()
                .animate_bool_responsive(ui::Id::unique(("shot", &picture.path)), true);
            ui::Image::new(texture)
                .corner_radius(CornerRadius::same(8))
                .tint(Color32::WHITE.gamma_multiply(appear))
                .alt_text(tr("Screenshot"))
                .paint_at(ui, shown);
        }
        let name = picture
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let folder = picture
            .path
            .parent()
            .map(|p| tidy(p, &glib::home_dir()))
            .unwrap_or_default();
        let ready = picture.image.is_some();
        let below = Rect::from_min_max(pos2(inner.left(), frame.bottom() + 8.0), inner.max);
        let mut child = ui.new_child(UiBuilder::new().id_salt("result").max_rect(below));
        child.vertical_centered(|ui| {
            ui.add(
                ui::Label::new(
                    ui::RichText::new(name)
                        .font(look.strong(13.5))
                        .color(look.ink()),
                )
                .truncate(),
            );
            ui.add(
                ui::Label::new(
                    ui::RichText::new(format!("{} {folder}", tr("Saved in"))).color(look.quiet()),
                )
                .truncate(),
            );
            ui.add_space(6.0);
            let shared = look.shared();
            row(ui, "actions", |ui| {
                let copy = if copied { tr("Copied") } else { tr("Copy") };
                if creator::secondary_button(ui, &shared, copy, ready).clicked() {
                    shell_actions.push(Act::Run(Command::Copy));
                }
                if creator::secondary_button(ui, &shared, tr("Open in Preview"), true).clicked() {
                    shell_actions.push(Act::Preview);
                }
            });
            ui.add_space(4.0);
            row(ui, "files", |ui| {
                if creator::secondary_button(ui, &shared, tr("Show in folder"), true).clicked() {
                    shell_actions.push(Act::Reveal);
                }
                if creator::secondary_button(ui, &shared, tr("Move to trash"), true).clicked() {
                    shell_actions.push(Act::Run(Command::Trash));
                }
                if creator::primary_button(ui, &shared, tr("New screenshot"), true).clicked() {
                    shell_actions.push(Act::Run(Command::Again));
                }
            });
        });
    }
}

/// Buttons side by side, in the middle of the line.
fn row(ui: &mut Ui, salt: &str, buttons: impl FnOnce(&mut Ui)) {
    // Its width is known from the frame before.
    let id = ui.scope_id().with(salt);
    let width = ui.data(|d| d.get_temp::<f32>(id)).unwrap_or(0.0);
    let margin = ((ui.available_width() - width) / 2.0).max(0.0);
    let used = ui
        .horizontal(|ui| {
            ui.add_space(margin);
            let start = ui.cursor().left();
            buttons(ui);
            ui.min_rect().right() - start
        })
        .inner;
    if (used - width).abs() > 0.5 {
        ui.data_mut(|d| d.insert_temp(id, used));
        ui.ctx().request_repaint();
    }
}

enum Act {
    Run(Command),
    Preview,
    Reveal,
}

impl Screen for Shot {
    fn ui(&mut self, ui: &mut Ui, shell: &mut Shell) {
        if let Some(image) = self.read.as_ref().and_then(|r| r.try_recv().ok()) {
            self.read = None;
            if let Some(picture) = &mut self.picture {
                picture.image = image;
            }
        }
        let ctx = ui.ctx().clone();
        if !self.dialogs.is_open() {
            if let Some(command) = accel::first(&ctx, KEYS) {
                self.run(&ctx, command);
            }
            // egui turns Ctrl+C into a copy event of its own.
            let copy = ui.input(|i| i.events.iter().any(|e| matches!(e, ui::Event::Copy)));
            if copy {
                self.run(&ctx, Command::Copy);
            }
            if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                self.counting = None;
            }
        }
        let look = &shell.look;
        let (header, content) = window::frame(ui, look);
        let spanish = nodalix_base::spanish();
        let menu = [vec![
            MenuLine {
                icon: "keyboard",
                label: tr("Keyboard shortcuts"),
                shortcut: accel::label("", spanish),
                action: Command::Shortcuts,
            },
            MenuLine {
                icon: "info",
                label: tr("About"),
                shortcut: accel::label("", spanish),
                action: Command::About,
            },
        ]];
        let mut chosen = None;
        window::header(
            ui,
            look,
            header,
            tr("Screenshot"),
            "",
            |_| {},
            |ui| {
                chosen = widgets::menu_button(ui, look, "more-horizontal", tr("Menu"), &menu);
            },
        );
        if let Some(command) = chosen {
            self.run(&ctx, command);
        }
        window::island(ui, look, content);
        let mut acts = Vec::new();
        if self.picture.is_some() {
            self.done_page(ui, look, content, &mut acts);
        } else {
            self.start_page(ui, look, content);
        }
        window::edges(ui);
        for act in acts {
            match act {
                Act::Run(command) => self.run(&ctx, command),
                Act::Preview => {
                    if let Some(path) = self.shown() {
                        open_in_preview(path, shell);
                    }
                }
                Act::Reveal => {
                    if let Some(path) = self.shown() {
                        shell.desktop.reveal(path);
                    }
                }
            }
        }
        self.dialogs.show(&ctx, &shell.look, tr);
    }

    fn open(&mut self, arguments: &[String], shell: &mut Shell) {
        for argument in arguments {
            // Flags reach the window with a folder in front of them.
            let name = Path::new(argument)
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
            if name == AWAY {
                shell.ctx.send_viewport_cmd(ViewportCommand::Close);
            } else if let Some(reason) = name.strip_prefix(FAILED) {
                self.start_over();
                let reason = reason.trim_start_matches('=').trim();
                self.message = match reason {
                    "save" => tr("The screenshot could not be saved.").to_string(),
                    "" => tr("The screenshot could not be taken.").to_string(),
                    reason => format!("{}\n{reason}", tr("The screenshot could not be taken.")),
                };
            } else if Path::new(argument).is_file() {
                self.show(PathBuf::from(argument), &shell.ctx);
            }
        }
    }

    fn title(&self) -> String {
        tr("Screenshot").to_string()
    }
}
