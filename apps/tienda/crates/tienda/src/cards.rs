//! Apps as rows of a list, the button that installs, opens or updates one, and the few boxes
//! around them.

use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use nodalix_nui::ndl::Palette;
use nodalix_nui::theme::{focus_ring, row_fill, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, FontFamily, FontId, Rect, Response, Role,
    Sense, TextureId, Ui, UiBuilder, WidgetInfo,
};
use nodalix_nui::widgets;
use tienda_core::model::{App, Icon, Source};

use crate::app::{Command, Flathub, Progress};
use crate::i18n::tr;
use crate::pictures::Pictures;
use crate::service::{Change, SYSTEM};

/// A row's height and narrowest width, before the system's text size.
const ROW: f32 = 68.0;
const NARROWEST: f32 = 340.0;
/// The room the row's button takes.
pub const BUTTON: ui::Vec2 = vec2(96.0, 28.0);
/// The room of a command on the terminal's pages.
const CHIP: f32 = 128.0;
/// Between the two columns of a list.
const GUTTER: f32 = 24.0;

/// What the button of an app offers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Nothing,
    Install,
    Open,
    /// There, and with nothing to open: a program for the terminal.
    Installed,
    Update,
    /// Nothing has been published to install yet.
    Soon,
    Waiting,
    Working(f32),
}

pub struct Cards<'a> {
    pub external: &'a crate::launcher::Copies,
    pub look: &'a Look,
    pub pictures: &'a mut Pictures,
    pub busy: &'a HashMap<String, Progress>,
    pub queued: Vec<String>,
    pub commands: &'a mut Vec<Command>,
    /// Terminal programs show the command itself where an icon would be.
    pub chips: bool,
}

/// How a change under way is called.
pub fn doing(progress: &Progress) -> &'static str {
    match progress.change {
        Change::Install => tr("Installing…"),
        Change::Update => tr("Updating…"),
        Change::Remove => tr("Removing…"),
    }
}

/// Text on one line, or `rows` of them, cut with an ellipsis.
pub fn cut(
    ui: &Ui,
    text: &str,
    font: FontId,
    ink: Color32,
    width: f32,
    rows: usize,
) -> std::sync::Arc<ui::Galley> {
    let mut job = ui::text::LayoutJob::simple(text.to_owned(), font, ink, width);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    ui.painter().layout_job(job)
}

/// The font commands are written in.
pub fn mono(look: &Look, points: f32) -> FontId {
    FontId::new(look.size(points), FontFamily::Monospace)
}

