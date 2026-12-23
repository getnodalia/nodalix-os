//! Apps as cards, the button that installs, opens or updates one, and the few boxes around them.

use std::collections::HashMap;
use std::fmt::Debug;
use std::hash::Hash;

use nodalix_nui::theme::{focus_ring, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Color32, CornerRadius, Rect, Response, Role, Sense, TextureId, Ui,
    UiBuilder, WidgetInfo,
};
use nodalix_nui::{widgets, window};
use tienda_core::model::{App, Source};

use crate::app::{Command, Flathub, Progress};
use crate::i18n::tr;
use crate::pictures::Pictures;
use crate::service::{Change, SYSTEM};

/// A card's height and narrowest width, before the system's text size.
const CARD: f32 = 92.0;
const NARROWEST: f32 = 290.0;
/// The room the card's button takes.
const BUTTON: ui::Vec2 = vec2(92.0, 28.0);

/// What the button of an app offers.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Act {
    Nothing,
    Install,
    Open,
    Update,
    Waiting,
    Working(f32),
}

pub struct Cards<'a> {
    pub look: &'a Look,
    pub pictures: &'a mut Pictures,
    pub busy: &'a HashMap<String, Progress>,
    pub queued: Vec<String>,
    pub commands: &'a mut Vec<Command>,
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
fn cut(
    ui: &Ui,
    text: &str,
    font: ui::FontId,
    ink: Color32,
    width: f32,
    rows: usize,
) -> std::sync::Arc<ui::Galley> {
    let mut job = ui::text::LayoutJob::simple(text.to_owned(), font, ink, width);
    job.wrap.max_rows = rows;
    job.wrap.break_anywhere = rows == 1;
    ui.painter().layout_job(job)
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
        } else if app.installed {
            Act::Open
        } else {
            Act::Install
        }
    }

    pub fn label(app: &App, act: Act) -> &'static str {
        match act {
            Act::Install if app.source() == Source::Web => tr("Add"),
            Act::Install => tr("Install"),
            Act::Open => tr("Open"),
            Act::Update => tr("Update"),
            Act::Waiting => tr("Waiting"),
            Act::Working(_) => tr("Working…"),
            Act::Nothing => "",
        }
    }

    /// Draws the app's button in `rect`, or how far its change is.
    pub fn button(&mut self, ui: &mut Ui, rect: Rect, id: ui::Id, app: &App) {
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
            Act::Waiting => {
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    tr("Waiting"),
                    self.look.regular(12.5),
                    self.look.quiet(),
                );
            }
            Act::Install | Act::Open | Act::Update => {
                let label = Self::label(app, act);
                let spoken = format!("{label} {}", app.name);
                let filled = act != Act::Open;
                if pill(ui, self.look, rect, id, label, &spoken, filled).clicked() {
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

    fn card(&mut self, ui: &mut Ui, rect: Rect, app: &App) {
        let look = self.look;
        let id = ui.scope_id().with(("card", app.id.as_str()));
        let response = ui.interact(rect, id, Sense::click());
        let enabled = ui.is_enabled();
        response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &app.name));
        let lift = ui.ctx().animate_bool_responsive(
            id.with("lift"),
            ui.rect_contains_pointer(rect) || response.has_focus(),
        );
        let shown = rect.translate(vec2(0.0, -2.0 * lift));
        let corner = CornerRadius::same(14);
        if lift > 0.0 {
            let shadow = ui::Shadow {
                offset: [0, 6],
                blur: 18,
                spread: 0,
                color: look
                    .color(look.palette.elevation_overlay.color)
                    .gamma_multiply(0.45 * lift),
            };
            ui.painter().add(shadow.as_shape(shown, corner));
        }
        let painter = ui.painter();
        painter.rect_filled(shown, corner, look.color(look.palette.surface_overlay));
        painter.rect_filled(
            shown,
            corner,
            look.ink().gamma_multiply(0.025 + 0.02 * lift),
        );
        if response.has_focus() {
            painter.rect_stroke(shown, corner, focus_ring(look), ui::StrokeKind::Inside);
        }
        let side = 52.0;
        let icon = Rect::from_min_size(
            pos2(shown.left() + 14.0, shown.center().y - side / 2.0),
            vec2(side, side),
        );
        self.pictures.icon(ui, look, icon, app);

        let button = Rect::from_min_size(
            pos2(
                shown.right() - BUTTON.x - 12.0,
                shown.center().y - BUTTON.y / 2.0,
            ),
            BUTTON,
        );
        let left = icon.right() + 12.0;
        let width = (button.left() - 10.0 - left).max(40.0);
        let name = cut(ui, &app.name, look.medium(14.0), look.ink(), width, 1);
        let mut summary = app.summary.as_str();
        // An app of another maker says who it is from, so that it is not taken for ours.
        if summary.is_empty() {
            summary = app.developer();
        }
        let summary = cut(ui, summary, look.regular(12.0), look.quiet(), width, 2);
        let height = name.size().y + 2.0 + summary.size().y;
        let top = shown.center().y - height / 2.0;
        let second = top + name.size().y + 2.0;
        ui.painter().galley(pos2(left, top), name, look.ink());
        ui.painter()
            .galley(pos2(left, second), summary, look.quiet());

        self.button(ui, button, id.with("button"), app);
        if response.clicked() {
            self.commands.push(Command::Show(app.id.clone()));
        }
    }

    fn columns(ui: &Ui) -> usize {
        let room = ui.available_width();
        (((room + window::GAP) / (NARROWEST + window::GAP)) as usize).max(1)
    }

    fn row(&mut self, ui: &mut Ui, apps: &[&App], columns: usize) {
        let room = ui.available_width();
        let (line, _) = ui.allocate_exact_size(vec2(room, self.look.size(CARD)), Sense::hover());
        let width = (room - window::GAP * (columns - 1) as f32) / columns as f32;
        for (at, app) in apps.iter().enumerate() {
            let left = line.left() + at as f32 * (width + window::GAP);
            let rect = Rect::from_min_size(pos2(left, line.top()), vec2(width, line.height()));
            self.card(ui, rect, app);
        }
    }

    /// A few cards, as many columns as fit.
    pub fn grid(&mut self, ui: &mut Ui, apps: &[&App]) {
        let columns = Self::columns(ui);
        ui.spacing_mut().item_spacing.y = window::GAP;
        for chunk in apps.chunks(columns) {
            self.row(ui, chunk, columns);
        }
    }

    /// Any number of cards in a scrolled list; only the ones in sight are drawn.
    pub fn list(&mut self, ui: &mut Ui, salt: impl Hash + Debug, apps: &[&App], empty: &str) {
        if apps.is_empty() {
            let rect = ui.available_rect_before_wrap();
            widgets::empty(ui, self.look, rect, "package", empty);
            return;
        }
        let columns = Self::columns(ui);
        let height = self.look.size(CARD);
        ui.spacing_mut().item_spacing.y = window::GAP;
        ui::ScrollArea::vertical()
            .id_salt(salt)
            .auto_shrink(false)
            .show_rows(ui, height, apps.len().div_ceil(columns), |ui, rows| {
                clear_of_the_bar(ui);
                for row in rows {
                    let from = row * columns;
                    let to = (from + columns).min(apps.len());
                    self.row(ui, &apps[from..to], columns);
                }
            });
    }

    /// The heading of a group, with an optional link at its right.
    pub fn section(&mut self, ui: &mut Ui, title: &str, more: Option<&str>) -> bool {
        let mut clicked = false;
        ui.horizontal(|ui| {
            ui.label(
                ui::RichText::new(title)
                    .font(self.look.strong(16.0))
                    .color(self.look.ink()),
            );
            if let Some(more) = more {
                ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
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
        ui.add_space(6.0);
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
        let corner = CornerRadius::same(14);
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
                pill(ui, look, spot, id, label, label, true).clicked()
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

/// The scroll bar floats over the content: this leaves it its own strip.
pub fn clear_of_the_bar(ui: &mut Ui) {
    let width = ui.available_width() - 12.0;
    ui.set_max_width(width);
}

/// A round-ended button painted at a fixed place.
pub fn pill(
    ui: &mut Ui,
    look: &Look,
    rect: Rect,
    id: ui::Id,
    label: &str,
    spoken: &str,
    filled: bool,
) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    let enabled = ui.is_enabled();
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, spoken));
    let hover = ui
        .ctx()
        .animate_bool_responsive(id.with("hover"), response.hovered());
    let pressed = response.is_pointer_button_down_on();
    let corner = CornerRadius::same((rect.height() / 2.0) as u8);
    let (fill, ink) = if filled {
        let accent = look.color(look.palette.accent_default);
        let strength = if pressed { 0.8 } else { 1.0 - 0.1 * hover };
        (
            accent.gamma_multiply(strength),
            look.color(look.palette.text_on_accent),
        )
    } else {
        let strength = if pressed { 0.16 } else { 0.07 + 0.05 * hover };
        (look.ink().gamma_multiply(strength), look.ink())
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