impl Cards<'_> {
    pub fn act(&self, app: &App) -> Act {
        if let Some(progress) = self.busy.get(&app.id) {
            Act::Working(progress.fraction)
        } else if self.queued.contains(&app.id) {
            Act::Waiting
        } else if app.installed && app.update {
            Act::Update
        } else if app.source() == Source::System {
            Act::Nothing
        } else if app.installed && !app.command.is_empty() {
            Act::Installed
        } else if app.installed {
            Act::Open
        } else if app.unpublished {
            Act::Soon
        } else {
            Act::Install
        }
    }

    pub fn label(app: &App, act: Act) -> &'static str {
        match act {
            Act::Install if app.source() == Source::Web => tr("Add"),
            Act::Install => tr("Install"),
            Act::Open => tr("Open"),
            Act::Installed => tr("Already installed"),
            Act::Update => tr("Update"),
            Act::Soon => tr("Coming soon"),
            Act::Waiting => tr("Waiting"),
            Act::Working(_) => tr("Working…"),
            Act::Nothing => "",
        }
    }

    /// Draws the app's button in `rect`, or how far its change is.
    pub fn button(&mut self, ui: &mut Ui, rect: Rect, id: ui::Id, app: &App) {
        let palette = self.look.palette;
        self.button_in(ui, rect, id, app, &palette, false);
    }

    /// The button in the colours of `palette`; `strong` fills "Install" with the accent.
    pub fn button_in(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        id: ui::Id,
        app: &App,
        palette: &Palette,
        strong: bool,
    ) {
        let act = self.act(app);
        match act {
            Act::Nothing => {}
            Act::Working(fraction) => {
                let said = self.busy.get(&app.id).map_or(tr("Working…"), doing);
                progress(
                    ui,
                    self.look,
                    rect,
                    id,
                    fraction,
                    &format!("{said} {}", app.name),
                );
            }
            Act::Waiting | Act::Installed | Act::Soon => {
                let label = Self::label(app, act);
                let text = cut(
                    ui,
                    label,
                    self.look.regular(12.5),
                    self.look.quiet(),
                    rect.width(),
                    1,
                );
                let at = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
                ui.painter().galley(at.min, text, self.look.quiet());
                ui.interact(rect, id, Sense::hover()).widget_info(|| {
                    WidgetInfo::labeled(Role::Label, true, format!("{label}: {}", app.name))
                });
            }
            Act::Install | Act::Open | Act::Update => {
                let label = Self::label(app, act);
                let spoken = format!("{label} {}", app.name);
                let tone = if act == Act::Open {
                    Tone::Quiet
                } else if strong || act == Act::Update {
                    Tone::Filled
                } else {
                    Tone::Tinted
                };
                if pill(ui, self.look, rect, id, label, &spoken, tone, palette).clicked() {
                    let id = app.id.clone();
                    self.commands.push(match act {
                        Act::Open => Command::Launch(id),
                        Act::Update => Command::Update(id),
                        _ => Command::Get(id),
                    });
                }
            }
        }
    }

    /// One app in a list: what it is on the left, what can be done on the right.
    fn line(&mut self, ui: &mut Ui, rect: Rect, app: &App, rule: bool) {
        let look = self.look;
        let id = ui.scope_id().with(("row", app.id.as_str()));
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &app.name));
        let hover = ui.ctx().animate_bool_responsive(
            id.with("hover"),
            ui.rect_contains_pointer(rect) || response.has_focus(),
        );
        let corner = CornerRadius::same(10);
        if hover > 0.0 {
            ui.painter()
                .rect_filled(rect, corner, row_fill(look, hover, false));
        }
        if response.has_focus() {
            ui.painter()
                .rect_stroke(rect, corner, focus_ring(look), ui::StrokeKind::Inside);
        }
        let chip = self.chips && !app.command.is_empty() && app.icon == Icon::None;
        let side = look.size(44.0);
        let size = if chip {
            vec2(look.size(CHIP), look.size(30.0))
        } else {
            vec2(side, side)
        };
        let icon = Rect::from_min_size(
            pos2(rect.left() + 8.0, rect.center().y - size.y / 2.0),
            size,
        );
        let left = icon.right() + 14.0;
        if rule && hover == 0.0 {
            ui.painter().hline(
                left..=rect.right() - 8.0,
                rect.bottom(),
                (1.0, look.ink().gamma_multiply(0.07)),
            );
        }
        if chip {
            command(ui, look, icon, &app.command, 12.0);
        } else {
            self.pictures.icon(ui, look, icon, app);
        }

        let button = Rect::from_min_size(
            pos2(
                rect.right() - BUTTON.x - 8.0,
                rect.center().y - BUTTON.y / 2.0,
            ),
            BUTTON,
        );
        let width = (button.left() - 12.0 - left).max(40.0);
        let name = cut(ui, &app.name, look.medium(14.0), look.ink(), width, 1);
        let mut summary = app.summary.as_str();
        // An app of another maker says who it is from, so that it is not taken for ours.
        if summary.is_empty() {
            summary = app.developer();
        }
        let summary = cut(ui, summary, look.regular(12.0), look.quiet(), width, 2);
        let height = name.size().y + 2.0 + summary.size().y;
        let top = rect.center().y - height / 2.0;
        let second = top + name.size().y + 2.0;
        ui.painter().galley(pos2(left, top), name, look.ink());
        ui.painter()
            .galley(pos2(left, second), summary, look.quiet());

        self.button(ui, button, id.with("button"), app);
        if response.clicked() {
            self.commands.push(Command::Show(app.id.clone()));
        }
    }

    fn columns(&self, ui: &Ui) -> usize {
        if self.chips {
            // Read down the commands, one program to a line.
            return 1;
        }
        let room = ui.available_width();
        (((room + GUTTER) / (NARROWEST + GUTTER)) as usize).clamp(1, 2)
    }

    fn row(&mut self, ui: &mut Ui, apps: &[&App], columns: usize, rule: bool) {
        let room = ui.available_width();
        let (line, _) = ui.allocate_exact_size(vec2(room, self.look.size(ROW)), Sense::hover());
        let width = (room - GUTTER * (columns - 1) as f32) / columns as f32;
        for (at, app) in apps.iter().enumerate() {
            let left = line.left() + at as f32 * (width + GUTTER);
            let rect = Rect::from_min_size(pos2(left, line.top()), vec2(width, line.height()));
            self.line(ui, rect, app, rule);
        }
    }

    /// A few apps, in as many columns as fit, up to two.
    pub fn grid(&mut self, ui: &mut Ui, apps: &[&App]) {
        let columns = self.columns(ui);
        ui.spacing_mut().item_spacing.y = 1.0;
        let rows = apps.len().div_ceil(columns);
        for (at, chunk) in apps.chunks(columns).enumerate() {
            self.row(ui, chunk, columns, at + 1 < rows);
        }
    }

    /// Any number of apps in a scrolled list; only the ones in sight are drawn.
    pub fn list(&mut self, ui: &mut Ui, salt: impl Hash + Debug, apps: &[&App], empty: &str) {
        if apps.is_empty() {
            let rect = ui.available_rect_before_wrap();
            widgets::empty(ui, self.look, rect, "package", empty);
            return;
        }
        let columns = self.columns(ui);
        let height = self.look.size(ROW);
        ui.spacing_mut().item_spacing.y = 1.0;
        let total = apps.len().div_ceil(columns);
        ui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink(false)
            .show_rows(ui, height, total, |ui, rows| {
                clear_of_the_bar(ui);
                for row in rows {
                    let from = row * columns;
                    let to = (from + columns).min(apps.len());
                    self.row(ui, &apps[from..to], columns, row + 1 < total);
                }
            });
    }

    /// The heading of a group, with an optional link at its right.
    pub fn section(&mut self, ui: &mut Ui, title: &str, more: Option<&str>) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            ui.label(
                ui::RichText::new(title)
                    .font(self.look.strong(17.0))
                    .color(self.look.ink()),
            );
            if let Some(more) = more {
                ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                    ui.add_space(8.0);
                    let spoken = format!("{more}: {title}");
                    let response = ui.add(
                        ui::Label::new(
                            ui::RichText::new(more)
                                .font(self.look.medium(12.5))
                                .color(self.look.color(self.look.palette.accent_default)),
                        )
                        .sense(Sense::click()),
                    );
                    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, &spoken));
                    clicked = response.clicked();
                });
            }
        });
        ui.add_space(4.0);
        clicked
    }

    pub fn flathub_banner(&mut self, ui: &mut Ui, state: Flathub) {
        let waiting = state == Flathub::SettingUp;
        if self.banner(
            ui,
            tr("Thousands of apps from Flathub"),
            tr("Turn on Flathub to find and install them. It is added only for your account."),
            if waiting {
                None
            } else {
                Some(tr("Turn on Flathub"))
            },
            tr("Turning on Flathub…"),
            "flathub",
        ) {
            self.commands.push(Command::SetUpFlathub);
        }
    }

    /// A box that says something about the system and has one button. `true` when pressed.
    pub fn notice(&mut self, ui: &mut Ui, id: &str, title: &str, text: &str, button: &str) -> bool {
        let busy = self.busy.get(id);
        let waiting = self.queued.iter().any(|q| q == id);
        let said = match busy {
            Some(progress) if !progress.message.is_empty() => progress.message.clone(),
            Some(progress) => doing(progress).to_string(),
            None if waiting => tr("Waiting").to_string(),
            None => String::new(),
        };
        let button = (busy.is_none() && !waiting).then_some(button);
        let spoken = if id == SYSTEM { "system" } else { id };
        self.banner(ui, title, text, button, &said, spoken)
    }

    fn banner(
        &mut self,
        ui: &mut Ui,
        title: &str,
        text: &str,
        button: Option<&str>,
        instead: &str,
        salt: &str,
    ) -> bool {
        let look = self.look;
        let room = ui.available_width();
        let width = (room - 220.0).max(160.0);
        let heading = cut(ui, title, look.strong(14.0), look.ink(), width, 2);
        let body = cut(ui, text, look.regular(12.5), look.quiet(), width, 3);
        let height = heading.size().y + body.size().y + 28.0;
        let (rect, _) = ui.allocate_exact_size(vec2(room, height), Sense::hover());
        let corner = CornerRadius::same(12);
        ui.painter()
            .rect_filled(rect, corner, look.color(look.palette.surface_sunken));
        let at = rect.min + vec2(16.0, 13.0);
        let second = at.y + heading.size().y + 2.0;
        ui.painter().galley(at, heading, look.ink());
        ui.painter().galley(pos2(at.x, second), body, look.quiet());
        ui.interact(rect, ui.scope_id().with(("banner", salt)), Sense::hover())
            .widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
        let spot = Rect::from_min_size(
            pos2(rect.right() - 176.0, rect.center().y - 15.0),
            vec2(160.0, 30.0),
        );
        match button {
            Some(label) => {
                let id = ui.scope_id().with(("banner-button", salt));
                let palette = look.palette;
                pill(ui, look, spot, id, label, label, Tone::Filled, &palette).clicked()
            }
            None => {
                let line = cut(
                    ui,
                    instead,
                    look.regular(12.5),
                    look.quiet(),
                    spot.width(),
                    2,
                );
                let at = Align2::CENTER_CENTER.anchor_size(spot.center(), line.size());
                ui.painter().galley(at.min, line, look.quiet());
                false
            }
        }
    }
}

/// A command as it is typed, after the prompt.
pub fn command(ui: &Ui, look: &Look, rect: Rect, text: &str, points: f32) {
    ui.painter()
        .rect_filled(rect, CornerRadius::same(8), look.ink().gamma_multiply(0.06));
    let mut job = ui::text::LayoutJob::default();
    let font = mono(look, points);
    let part = |ink| ui::TextFormat::simple(font.clone(), ink);
    job.append("$ ", 0.0, part(look.faint()));
    job.append(text, 0.0, part(look.ink()));
    job.wrap = ui::text::TextWrapping::truncate_at_width(rect.width() - 16.0);
    let line = ui.painter().layout_job(job);
    let at = pos2(rect.left() + 10.0, rect.center().y - line.size().y / 2.0);
    ui.painter().galley(at, line, look.ink());
}

/// The scroll bar floats over the content: this leaves it its own strip.
pub fn clear_of_the_bar(ui: &mut Ui) {
    let width = ui.available_width() - 12.0;
    ui.set_max_width(width);
}

/// How much a button calls for attention.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// The accent, solid: the one thing to do here.
    Filled,
    /// The accent's text on a soft ground: one of many in a list.
    Tinted,
    Quiet,
}

/// A round-ended button painted at a fixed place.
#[allow(clippy::too_many_arguments)]
pub fn pill(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id: ui::Id,
    label: &str,
    spoken: &str,
    tone: Tone,
    palette: &Palette,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, spoken));
    let hover = ui
        .ctx()
        .animate_bool_responsive(id.with("hover"), response.hovered());
    let pressed = response.is_pointer_button_down_on();
    let corner = CornerRadius::same((rect.height() / 2.0) as u8);
    let accent = look.color(palette.accent_default);
    let (fill, ink) = match tone {
        Tone::Filled => {
            let strength = if pressed { 0.8 } else { 1.0 - 0.1 * hover };
            (
                accent.gamma_multiply(strength),
                look.color(palette.text_on_accent),
            )
        }
        Tone::Tinted => {
            let strength = if pressed { 0.2 } else { 0.1 + 0.06 * hover };
            (
                accent.gamma_multiply(strength),
                look.color(palette.accent_text),
            )
        }
        Tone::Quiet => {
            let strength = if pressed { 0.16 } else { 0.07 + 0.05 * hover };
            (look.ink().gamma_multiply(strength), look.ink())
        }
    };
    ui.painter().rect_filled(rect, corner, fill);
    if response.has_focus() {
        ui.painter()
            .rect_stroke(rect, corner, focus_ring(look), ui::StrokeKind::Outside);
    }
    let text = cut(ui, label, look.medium(12.5), ink, rect.width() - 12.0, 1);
    let at = Align2::CENTER_CENTER.anchor_size(rect.center(), text.size());
    ui.painter().galley(at.min, text, ink);
    response
}

/// A thin bar: how far, or moving when that cannot be told.
fn progress(ui: &mut Ui, look: &Look, rect: Rect, id: ui::Id, fraction: f32, spoken: &str) {
    ui.interact(rect, id, Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::ProgressIndicator, true, spoken));
    let track = Rect::from_center_size(rect.center(), vec2(rect.width() - 8.0, 5.0));
    let corner = CornerRadius::same(3);
    ui.painter()
        .rect_filled(track, corner, look.ink().gamma_multiply(0.1));
    let accent = look.color(look.palette.accent_default);
    let done = if fraction >= 0.0 {
        let to = ui
            .ctx()
            .animate_value_with_time(id.with("done"), fraction.min(1.0), 0.3);
        Rect::from_min_size(track.min, vec2(track.width() * to, track.height()))
    } else if look.system.reduced_motion {
        track.shrink2(vec2(track.width() * 0.3, 0.0))
    } else {
        ui.ctx().request_repaint();
        let phase = (ui.input(|i| i.time) * 0.8).fract() as f32;
        let part = track.width() * 0.35;
        let left = track.left() - part + (track.width() + part) * phase;
        Rect::from_min_size(pos2(left, track.top()), vec2(part, track.height())).intersect(track)
    };
    ui.painter().rect_filled(done, corner, accent);
}

/// Something that went wrong with a source, above the content. `true` when dismissed.
pub fn trouble(ui: &mut Ui, look: &Look, rect: Rect, text: &str) -> bool {
    let danger = look.color(look.palette.status_danger_fg);
    ui.painter()
        .rect_filled(rect, CornerRadius::same(10), danger.gamma_multiply(0.12));
    let line = cut(
        ui,
        text,
        look.regular(12.5),
        look.ink(),
        rect.width() - 56.0,
        1,
    );
    let at = pos2(rect.left() + 12.0, rect.center().y - line.size().y / 2.0);
    ui.painter().galley(at, line, look.ink());
    ui.interact(rect, ui.scope_id().with("trouble"), Sense::hover())
        .widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    let mut end = ui.new_child(UiBuilder::new().id_salt("trouble-close").max_rect(
        Rect::from_min_size(pos2(rect.right() - 36.0, rect.top()), vec2(34.0, 34.0)),
    ));
    widgets::icon_button(&mut end, look, "close", tr("Dismiss")).clicked()
}

/// A picture, or the quiet box it will take.
pub fn picture(ui: &Ui, look: &Look, rect: Rect, texture: Option<TextureId>) {
    match texture {
        Some(texture) => {
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            ui.painter().image(texture, rect, uv, Color32::WHITE);
        }
        None => {
            ui.painter().rect_filled(
                rect,
                CornerRadius::same(10),
                look.color(look.palette.surface_sunken),
            );
            let glyph = Rect::from_center_size(rect.center(), vec2(28.0, 28.0));
            widgets::icon(ui, glyph, "image", look.faint());
        }
    }
}

/// A line of the accent's colour that does something. `true` when clicked.
pub fn link(ui: &mut Ui, look: &Look, text: &str) -> bool {
    let response = ui.add(
        ui::Label::new(
            ui::RichText::new(text)
                .font(look.medium(13.0))
                .color(look.color(look.palette.accent_default)),
        )
        .sense(Sense::click()),
    );
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, text));
    response.clicked()
}
