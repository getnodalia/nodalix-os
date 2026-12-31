// SPDX-License-Identifier: GPL-3.0-or-later
//! What quick settings looks like: a card under the right end of the bar.

use egui::{
    Align2, CursorIcon, Event, FontId, Key, Modifiers, Rect, Response, Sense, Stroke, Ui, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use nodalia_theme::{
    Palette,
    for_egui::color,
    slider::{Capsule, Slider},
};

use nodalix_shell::{secret::Entry, signs, theme};

use crate::{
    mixer::{App, Change, Route, Sink, Stream, Target},
    sound::Device,
    system::{Action, List, Power, Secret, Status, next_profile, wifi},
};

const WIDTH: f32 = 360.0;
const MARGIN: f32 = 8.0;
const PAD: f32 = 16.0;
const ROW: f32 = 36.0;
const GAP: f32 = 8.0;
const TILE: f32 = 52.0;
/// The arrow at the end of a switch that has a list behind it.
const ARROW: f32 = 40.0;
/// Keep at least 104 px for the switch beside the settings arrow.
const SPLIT_WIDTH: f32 = 104.0 + GAP / 2.0 + ARROW;
const LINE: f32 = 34.0;
/// The most networks listed; the rest are in Settings.
const MOST: usize = 6;
/// The lowest the screen's light goes, so that it is never left black.
const DARKEST: f32 = 0.05;

/// What choosing one of a list asks for.
type Choose = fn(u32) -> Action;

enum TileIcon {
    Symbol(signs::Symbol),
    Mosaic,
}

impl From<signs::Symbol> for TileIcon {
    fn from(icon: signs::Symbol) -> Self {
        Self::Symbol(icon)
    }
}

/// The things that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Mute,
    Microphone(u32),
    AppMute(Stream),
    AppVolume(Stream),
    AppOutput(Stream),
    Destination(Stream, u32),
    Volume,
    Light,
    KeyboardToggle,
    KeyboardLight,
    Wifi,
    Bluetooth,
    Sharing,
    Send,
    Dark,
    Quiet,
    Mosaic,
    Multitasking,
    Profile,
    Settings,
    Power,
    Item(Power),
    /// The arrows that open the lists.
    Sound,
    Networks,
    Devices,
    /// A line of the open list, and the one that leads to Settings.
    Row(usize),
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    Act(Action),
}

#[derive(Default)]
pub struct View {
    /// Painted menu and the full area that dismisses it on an outside click.
    pub card: Option<(Rect, Rect)>,
    /// A nested compositor must not open the host session's multitasking settings.
    native_multitasking: bool,
    /// The list of ways to stop is open.
    stopping: bool,
    /// Which of them has had its first press.
    armed: Option<Power>,
    microphone: nodalix_shell::level::Meter,
    /// The list that is open.
    open: Option<List>,
    /// Close this chooser if either end of the pending gesture changes.
    choosing: Option<(Target, Vec<Sink>)>,
    /// The network whose password is being written.
    writing: Option<(String, Entry)>,
    /// Bring the password field into view once, without fighting later scrolls.
    reveal_password: bool,
    /// The network that last would not have us, so as to ask again only once.
    refused: Option<String>,
    /// Where each thing was on the last frame.
    pub spots: Vec<(Spot, Rect)>,
}

impl View {
    pub fn initial(sound: bool) -> Self {
        Self {
            open: sound.then_some(List::Sound),
            native_multitasking: nodalix_shell::native_session(),
            ..Self::default()
        }
    }

    pub fn sound_open(&self) -> bool {
        self.open == Some(List::Sound)
    }

    fn spot(&mut self, ui: &Ui, spot: Spot, area: Rect, sense: Sense) -> Response {
        self.spots.push((spot, area));
        ui.interact(area, ui.scope_id().with(format!("{spot:?}")), sense)
            .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A round button of the top row.
    fn round(&mut self, ui: &Ui, palette: &Palette, spot: Spot, area: Rect, on: bool) -> bool {
        let response = self.spot(ui, spot, area, Sense::click());
        let response = if spot == Spot::KeyboardToggle {
            response.on_hover_text(if on {
                "Apagar luz del teclado"
            } else {
                "Encender luz del teclado"
            })
        } else {
            response
        };
        let emphasis = theme::emphasis(ui.ctx(), response.id, on || response.hovered());
        let fill =
            color(palette.control_bg).lerp_to_gamma(color(palette.control_bg_hover), emphasis);
        ui.painter()
            .circle_filled(area.center(), area.width() / 2.0, fill);
        response.clicked()
    }

    /// Use the same capsule and input handling as NodUI applications. Keep the
    /// identity tied to the device control even when another device disappears.
    fn slider(
        &mut self,
        ui: &mut Ui,
        spot: Spot,
        area: Rect,
        level: f32,
        muted: bool,
    ) -> Option<f32> {
        const HEIGHT: f32 = 26.0;
        let mut value = level.clamp(0.0, 1.0);
        let mut row = ui.new_child(
            egui::UiBuilder::new()
                .id_salt(format!("slider-{spot:?}"))
                .max_rect(area)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        // A muted app keeps its gain and can still be adjusted before unmuting.
        if muted {
            row.multiply_opacity(0.6);
        }
        let response = row.add(
            Slider::new(&mut value, 0.0..=1.0)
                .width(area.width())
                .height(HEIGHT)
                .step_by(0.01)
                .show_value(false),
        );
        // These are the endpoints of the thumb, inside the rounded caps.
        self.spots.push((
            spot,
            response.rect.shrink2(vec2(Capsule::overhang(HEIGHT), 0.0)),
        ));
        let changed = response.changed();
        if muted {
            response.on_hover_text("En silencio");
        }
        changed.then_some(value)
    }

    /// A switch of the grid: what it is and how it stands.
    #[allow(clippy::too_many_arguments)]
    fn tile(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        spot: Spot,
        area: Rect,
        on: bool,
        icon: impl Into<TileIcon>,
        title: &str,
        state: &str,
    ) -> bool {
        let response = self.spot(ui, spot, area, Sense::click());
        let focused = response.has_focus();
        if response.gained_focus() {
            ui.scroll_to_rect(area, None);
        }
        let emphasis = theme::emphasis(ui.ctx(), response.id, response.hovered() || focused);
        let (base, hover) = if on {
            (palette.accent_default, palette.accent_hover)
        } else {
            (palette.control_bg, palette.control_bg_hover)
        };
        let fill = color(base).lerp_to_gamma(color(hover), emphasis);
        let (ink, soft) = if on {
            (palette.text_on_accent, palette.text_on_accent)
        } else {
            (palette.text_primary, palette.text_secondary)
        };
        ui.painter().rect_filled(area, 14.0, fill);
        if focused {
            let ring = if on { ink } else { palette.accent_default };
            ui.painter().rect_stroke(
                area.shrink(2.0),
                12.0,
                Stroke::new(1.5, color(ring)),
                egui::StrokeKind::Inside,
            );
        }
        let mark = Rect::from_center_size(area.left_center() + vec2(20.0, 0.0), vec2(18.0, 18.0));
        let mut text = area.shrink(8.0);
        text.min.x = area.left() + 36.0;
        let response = match icon.into() {
            TileIcon::Symbol(icon) => {
                icon.paint(ui, mark, ink);
                response
            }
            TileIcon::Mosaic => {
                response.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, "Mosaico automático")
                });
                static SHORTCUT: std::sync::LazyLock<&str> = std::sync::LazyLock::new(|| {
                    if std::env::var_os("NODALIX_SESSION").is_some() {
                        "Super+T"
                    } else {
                        "Alt+T"
                    }
                });
                let part = theme::emphasis(ui.ctx(), response.id.with("layout"), on);
                mosaic_icon(ui, mark, color(ink), part);
                if area.width() >= 158.0 {
                    let key = Rect::from_center_size(
                        area.right_center() - vec2(36.0, 0.0),
                        vec2(54.0, 22.0),
                    );
                    text.max.x = key.left() - 3.0;
                    ui.painter()
                        .rect_filled(key, 7.0, color(ink).gamma_multiply(0.10));
                    ui.painter().text(
                        key.center(),
                        Align2::CENTER_CENTER,
                        *SHORTCUT,
                        FontId::proportional(11.0),
                        color(ink),
                    );
                }
                response.on_hover_ui(|ui| {
                    ui.label(format!(
                        "Organizar automáticamente las ventanas · {}",
                        *SHORTCUT
                    ));
                })
            }
        };
        if on && matches!(spot, Spot::Wifi | Spot::Bluetooth | Spot::Sharing) {
            // Long network names must not run underneath the disclosure button.
            text.max.x = area.right() - ARROW;
        }
        let painter = ui.painter().with_clip_rect(text);
        painter.text(
            pos2(text.left(), area.top() + 9.0),
            Align2::LEFT_TOP,
            title,
            FontId::proportional(14.0),
            color(ink),
        );
        let mut line =
            LayoutJob::simple_singleline(state.to_owned(), FontId::proportional(12.0), color(soft));
        line.wrap = TextWrapping::truncate_at_width(text.width());
        let line = painter.layout_job(line);
        painter.galley(
            pos2(text.left(), area.bottom() - 9.0 - line.size().y),
            line,
            color(soft),
        );
        if spot == Spot::Mosaic {
            clicked_inside(&response)
        } else {
            response.clicked()
        }
    }

    /// What is typed goes into the password that is being written, if one is.
    fn typing(&mut self, ui: &Ui) -> Option<Action> {
        let (name, entry) = self.writing.as_mut()?;
        let mut sent = false;
        let mut left = false;
        ui.input_mut(|input| {
            input.events.retain(|event| match event {
                Event::Text(text) | Event::Paste(text) => {
                    entry.write(text);
                    false
                }
                Event::Key {
                    key: key @ (Key::Backspace | Key::Enter | Key::Escape),
                    pressed: true,
                    ..
                } => {
                    match key {
                        Key::Backspace => entry.erase(),
                        Key::Enter => sent = true,
                        _ => left = true,
                    }
                    false
                }
                _ => true,
            });
        });
        let action = sent
            .then(|| entry.submit())
            .flatten()
            .map(|password| Action::Join(name.clone(), Some(Secret(password))));
        if left || action.is_some() {
            self.writing = None;
        }
        ui.ctx().request_repaint();
        action
    }

    /// A network that would not have us gets its password asked for once more.
    fn ask_again(&mut self, status: &Status) {
        if status.failed == self.refused {
            return;
        }
        self.refused.clone_from(&status.failed);
        let asks = |name: &String| {
            status
                .networks
                .iter()
                .flatten()
                .any(|network| network.name == *name && network.lock == wifi::Lock::Password)
        };
        if let Some(name) = status.failed.clone().filter(asks) {
            let mut entry = Entry::default();
            entry.refused();
            self.reveal_password = true;
            self.writing = Some((name, entry));
        }
    }

    /// Opens a list, or folds it away if it is the one open.
    fn turn(&mut self, ui: &Ui, list: List) -> Option<Action> {
        self.writing = None;
        self.choosing = None;
        ui.ctx().request_repaint();
        if self.open == Some(list) {
            self.open = None;
            return None;
        }
        self.open = Some(list);
        Some(Action::Look(list))
    }

    fn multitasking(&mut self, ui: &Ui, palette: &Palette, area: Rect) -> bool {
        let response = self.spot(ui, Spot::Multitasking, area, Sense::click());
        let label = "Ajustes de multitarea";
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if response.gained_focus() {
            ui.scroll_to_rect(area, None);
        }
        let active = response.hovered() || response.has_focus();
        let emphasis = theme::emphasis(ui.ctx(), response.id, active);
        let fill =
            color(palette.control_bg).lerp_to_gamma(color(palette.control_bg_hover), emphasis);
        ui.painter().rect_filled(area, 14.0, fill);
        if response.has_focus() {
            ui.painter().rect_stroke(
                area.shrink(2.0),
                12.0,
                Stroke::new(1.5, color(palette.accent_default)),
                egui::StrokeKind::Inside,
            );
        }
        chevron(
            ui,
            area.center() + vec2(1.5 * emphasis, 0.0),
            false,
            palette.text_primary,
        );
        clicked_inside(&response.on_hover_text(label))
    }

    /// The arrow at the right end of a switch, pressed to see its list.
    fn arrow(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        spot: Spot,
        tile: Rect,
        on: bool,
        list: List,
    ) -> bool {
        let area = Rect::from_min_max(pos2(tile.right() - ARROW, tile.top()), tile.max);
        let response = self.spot(ui, spot, area, Sense::click());
        if response.hovered() {
            ui.painter()
                .circle_filled(area.center(), 14.0, color(palette.control_bg_hover));
        }
        let ink = if on && !response.hovered() {
            palette.text_on_accent
        } else {
            palette.text_primary
        };
        chevron(ui, area.center(), self.open == Some(list), ink);
        response.clicked()
    }

    /// One line of a list: what it is, and something said of it at the other end.
    #[allow(clippy::too_many_arguments)]
    fn line(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        spot: Spot,
        area: Rect,
        name: &str,
        said: &str,
        chosen: bool,
    ) -> bool {
        let response = self.spot(ui, spot, area, Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, chosen, name));
        if response.hovered() || response.has_focus() {
            ui.painter()
                .rect_filled(area, 10.0, color(palette.control_bg_hover));
        }
        if chosen {
            ui.painter().circle_filled(
                area.left_center() + vec2(12.0, 0.0),
                3.5,
                color(palette.accent_default),
            );
        }
        let at = area.left_center() + vec2(24.0, 0.0);
        let painter = ui.painter();
        let room = area.right() - at.x - if said.is_empty() { 10. } else { 110. };
        let ink = color(palette.text_primary);
        let mut label = LayoutJob::simple_singleline(name.into(), FontId::proportional(14.), ink);
        label.wrap = TextWrapping::truncate_at_width(room.max(0.));
        let text = painter.layout_job(label);
        let response = if text.elided {
            response.on_hover_text(name)
        } else {
            response
        };
        painter.galley(at - vec2(0., text.size().y / 2.), text, ink);
        painter.text(
            area.right_center() - vec2(10.0, 0.0),
            Align2::RIGHT_CENTER,
            said,
            FontId::proportional(12.0),
            color(palette.text_secondary),
        );
        response.clicked()
    }

    fn sounds(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        top: &mut f32,
        left: f32,
        width: f32,
        status: &Status,
    ) -> Option<Action> {
        let mut action = None;
        let outputs = &status.sinks;
        if let Some((target, previous)) = &self.choosing
            && (previous != outputs
                || !status
                    .playback
                    .iter()
                    .any(|app| &app.target == target && app.route(outputs).is_some()))
        {
            self.choosing = None;
        }
        if !status.playback.is_empty() {
            note(ui, palette, pos2(left + 10., *top), "Aplicaciones");
            *top += 22.;
            for app in &status.playback {
                let route = if outputs.len() > 1 && width >= 216. {
                    app.route(outputs)
                } else {
                    None
                };
                let height = if route.is_some() { TILE + GAP } else { TILE };
                let area = Rect::from_min_size(pos2(left, *top), vec2(width, height));
                if let Some(selected) = self.playback_row(ui, palette, area, app, route, outputs) {
                    action = Some(selected);
                }
                *top += height;
                if let Some(route) = route
                    && self
                        .choosing
                        .as_ref()
                        .is_some_and(|(target, _)| target == &app.target)
                {
                    let inset = ROW + GAP;
                    let list = Rect::from_min_size(
                        pos2(left + inset, *top),
                        vec2(width - inset, LINE * outputs.len() as f32),
                    );
                    ui.painter()
                        .rect_filled(list, 12., color(palette.control_bg));
                    for sink in outputs {
                        let current = route == Route::One(sink);
                        let row =
                            Rect::from_min_size(pos2(list.left(), *top), vec2(list.width(), LINE));
                        if self.line(
                            ui,
                            palette,
                            Spot::Destination(app.first(), sink.index),
                            row,
                            &sink.label,
                            "",
                            current,
                        ) {
                            self.choosing = None;
                            if !current {
                                action = Some(Action::Route(app.target.clone(), sink.clone()));
                            }
                            ui.ctx().request_repaint();
                        }
                        *top += LINE;
                    }
                }
                *top += GAP;
            }
        }
        if status.mixer_failed {
            said_alone(
                ui,
                palette,
                top,
                left,
                "No se pudo ajustar el sonido de la aplicación",
            );
        }
        let mut row = 0;
        let lists: [(&str, &[Device], Choose); 2] = [
            ("Salida general", &status.sound.outputs, Action::Output),
            ("Entrada", &status.sound.inputs, Action::Input),
        ];
        for (title, devices, choose) in lists {
            if devices.is_empty() {
                continue;
            }
            note(ui, palette, pos2(left + 10.0, *top), title);
            *top += 22.0;
            for device in devices {
                let area = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
                if self.line(
                    ui,
                    palette,
                    Spot::Row(row),
                    area,
                    &device.name,
                    "",
                    device.current,
                ) && !device.current
                {
                    action = Some(choose(device.id));
                }
                row += 1;
                *top += LINE;
            }
        }
        if let Some(input) = status.sound.inputs.iter().find(|input| input.current)
            && let Some((level, muted)) = status.microphone
        {
            let area = Rect::from_min_size(pos2(left, *top), vec2(width, ROW));
            if let Some(selected) = self.microphone_row(
                ui,
                palette,
                area,
                input.id,
                (level, muted),
                status.mic_pending,
            ) {
                action = Some(selected);
            }
            *top += ROW + GAP;
        }
        if status.mic_failed {
            note(
                ui,
                palette,
                pos2(left + 10.0, *top),
                "No se pudo confirmar el cambio",
            );
            *top += 22.0;
        }
        *top += GAP;
        action
    }

    fn playback_row(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        area: Rect,
        app: &App,
        route: Option<Route<'_>>,
        outputs: &[Sink],
    ) -> Option<Action> {
        let stream = app.first();
        let button =
            Rect::from_center_size(area.left_center() + vec2(ROW / 2., 0.), vec2(ROW, ROW));
        let mute = self.spot(ui, Spot::AppMute(stream), button, Sense::click());
        let verb = if app.muted {
            "Activar sonido de"
        } else {
            "Silenciar"
        };
        let help = format!("{verb} {}", app.name);
        mute.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &help));
        let active = mute.hovered() || mute.has_focus();
        let fill = if active {
            palette.control_bg_hover
        } else {
            palette.control_bg
        };
        ui.painter()
            .circle_filled(button.center(), ROW / 2., color(fill));
        signs::speaker(app.percent, app.muted).paint(ui, button, palette.text_primary);
        let clicked = mute.on_hover_text(help).clicked();
        let left = button.right() + GAP;
        let width = area.right() - left;
        if width >= 80. {
            let ink = color(palette.text_primary);
            let mut label =
                LayoutJob::simple_singleline(app.name.clone(), FontId::proportional(13.), ink);
            let level = if app.muted && route.is_none() && width >= 176. {
                format!("En silencio · {} %", app.percent)
            } else {
                format!("{} %", app.percent)
            };
            let center = area.top() + if route.is_some() { 13. } else { 10. };
            let value = ui.painter().text(
                pos2(area.right() - 4., center),
                Align2::RIGHT_CENTER,
                level,
                FontId::proportional(12.),
                color(palette.text_secondary),
            );
            let mut end = value.left() - GAP;
            if let Some(route) = route {
                let size = (width * 0.51).min(end - left - 62.).min(150.);
                let pill = Rect::from_min_size(pos2(end - size, center - 13.), vec2(size, 26.));
                let name = match route {
                    Route::One(sink) => &sink.label,
                    Route::Mixed => "Varias salidas",
                };
                if self.output_button(ui, palette, pill, app, name) {
                    self.choosing = if self
                        .choosing
                        .as_ref()
                        .is_some_and(|(target, _)| target == &app.target)
                    {
                        None
                    } else {
                        Some((app.target.clone(), outputs.to_vec()))
                    };
                    ui.ctx().request_repaint();
                }
                end = pill.left() - GAP;
            }
            label.wrap = TextWrapping::truncate_at_width((end - left).max(0.));
            let text = ui.painter().layout_job(label);
            ui.painter()
                .galley(pos2(left, center - text.size().y / 2.), text, ink);
            let track = Rect::from_min_max(pos2(left, area.bottom() - 32.), area.max);
            if let Some(level) = self.slider(
                ui,
                Spot::AppVolume(stream),
                track,
                f32::from(app.percent) / 100.,
                app.muted,
            ) {
                let percent = (level * 100.).round() as u8;
                if percent != app.percent {
                    return Some(Action::Mix(app.target.clone(), Change::Volume(percent)));
                }
            }
        }
        clicked.then(|| Action::Mix(app.target.clone(), Change::Mute(!app.muted)))
    }

    fn output_button(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        area: Rect,
        app: &App,
        name: &str,
    ) -> bool {
        let open = self
            .choosing
            .as_ref()
            .is_some_and(|(target, _)| target == &app.target);
        let response = self.spot(ui, Spot::AppOutput(app.first()), area, Sense::click());
        let help = format!("Salida de {} · {name}", app.name);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, &help));
        let active = open || response.hovered() || response.has_focus();
        let fill = if active {
            palette.control_bg_hover
        } else {
            palette.control_bg
        };
        ui.painter().rect_filled(area, 13., color(fill));
        let ink = if active {
            palette.text_primary
        } else {
            palette.text_secondary
        };
        chevron(ui, area.right_center() - vec2(13., 0.), open, ink);
        let mut label =
            LayoutJob::simple_singleline(name.into(), FontId::proportional(12.), color(ink));
        label.wrap = TextWrapping::truncate_at_width((area.width() - 32.).max(0.));
        let text = ui.painter().layout_job(label);
        ui.painter().galley(
            area.left_center() + vec2(10., -text.size().y / 2.),
            text,
            color(ink),
        );
        response.on_hover_text(help).clicked()
    }

    fn microphone_row(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        area: Rect,
        id: u32,
        (level, muted): (f32, bool),
        pending: bool,
    ) -> Option<Action> {
        let icon = Rect::from_min_size(area.min, vec2(ROW, ROW));
        let left = icon.right() + GAP;
        if pending {
            note(
                ui,
                palette,
                pos2(left, area.top() + 7.0),
                "Comprobando micrófono…",
            );
            return None;
        }
        let response = self.spot(ui, Spot::Microphone(id), area, Sense::click());
        let verb = if muted { "Activar" } else { "Silenciar" };
        let help = format!("{verb} micrófono");
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &help));
        let active = response.hovered() || response.has_focus();
        let fill = if active {
            palette.control_bg_hover
        } else {
            palette.control_bg
        };
        let wide = area.width() >= 282.0;
        let button = if wide {
            Rect::from_center_size(area.right_center() - vec2(38.0, 0.0), vec2(76.0, 30.0))
        } else {
            icon
        };
        ui.painter().rect_filled(button, 15.0, color(fill));
        if wide {
            ui.painter().text(
                button.center(),
                Align2::CENTER_CENTER,
                verb,
                FontId::proportional(13.0),
                color(palette.text_primary),
            );
        }
        signs::microphone(signs::percent(level), muted).paint(ui, icon, palette.text_primary);
        let right = if wide {
            button.left() - 12.0
        } else {
            area.right()
        };
        let meter = Rect::from_min_max(
            pos2(left, area.top() + 4.0),
            pos2(right.max(left), area.bottom() - 4.0),
        );
        self.microphone
            .show(ui, meter, palette, "Micrófono", level, muted);
        response
            .on_hover_text(help)
            .clicked()
            .then_some(Action::Mic(id, !muted))
    }

    fn networks(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        top: &mut f32,
        left: f32,
        width: f32,
        status: &Status,
    ) -> Option<Action> {
        let mut action = None;
        match &status.networks {
            None => said_alone(ui, palette, top, left, "Buscando…"),
            Some(found) if found.is_empty() => {
                said_alone(ui, palette, top, left, "No hay redes a la vista");
            }
            Some(_) => {}
        }
        for (row, network) in status.networks.iter().flatten().take(MOST).enumerate() {
            let area = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
            let busy = status.busy.as_ref() == Some(&network.name);
            let failed = status.failed.as_ref() == Some(&network.name);
            let says = if busy {
                "Conectando…"
            } else if failed {
                "No se ha podido"
            } else if network.connected {
                "Conectada"
            } else if network.lock == wifi::Lock::Open {
                "Abierta"
            } else {
                ""
            };
            let pressed = self.line(
                ui,
                palette,
                Spot::Row(row),
                area,
                &network.name,
                says,
                network.connected,
            );
            if says.is_empty() {
                let mark =
                    Rect::from_center_size(area.right_center() - vec2(20.0, 0.0), vec2(18.0, 18.0));
                signs::wifi(network.strength).paint(ui, mark, palette.text_secondary);
            }
            *top += LINE;
            if pressed && !network.connected && !busy {
                match network.lock {
                    wifi::Lock::More => action = Some(Action::Settings),
                    wifi::Lock::Password if failed || !network.known => {
                        self.reveal_password = true;
                        self.writing = Some((network.name.clone(), Entry::default()));
                        ui.ctx().request_repaint();
                    }
                    _ => action = Some(Action::Join(network.name.clone(), None)),
                }
            }
            if let Some((name, entry)) = &self.writing
                && *name == network.name
            {
                let input = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
                field(ui, palette, input, entry);
                if std::mem::take(&mut self.reveal_password) {
                    ui.scroll_to_rect(area.union(input), None);
                }
                *top += LINE + GAP;
            }
        }
        let area = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
        if self.line(
            ui,
            palette,
            Spot::Elsewhere,
            area,
            "Ajustes de red…",
            "",
            false,
        ) {
            action = Some(Action::Settings);
        }
        *top += LINE + GAP;
        action
    }

    fn devices(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        top: &mut f32,
        left: f32,
        width: f32,
        status: &Status,
    ) -> Option<Action> {
        let mut action = None;
        match &status.paired {
            None => said_alone(ui, palette, top, left, "Buscando…"),
            Some(found) if found.is_empty() => {
                said_alone(ui, palette, top, left, "No hay dispositivos emparejados");
            }
            Some(_) => {}
        }
        for (row, device) in status.paired.iter().flatten().enumerate() {
            let area = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
            let busy = status.busy.as_ref() == Some(&device.path);
            let says = match (busy, device.connected) {
                (true, _) => "Un momento…",
                (false, true) => "Conectado",
                (false, false) => "",
            };
            if self.line(
                ui,
                palette,
                Spot::Row(row),
                area,
                &device.name,
                says,
                device.connected,
            ) && !busy
            {
                action = Some(Action::Connect(device.path.clone(), !device.connected));
            }
            *top += LINE;
        }
        let area = Rect::from_min_size(pos2(left, *top), vec2(width, LINE));
        if self.line(
            ui,
            palette,
            Spot::Elsewhere,
            area,
            "Ajustes de Bluetooth…",
            "",
            false,
        ) {
            action = Some(Action::Settings);
        }
        *top += LINE + GAP;
        action
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, status: &Status) -> Outcome {
        self.spots.clear();
        let whole = ui.max_rect();
        let outside = ui.interact(whole, ui.scope_id().with("outside"), Sense::click());
        let typed = self.typing(ui);
        self.ask_again(status);
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
            && self.choosing.take().is_none()
        {
            return Outcome::Close;
        }
        let card_width = WIDTH.min((whole.width() - 2.0 * MARGIN).max(2.0 * PAD));
        let left = whole.right() - card_width - MARGIN + PAD;
        let width = card_width - 2.0 * PAD;
        let mut top = whole.top() + MARGIN + PAD;
        // Drawn once its height is known.
        let background = ui.painter().add(egui::Shape::Noop);
        let mut outcome = typed.map_or(Outcome::Stay, Outcome::Act);
        let act = |action| Outcome::Act(action);

        let circle = |from_right: f32| {
            Rect::from_min_size(pos2(left + width - from_right, top), vec2(ROW, ROW))
        };
        let mut about = match status.battery {
            Some((percent, true)) => format!("{percent} % · Cargando"),
            Some((percent, false)) => format!("{percent} %"),
            None => String::new(),
        };
        if let Some((name, true)) = &status.network {
            if !about.is_empty() {
                about.push_str(" · ");
            }
            about.push_str(name);
        }
        let settings = circle(2.0 * ROW + GAP);
        let mut label = Rect::from_min_max(pos2(left, top), pos2(settings.left() - GAP, top + ROW));
        if let Some((percent, charging)) = status.battery {
            let at =
                Rect::from_center_size(label.left_center() + vec2(11.0, 0.0), vec2(22.0, 22.0));
            signs::battery(ui, palette, at, percent, charging);
            label.min.x += 26.0;
        }
        ui.painter().with_clip_rect(label).text(
            label.left_center(),
            Align2::LEFT_CENTER,
            about,
            FontId::proportional(13.0),
            color(palette.text_secondary),
        );
        if self.round(ui, palette, Spot::Settings, settings, false) {
            outcome = act(Action::Settings);
        }
        signs::SETTINGS.paint(ui, settings, palette.text_primary);
        let power = circle(ROW);
        let power_pressed = self.round(ui, palette, Spot::Power, power, self.stopping);
        if power_pressed {
            self.stopping = !self.stopping;
            self.armed = None;
            ui.ctx().request_repaint();
        }
        signs::POWER.paint(ui, power, palette.text_primary);
        top += ROW + GAP;

        // Keep the title, Settings and power button stationary. Only the body
        // scrolls. Its clip is shared by painting, hit testing and the scrollbar.
        let bottom = (whole.bottom() - MARGIN - PAD).max(top);
        let room = Rect::from_min_max(pos2(left - GAP, top), pos2(left + width + GAP, bottom));
        let mut panel = ui.new_child(egui::UiBuilder::new().max_rect(room));
        panel.set_clip_rect(ui.clip_rect().intersect(room));
        let mut scroll = egui::ScrollArea::vertical()
            .id_salt("quick-controls")
            .min_scrolled_height(0.0)
            .content_margin(0)
            .animated(false)
            .auto_shrink([false, true]);
        if power_pressed && self.stopping {
            scroll = scroll.vertical_scroll_offset(0.0);
        }
        let shown = scroll.show(&mut panel, |ui| {
            let action = self.controls(ui, palette, status, left, width);
            let page = (room.height() - LINE).max(LINE);
            let distance = ui.input_mut(|input| {
                for (key, delta) in [
                    (Key::PageDown, -page),
                    (Key::PageUp, page),
                    (Key::End, -ui.min_rect().height()),
                    (Key::Home, ui.min_rect().height()),
                ] {
                    if input.consume_key(Modifiers::NONE, key) {
                        return delta;
                    }
                }
                0.0
            });
            if distance != 0.0 {
                ui.scroll_with_delta(vec2(0.0, distance));
            }
            action
        });
        if let Outcome::Act(action) = shown.inner {
            outcome = act(action);
        }
        top = (top + shown.content_size.y.min(room.height()) + PAD).min(whole.bottom() - MARGIN);

        let card = Rect::from_min_max(
            pos2(left - PAD, whole.top() + MARGIN),
            pos2(left + width + PAD, top),
        );
        self.card = Some((card, whole));
        ui.painter()
            .set(background, theme::card(ui.ctx(), card, palette));
        let past = |at: egui::Pos2| !card.contains(at);
        if outside.clicked() && outside.interact_pointer_pos().is_some_and(past) {
            return Outcome::Close;
        }
        outcome
    }

    fn controls(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        status: &Status,
        left: f32,
        width: f32,
    ) -> Outcome {
        let start = ui.max_rect().top();
        let mut top = start;
        let mut outcome = Outcome::Stay;
        let act = Outcome::Act;
        if self.stopping {
            let ways = [
                (Power::Lock, "Bloquear"),
                (Power::Suspend, "Suspender"),
                (Power::Restart, "Reiniciar"),
                (Power::Off, "Apagar"),
                (Power::LogOut, "Cerrar sesión"),
            ];
            for (way, says) in ways {
                if way == Power::LogOut && !status.session {
                    continue;
                }
                let area = Rect::from_min_size(pos2(left, top), vec2(width, ROW));
                let response = self.spot(ui, Spot::Item(way), area, Sense::click());
                let armed = self.armed == Some(way);
                if armed || response.hovered() {
                    let fill = if armed {
                        palette.status_danger_bg
                    } else {
                        palette.control_bg_hover
                    };
                    ui.painter().rect_filled(area, 10.0, color(fill));
                }
                let (says, ink) = if armed {
                    (format!("Pulsa otra vez: {says}"), palette.status_danger_fg)
                } else {
                    (says.to_owned(), palette.text_primary)
                };
                ui.painter().text(
                    area.left_center() + vec2(12.0, 0.0),
                    Align2::LEFT_CENTER,
                    says,
                    FontId::proportional(14.0),
                    color(ink),
                );
                if response.clicked() {
                    // Locking and suspending lose nothing.
                    if armed || matches!(way, Power::Lock | Power::Suspend) {
                        outcome = act(Action::Power(way));
                    } else {
                        self.armed = Some(way);
                        ui.ctx().request_repaint();
                    }
                }
                top += ROW;
            }
            top += GAP;
        }

        let row = |top: f32| {
            (
                Rect::from_min_size(pos2(left, top), vec2(ROW, ROW)),
                Rect::from_min_size(pos2(left + ROW + GAP, top), vec2(width - ROW - GAP, ROW)),
            )
        };
        if let Some((level, muted)) = status.volume {
            let (button, mut bar) = row(top);
            bar.max.x -= ROW + GAP;
            if self.round(ui, palette, Spot::Mute, button, muted) {
                outcome = act(Action::Mute(!muted));
            }
            signs::speaker(signs::percent(level), muted).paint(ui, button, palette.text_primary);
            let shown = if muted { 0.0 } else { level };
            if let Some(level) = self.slider(ui, Spot::Volume, bar, shown, muted)
                // Programs are told in hundredths, and only of a change.
                && (level * 100.0).round() != (shown * 100.0).round()
            {
                outcome = act(if muted {
                    Action::RestoreVolume(level)
                } else {
                    Action::Volume(level)
                });
            }
            let arrow = circle_at(left + width - ROW, top);
            let open = self.open == Some(List::Sound);
            if self.round(ui, palette, Spot::Sound, arrow, open)
                && let Some(action) = self.turn(ui, List::Sound)
            {
                outcome = act(action);
            }
            chevron(ui, arrow.center(), open, palette.text_primary);
            top += ROW + GAP;
            if self.sound_open()
                && let Some(action) = self.sounds(ui, palette, &mut top, left, width, status)
            {
                outcome = act(action);
            }
        }
        if let Some((device, light, most)) = &status.brightness {
            let (mark, bar) = row(top);
            signs::BRIGHTNESS.paint(ui, mark, palette.text_primary);
            let level = *light as f32 / *most as f32;
            if let Some(level) = self.slider(ui, Spot::Light, bar, level, false) {
                let value = ((level.max(DARKEST) * *most as f32).round() as u32)
                    .max(1)
                    .min(*most);
                if value != *light {
                    outcome = act(Action::Brightness(device.clone(), value));
                }
            }
            top += ROW + GAP;
        }

        if let Some((device, light, most)) = &status.keyboard
            && *most > 0
        {
            let (button, bar) = row(top);
            if self.round(ui, palette, Spot::KeyboardToggle, button, *light != 0) {
                let next = if *light == 0 { *most } else { 0 };
                outcome = act(Action::KeyboardLight(device.clone(), next));
            }
            signs::keyboard(ui, button, palette.text_primary);
            let level = *light as f32 / *most as f32;
            if let Some(level) = self.slider(ui, Spot::KeyboardLight, bar, level, false) {
                let value = ((level * *most as f32).round() as u32).min(*most);
                if value != *light {
                    outcome = act(Action::KeyboardLight(device.clone(), value));
                }
            }
            top += ROW + GAP;
        }

        let tile_width = (width - GAP) / 2.0;
        // Leave room for both the label and an independent settings target.
        let mosaic_row =
            self.native_multitasking && status.mosaic.is_some() && tile_width < SPLIT_WIDTH;
        // Dark mode and notifications are always available. Let a final
        // unpaired tile span both columns, even on desktops without radios.
        let show_share = status.sharing.is_some();
        let count = 2
            + usize::from(show_share)
            + usize::from(status.wifi.is_some())
            + usize::from(status.bluetooth.is_some())
            + usize::from(status.mosaic.is_some() && !mosaic_row)
            + usize::from(status.profile.is_some());
        let mut placed = 0;
        let mut next = || {
            let last_alone = placed + 1 == count && count % 2 == 1;
            let area = Rect::from_min_size(
                pos2(
                    left + (placed % 2) as f32 * (tile_width + GAP),
                    top + (placed / 2) as f32 * (TILE + GAP),
                ),
                vec2(if last_alone { width } else { tile_width }, TILE),
            );
            placed += 1;
            area
        };
        if let Some(on) = status.wifi {
            let (name, icon) = match &status.network {
                Some((name, false)) if on => (name.as_str(), signs::WIRELESS),
                _ if on => ("Sin conexión", signs::DISCONNECTED),
                _ => ("Desactivado", signs::WIFI_OFF),
            };
            let area = next();
            if self.tile(ui, palette, Spot::Wifi, area, on, icon, "Wi-Fi", name) {
                outcome = act(Action::Wifi(!on));
            }
            if on
                && self.arrow(ui, palette, Spot::Networks, area, on, List::Networks)
                && let Some(action) = self.turn(ui, List::Networks)
            {
                outcome = act(action);
            }
        }
        let said = |on| if on { "Activado" } else { "Desactivado" };
        if let Some(on) = status.bluetooth {
            let area = next();
            if self.tile(
                ui,
                palette,
                Spot::Bluetooth,
                area,
                on,
                if on {
                    signs::BLUETOOTH
                } else {
                    signs::BLUETOOTH_OFF
                },
                "Bluetooth",
                said(on),
            ) {
                outcome = act(Action::Bluetooth(!on));
            }
            if on
                && self.arrow(ui, palette, Spot::Devices, area, on, List::Devices)
                && let Some(action) = self.turn(ui, List::Devices)
            {
                outcome = act(action);
            }
        }
        let dark = status.dark;
        if self.tile(
            ui,
            palette,
            Spot::Dark,
            next(),
            dark,
            signs::DARK,
            "Modo oscuro",
            said(dark),
        ) {
            outcome = act(Action::Dark(!dark));
        }
        let quiet = status.quiet;
        if self.tile(
            ui,
            palette,
            Spot::Quiet,
            next(),
            quiet,
            signs::QUIET,
            "No molestar",
            said(quiet),
        ) {
            outcome = act(Action::Quiet(!quiet));
        }
        if let Some(profile) = &status.profile {
            let says = match profile.as_str() {
                "power-saver" => "Ahorro",
                "performance" => "Rendimiento",
                _ => "Equilibrado",
            };
            let area = next();
            if self.tile(
                ui,
                palette,
                Spot::Profile,
                area,
                false,
                signs::profile(profile),
                "Energía",
                says,
            ) {
                outcome = act(Action::Profile(next_profile(profile).to_owned()));
            }
        }
        if let Some(on) = status.sharing {
            let area = next();
            let state = if status.share_pending {
                "Cambiando…"
            } else if status.share_error {
                "Reintentar"
            } else if on {
                "Enviar…"
            } else {
                "Desactivado"
            };
            if self.tile(
                ui,
                palette,
                Spot::Sharing,
                area,
                on,
                signs::SHARE,
                "LocalSend",
                state,
            ) && !status.share_pending
            {
                outcome = act(Action::Sharing(!on));
            }
            if on && !status.share_pending {
                let button = Rect::from_min_max(pos2(area.right() - ARROW, area.top()), area.max);
                let response = self
                    .spot(ui, Spot::Send, button, Sense::click())
                    .on_hover_text("Enviar un archivo");
                ui.painter().vline(
                    button.left(),
                    button.shrink(14.0).y_range(),
                    Stroke::new(1.0, egui::Color32::from_white_alpha(68)),
                );
                if response.hovered() {
                    ui.painter()
                        .circle_filled(button.center(), 14.0, color(palette.accent_hover));
                }
                chevron(ui, button.center(), false, palette.text_on_accent);
                if response.clicked() {
                    outcome = act(Action::Send);
                }
            }
        }
        if let Some(on) = status.mosaic {
            let mut area = if mosaic_row {
                Rect::from_min_size(
                    pos2(left, top + count.div_ceil(2) as f32 * (TILE + GAP)),
                    vec2(width, TILE),
                )
            } else {
                next()
            };
            let settings = (self.native_multitasking && area.width() >= SPLIT_WIDTH).then(|| {
                let button = Rect::from_min_max(pos2(area.right() - ARROW, area.top()), area.max);
                area.max.x = button.left() - GAP / 2.0;
                button
            });
            let wide = area.width() >= 248.0;
            if self.tile(
                ui,
                palette,
                Spot::Mosaic,
                area,
                on,
                TileIcon::Mosaic,
                if wide {
                    "Mosaico automático"
                } else {
                    "Mosaico"
                },
                if wide {
                    said(on)
                } else if on {
                    "Activo"
                } else {
                    "Inactivo"
                },
            ) {
                outcome = act(Action::Mosaic(!on));
            }
            if let Some(button) = settings
                && self.multitasking(ui, palette, button)
            {
                outcome = act(Action::Multitasking);
            }
        }
        let rows = (placed.div_ceil(2) + usize::from(mosaic_row)) as f32;
        top += rows * (TILE + GAP);
        let listed = match self.open {
            Some(List::Networks) => self.networks(ui, palette, &mut top, left, width, status),
            Some(List::Devices) => self.devices(ui, palette, &mut top, left, width, status),
            _ => None,
        };
        if let Some(action) = listed {
            outcome = act(action);
        }
        ui.set_min_height((top - start - GAP).max(0.0));
        outcome
    }
}

/// Three panes share one moving divider. The button's hit area stays fixed.
fn mosaic_icon(ui: &Ui, mark: Rect, ink: egui::Color32, part: f32) {
    let split = mark.left() + 6.5 + 2.5 * part;
    let frame = mark.shrink2(vec2(0., 1.));
    let right = split + 2.;
    let middle = frame.center().y;
    for pane in [
        Rect::from_min_max(frame.min, pos2(split, frame.bottom())),
        Rect::from_min_max(pos2(right, frame.top()), pos2(frame.right(), middle - 1.)),
        Rect::from_min_max(pos2(right, middle + 1.), frame.max),
    ] {
        ui.painter()
            .rect_stroke(pane, 2., Stroke::new(1.5, ink), egui::StrokeKind::Inside);
    }
}

fn circle_at(x: f32, y: f32) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(ROW, ROW))
}

/// Leave the gap between the mosaic controls inert even within egui's
/// interaction radius. Keyboard activation has no pointer position.
fn clicked_inside(response: &Response) -> bool {
    response.clicked()
        && response
            .interact_pointer_pos()
            .is_none_or(|at| response.rect.contains(at))
}

/// Points right when folded and down when open.
fn chevron(ui: &Ui, centre: egui::Pos2, open: bool, ink: nodalia_theme::Rgba) {
    let icon = if open { signs::EXPANDED } else { signs::MORE };
    icon.paint(ui, Rect::from_center_size(centre, vec2(16.0, 16.0)), ink);
}

fn note(ui: &Ui, palette: &Palette, at: egui::Pos2, text: &str) {
    ui.painter().text(
        at + vec2(0.0, 11.0),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(12.0),
        color(palette.text_secondary),
    );
}

fn said_alone(ui: &Ui, palette: &Palette, top: &mut f32, left: f32, text: &str) {
    note(ui, palette, pos2(left + 10.0, *top), text);
    *top += 24.0;
}

/// The box the password is written in: a dot for each character, never the character.
fn field(ui: &Ui, palette: &Palette, area: Rect, entry: &Entry) {
    theme::password_field(ui, area, palette, entry.wrong);
    if entry.length() > 0 {
        theme::password_dots(ui, area, palette, entry.length(), false);
        return;
    }
    let text = if entry.checking {
        "Conectando…"
    } else if entry.wrong {
        "No se pudo conectar. Inténtalo de nuevo."
    } else {
        "Contraseña · Intro para conectar"
    };
    ui.painter().with_clip_rect(area.shrink(4.0)).text(
        area.left_center() + vec2(14.0, 0.0),
        Align2::LEFT_CENTER,
        text,
        FontId::proportional(13.0),
        color(palette.text_secondary),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{sound::Devices, system::bluetooth};
    use egui::{PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    struct Screen {
        ctx: egui::Context,
        view: View,
        status: Status,
        size: egui::Vec2,
    }

    impl Screen {
        fn new() -> Self {
            let status = Status {
                volume: Some((0.5, false)),
                brightness: Some(("panel".into(), 500, 1000)),
                wifi: Some(true),
                network: Some(("Casa".into(), false)),
                bluetooth: Some(false),
                battery: Some((80, false)),
                profile: Some("balanced".into()),
                session: true,
                ..Status::default()
            };
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::default(),
                size: vec2(1280.0, 720.0),
                status,
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
                events,
                ..RawInput::default()
            };
            let mut outcome = Outcome::Stay;
            let mut frame = self.ctx.run_ui(input, |ui| {
                outcome = self.view.show(ui, &palette, &self.status);
            });
            frame.textures_delta.clear();
            outcome
        }

        fn at(&self, spot: Spot) -> Rect {
            self.view
                .spots
                .iter()
                .find(|(found, _)| *found == spot)
                .map(|(_, area)| *area)
                .unwrap_or_else(|| panic!("no {spot:?}"))
        }

        fn click_at(&mut self, at: Pos2) -> Outcome {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            let down = self.frame(vec![button(true)]);
            let up = self.frame(vec![button(false)]);
            self.frame(Vec::new());
            if up == Outcome::Stay { down } else { up }
        }

        fn click(&mut self, spot: Spot) -> Outcome {
            let at = self.at(spot).center();
            self.click_at(at)
        }
    }

    #[test]
    fn sharing_waits_for_the_service_and_sending_is_separate() {
        let mut screen = Screen::new();
        screen.status.sharing = Some(false);
        screen.frame(vec![]);
        assert_eq!(
            screen.click(Spot::Sharing),
            Outcome::Act(Action::Sharing(true))
        );
        screen.status.take(&Action::Sharing(true));
        assert_eq!(screen.status.sharing, Some(false));
        screen
            .status
            .hear(crate::system::News::Sharing(Some(true), false));
        screen.frame(vec![]);
        screen.frame(vec![]);
        assert_eq!(screen.click(Spot::Send), Outcome::Act(Action::Send));
        assert_eq!(
            screen.click(Spot::Sharing),
            Outcome::Act(Action::Sharing(false))
        );
    }

    #[test]
    fn mosaic_uses_the_confirmed_target_and_disappears_without_protocol_support() {
        let mut screen = Screen::new();
        let offered = |s: &Screen| s.view.spots.iter().any(|(spot, _)| *spot == Spot::Mosaic);
        assert!(!offered(&screen));
        screen.status.mosaic = Some(false);
        screen.frame(vec![]);
        let compact = screen.at(Spot::Mosaic);
        assert!(screen.at(Spot::Profile).right() < compact.left());
        assert_eq!(
            screen.click(Spot::Mosaic),
            Outcome::Act(Action::Mosaic(true))
        );
        screen.status.sharing = Some(false);
        screen.status.mosaic = Some(true);
        screen.frame(vec![]);
        let wide = screen.at(Spot::Mosaic);
        assert!(wide.width() > compact.width());
        assert_eq!(
            screen.click_at(wide.right_center() - vec2(36., 0.)),
            Outcome::Act(Action::Mosaic(false))
        );
        screen.status.mosaic = None;
        screen.frame(vec![]);
        assert!(!offered(&screen));
    }

    #[test]
    fn mosaic_settings_require_both_a_native_session_and_the_protocol() {
        let mut screen = Screen::new();
        let offered = |s: &Screen| {
            s.view
                .spots
                .iter()
                .any(|(spot, _)| *spot == Spot::Multitasking)
        };
        screen.status.mosaic = Some(true);
        screen.frame(vec![]);
        assert!(!offered(&screen));
        screen.view.native_multitasking = true;
        screen.frame(vec![]);
        assert!(offered(&screen));
        screen.status.mosaic = None;
        screen.frame(vec![]);
        assert!(!offered(&screen));
    }

    #[test]
    fn opening_multitasking_never_toggles_mosaic() {
        let mut screen = Screen::new();
        screen.view.native_multitasking = true;
        for on in [false, true] {
            screen.status.mosaic = Some(on);
            screen.status.sharing = on.then_some(false);
            screen.frame(vec![]);
            let switch = screen.at(Spot::Mosaic);
            let settings = screen.at(Spot::Multitasking);
            assert!(switch.right() < settings.left());
            assert_eq!(switch.center().y, settings.center().y);
            let gap = switch.right_center() + vec2(GAP / 4.0, 0.0);
            assert_eq!(screen.click_at(gap), Outcome::Stay);
            assert_eq!(
                screen.click_at(settings.left_center() + vec2(1.0, 0.0)),
                Outcome::Act(Action::Multitasking)
            );
            assert_eq!(
                screen.click_at(switch.right_center() - vec2(1.0, 0.0)),
                Outcome::Act(Action::Mosaic(!on))
            );
        }
    }

    #[test]
    fn narrow_mosaic_row_keeps_the_settings_arrow_next_in_tab_order() {
        let mut screen = Screen::new();
        screen.view.native_multitasking = true;
        screen.size = vec2(320., 225.);
        screen.status.mosaic = Some(true);
        screen.frame(vec![]);
        assert!(screen.at(Spot::Mosaic).top() > screen.at(Spot::Profile).bottom());
        assert!(screen.at(Spot::Mosaic).width() >= 158.);
        let focused = |s: &Screen, spot| {
            s.ctx
                .memory(|m| m.focused())
                .and_then(|id| s.ctx.read_response(id))
                .is_some_and(|r| r.rect == s.at(spot))
        };
        for _ in 0..screen.view.spots.len() + 2 {
            screen.frame(vec![key(Key::Tab)]);
            screen.frame(vec![]);
            // The scroll offset is applied on the next pass. Let read_response
            // see the new rectangle before comparing it to the painted one.
            screen.frame(vec![]);
            if focused(&screen, Spot::Mosaic) {
                let tile = screen.at(Spot::Mosaic);
                assert!(tile.bottom() <= screen.size.y - MARGIN);
                assert!(tile.top() > screen.at(Spot::Settings).bottom());
                screen.frame(vec![key(Key::Tab)]);
                screen.frame(vec![]);
                assert!(focused(&screen, Spot::Multitasking));
                let arrow = screen.at(Spot::Multitasking);
                assert!(arrow.bottom() <= screen.size.y - MARGIN);
                assert!(arrow.right() <= screen.size.x - MARGIN);
                assert_eq!(
                    screen.frame(vec![key(Key::Enter)]),
                    Outcome::Act(Action::Multitasking)
                );
                return;
            }
        }
        panic!("Tab never reached the mosaic switch");
    }

    #[test]
    fn tab_reaches_mosaic_and_enter_toggles_it_on_a_short_screen() {
        let mut screen = Screen::new();
        screen.size = vec2(340., 225.);
        screen.status.mosaic = Some(false);
        screen.frame(vec![]);
        let header = screen.at(Spot::Settings);
        for _ in 0..screen.view.spots.len() + 2 {
            screen.frame(vec![key(Key::Tab)]);
            screen.frame(vec![]);
            let focused = screen.ctx.memory(|m| m.focused());
            if focused
                .and_then(|id| screen.ctx.read_response(id))
                .is_some_and(|r| r.rect == screen.at(Spot::Mosaic))
            {
                assert!(screen.at(Spot::Mosaic).bottom() <= screen.size.y - MARGIN);
                assert_eq!(screen.at(Spot::Settings), header);
                assert_eq!(
                    screen.frame(vec![key(Key::Enter)]),
                    Outcome::Act(Action::Mosaic(true))
                );
                return;
            }
        }
        panic!("Tab never reached the mosaic switch");
    }

    #[test]
    fn each_switch_asks_for_its_opposite() {
        let mut screen = Screen::new();
        let act = |action| Outcome::Act(action);
        assert_eq!(screen.click(Spot::Wifi), act(Action::Wifi(false)));
        assert_eq!(screen.click(Spot::Bluetooth), act(Action::Bluetooth(true)));
        assert_eq!(screen.click(Spot::Dark), act(Action::Dark(true)));
        assert_eq!(screen.click(Spot::Quiet), act(Action::Quiet(true)));
        assert_eq!(screen.click(Spot::Mute), act(Action::Mute(true)));
        assert_eq!(
            screen.click(Spot::Profile),
            act(Action::Profile("performance".into()))
        );
        assert_eq!(screen.click(Spot::Settings), act(Action::Settings));
    }

    #[test]
    fn the_sliders_go_where_they_are_pressed() {
        let mut screen = Screen::new();
        let volume = screen.at(Spot::Volume);
        let quarter = pos2(volume.left() + volume.width() * 0.25, volume.center().y);
        let Outcome::Act(Action::Volume(level)) = screen.click_at(quarter) else {
            panic!("no volume")
        };
        assert!((level - 0.25).abs() < 0.02, "{level}");
        // The light never goes out altogether.
        let light = screen.at(Spot::Light);
        let start = pos2(light.left(), light.center().y);
        assert_eq!(
            screen.click_at(start),
            Outcome::Act(Action::Brightness("panel".into(), 50))
        );
    }

    #[test]
    fn only_the_keyboard_slider_can_go_dark_even_on_a_three_step_panel() {
        let mut screen = Screen::new();
        assert!(
            !screen
                .view
                .spots
                .iter()
                .any(|(s, _)| *s == Spot::KeyboardLight)
        );
        screen.status.brightness = Some(("panel".into(), 2, 3));
        screen.status.keyboard = Some(("kbd_backlight".into(), 2, 3));
        screen.frame(Vec::new());
        let display = screen.at(Spot::Light);
        let keyboard = screen.at(Spot::KeyboardLight);
        assert!(keyboard.top() > display.bottom());
        assert_eq!(
            screen.click_at(display.left_center()),
            Outcome::Act(Action::Brightness("panel".into(), 1))
        );
        let keyboard_action =
            |value| Outcome::Act(Action::KeyboardLight("kbd_backlight".into(), value));
        assert_eq!(screen.click_at(keyboard.left_center()), keyboard_action(0));
        assert_eq!(screen.click_at(keyboard.right_center()), keyboard_action(3));
        assert_eq!(screen.click(Spot::KeyboardToggle), keyboard_action(0));
        screen.status.keyboard = Some(("kbd_backlight".into(), 0, 3));
        assert_eq!(screen.click(Spot::KeyboardToggle), keyboard_action(3));
    }

    #[test]
    fn holding_a_slider_still_asks_nothing_more() {
        let mut screen = Screen::new();
        let volume = screen.at(Spot::Volume);
        let here = pos2(volume.left() + volume.width() * 0.5, volume.center().y);
        screen.frame(vec![Event::PointerMoved(here)]);
        let down = Event::PointerButton {
            pos: here,
            button: PointerButton::Primary,
            pressed: true,
            modifiers: Modifiers::NONE,
        };
        // It already stands there.
        assert_eq!(screen.frame(vec![down]), Outcome::Stay);
        assert_eq!(screen.frame(Vec::new()), Outcome::Stay);
    }

    #[test]
    fn locking_takes_one_press() {
        let mut screen = Screen::new();
        screen.click(Spot::Power);
        assert_eq!(
            screen.click(Spot::Item(Power::Lock)),
            Outcome::Act(Action::Power(Power::Lock))
        );
    }

    #[test]
    fn stopping_the_computer_takes_two_presses() {
        let mut screen = Screen::new();
        assert!(
            !screen
                .view
                .spots
                .iter()
                .any(|(s, _)| *s == Spot::Item(Power::Off))
        );
        assert_eq!(screen.click(Spot::Power), Outcome::Stay);
        assert_eq!(screen.click(Spot::Item(Power::Off)), Outcome::Stay);
        // Another choice starts over.
        assert_eq!(screen.click(Spot::Item(Power::Restart)), Outcome::Stay);
        assert_eq!(screen.click(Spot::Item(Power::Off)), Outcome::Stay);
        assert_eq!(
            screen.click(Spot::Item(Power::Off)),
            Outcome::Act(Action::Power(Power::Off))
        );
    }

    #[test]
    fn only_a_single_last_tile_expands_and_keeps_its_action() {
        let mut screen = Screen::new();
        let profile = screen.at(Spot::Profile);
        assert_eq!(profile.left(), screen.at(Spot::Dark).left());
        assert_eq!(profile.right(), screen.at(Spot::Quiet).right());
        assert_eq!(
            screen.click_at(profile.right_center() - vec2(12.0, 0.0)),
            Outcome::Act(Action::Profile("performance".into()))
        );
        screen.status.wifi = None;
        screen.frame(vec![]);
        assert!(screen.at(Spot::Profile).width() < profile.width());
        assert!(screen.at(Spot::Quiet).right() < screen.at(Spot::Profile).left());
    }

    #[test]
    fn what_is_not_there_is_not_offered() {
        let mut screen = Screen::new();
        screen.status = Status::default();
        screen.click(Spot::Power);
        let spots: Vec<Spot> = screen.view.spots.iter().map(|(s, _)| *s).collect();
        assert_eq!(
            spots,
            [
                Spot::Settings,
                Spot::Power,
                Spot::Item(Power::Lock),
                Spot::Item(Power::Suspend),
                Spot::Item(Power::Restart),
                Spot::Item(Power::Off),
                Spot::Dark,
                Spot::Quiet,
            ]
        );
    }

    fn network(name: &str, lock: wifi::Lock, connected: bool, known: bool) -> wifi::Network {
        wifi::Network {
            name: name.into(),
            strength: 60,
            lock,
            connected,
            known,
        }
    }

    fn typed(text: &str) -> Event {
        Event::Text(text.into())
    }

    fn key(key: Key) -> Event {
        Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        }
    }

    fn with_networks() -> Screen {
        let mut screen = Screen::new();
        assert_eq!(
            screen.click(Spot::Networks),
            Outcome::Act(Action::Look(List::Networks))
        );
        screen.status.networks = Some(vec![
            network("Casa", wifi::Lock::Password, true, true),
            network("Vecino", wifi::Lock::Password, false, false),
            network("Bar", wifi::Lock::Open, false, false),
            network("Trabajo", wifi::Lock::More, false, false),
        ]);
        screen.frame(Vec::new());
        screen
    }

    #[test]
    fn a_network_that_needs_nothing_is_joined_at_once() {
        let mut screen = with_networks();
        assert_eq!(
            screen.click(Spot::Row(2)),
            Outcome::Act(Action::Join("Bar".into(), None))
        );
        // The one in use has nothing to do, and a company one is Settings' work.
        assert_eq!(screen.click(Spot::Row(0)), Outcome::Stay);
        assert_eq!(screen.click(Spot::Row(3)), Outcome::Act(Action::Settings));
    }

    #[test]
    fn a_new_network_with_a_password_asks_for_it() {
        let mut screen = with_networks();
        assert_eq!(screen.click(Spot::Row(1)), Outcome::Stay);
        assert_eq!(screen.frame(vec![typed("clavex")]), Outcome::Stay);
        assert_eq!(screen.frame(vec![key(Key::Backspace)]), Outcome::Stay);
        assert_eq!(
            screen.frame(vec![key(Key::Enter)]),
            Outcome::Act(Action::Join(
                "Vecino".into(),
                Some(Secret("clave".to_owned().into()))
            ))
        );
        // Escape puts the field away before it closes the card.
        screen.click(Spot::Row(1));
        assert_eq!(screen.frame(vec![key(Key::Escape)]), Outcome::Stay);
        assert_eq!(screen.frame(vec![key(Key::Escape)]), Outcome::Close);
    }

    #[test]
    fn a_network_that_would_not_have_us_asks_again() {
        let mut screen = with_networks();
        screen.status.failed = Some("Casa".into());
        screen.status.networks = Some(vec![network("Casa", wifi::Lock::Password, false, true)]);
        screen.frame(Vec::new());
        assert!(screen.view.writing.as_ref().unwrap().1.wrong);
        screen.frame(vec![typed("otra")]);
        assert!(!screen.view.writing.as_ref().unwrap().1.wrong);
        assert_eq!(
            screen.frame(vec![key(Key::Enter)]),
            Outcome::Act(Action::Join(
                "Casa".into(),
                Some(Secret("otra".to_owned().into()))
            ))
        );
    }

    #[test]
    fn a_password_is_never_shown_by_what_carries_it() {
        let action = Action::Join("Casa".into(), Some(Secret("oculta".to_owned().into())));
        assert!(!format!("{action:?}").contains("oculta"));
    }

    #[test]
    fn a_paired_device_is_connected_or_let_go() {
        let mut screen = Screen::new();
        screen.status.bluetooth = Some(true);
        screen.frame(Vec::new());
        assert_eq!(
            screen.click(Spot::Devices),
            Outcome::Act(Action::Look(List::Devices))
        );
        let device = |name: &str, connected| bluetooth::Device {
            path: format!("/{name}"),
            name: name.into(),
            connected,
        };
        screen.status.paired = Some(vec![device("raton", true), device("cascos", false)]);
        screen.frame(Vec::new());
        assert_eq!(
            screen.click(Spot::Row(0)),
            Outcome::Act(Action::Connect("/raton".into(), false))
        );
        assert_eq!(
            screen.click(Spot::Row(1)),
            Outcome::Act(Action::Connect("/cascos".into(), true))
        );
        assert_eq!(
            screen.click(Spot::Elsewhere),
            Outcome::Act(Action::Settings)
        );
    }

    #[test]
    fn a_direct_mixer_request_can_fold_and_reopen_on_small_screens() {
        let mut screen = Screen::new();
        assert!(!View::initial(false).sound_open());
        screen.view = View::initial(true);
        screen.size = vec2(320., 340.);
        let streams: Vec<_> = (0..8)
            .map(|id| {
                serde_json::json!({
                    "index": id, "client": id, "mute": false,
                    "volume": { "mono": { "value": 32768 } },
                    "properties": { "application.name": format!("Player {id}") }
                })
            })
            .collect();
        screen.status.playback =
            crate::mixer::parse(&serde_json::to_string(&streams).unwrap()).apps;
        screen.frame(vec![]);
        screen.frame(vec![]);
        let power = screen.at(Spot::Power);
        let row = Spot::AppVolume(screen.status.playback[4].first());
        let (card, whole) = screen.view.card.unwrap();
        assert!(whole.contains_rect(card));
        assert!(screen.at(row).top() > card.bottom());
        screen.frame(vec![key(Key::PageDown)]);
        screen.frame(vec![]);
        assert!(card.contains_rect(screen.at(row)));
        assert_eq!(screen.at(Spot::Power), power);
        screen.frame(vec![key(Key::Home)]);
        screen.frame(vec![]);
        assert_eq!(screen.click(Spot::Sound), Outcome::Stay);
        assert!(!screen.view.sound_open());
        assert_eq!(
            screen.click(Spot::Sound),
            Outcome::Act(Action::Look(List::Sound))
        );
    }

    #[test]
    fn the_app_route_is_separate_from_the_system_output_on_a_small_screen() {
        let mut screen = with_routes();
        screen.size = vec2(320., 340.);
        screen.frame(vec![]);
        let app = screen.status.playback[0].clone();
        let chooser = Spot::AppOutput(app.first());
        assert!(screen.at(chooser).bottom() < screen.at(Spot::AppVolume(app.first())).top());
        assert_eq!(screen.click(chooser), Outcome::Stay);
        let current = Spot::Destination(app.first(), 4);
        let other = Spot::Destination(app.first(), 9);
        let card = screen.view.card.unwrap().0;
        assert!(card.contains_rect(screen.at(other)));
        assert!(
            screen.at(other).bottom()
                < screen
                    .at(Spot::AppOutput(screen.status.playback[1].first()))
                    .top()
        );
        assert_eq!(screen.click(current), Outcome::Stay);
        assert!(screen.view.choosing.is_none());
        screen.click(chooser);
        assert_eq!(
            screen.click(other),
            Outcome::Act(Action::Route(app.target, screen.status.sinks[1].clone()))
        );
        assert!(screen.view.choosing.is_none());
        screen.size = vec2(1280., 720.);
        screen.frame(vec![]);
        assert_eq!(screen.click(Spot::Row(1)), Outcome::Act(Action::Output(77)));
    }

    fn with_routes() -> Screen {
        let mut screen = Screen::new();
        screen.click(Spot::Sound);
        screen.status.playback = crate::mixer::parse(
            r#"[
            {"index":11,"client":3,"sink":4,"mute":true,"volume":{"mono":{"value":8192}},
             "properties":{"application.name":"Llamada"}},
            {"index":17,"client":5,"sink":9,"mute":false,"volume":{"mono":{"value":8192}},
             "properties":{"application.name":"Vinilo"}}
        ]"#,
        )
        .apps;
        screen.status.sinks = crate::mixer::sinks(
            r#"[
            {"index":4,"name":"speakers","description":"Altavoces"},
            {"index":9,"name":"bt","description":"Auriculares"}
        ]"#,
        );
        screen.status.sound.outputs = vec![
            Device {
                id: 54,
                name: "Altavoces".into(),
                current: true,
            },
            Device {
                id: 77,
                name: "Auriculares".into(),
                current: false,
            },
        ];
        screen.frame(vec![]);
        screen
    }

    #[test]
    fn escape_and_folding_sound_dismiss_the_app_chooser() {
        let mut screen = with_routes();
        let first = screen.status.playback[0].first();
        let next = screen.status.playback[1].first();
        screen.click(Spot::AppOutput(first));
        screen.click(Spot::AppOutput(next));
        assert!(
            screen
                .view
                .spots
                .iter()
                .all(|(s, _)| *s != Spot::Destination(first, 9))
        );
        assert!(
            screen
                .view
                .spots
                .iter()
                .any(|(s, _)| *s == Spot::Destination(next, 9))
        );
        assert_eq!(screen.frame(vec![key(Key::Escape)]), Outcome::Stay);
        assert!(screen.view.choosing.is_none());
        assert!(screen.view.sound_open());
        assert!(screen.at(Spot::AppOutput(next)).is_positive());
        screen.frame(vec![]);
        screen.click(Spot::AppOutput(first));
        screen.click(Spot::Sound);
        assert!(screen.view.choosing.is_none());
        assert_eq!(screen.frame(vec![key(Key::Escape)]), Outcome::Close);
    }

    #[test]
    fn a_replaced_headset_cannot_receive_a_press_started_on_the_old_one() {
        let mut screen = with_routes();
        let stream = screen.status.playback[0].first();
        screen.click(Spot::AppOutput(stream));
        let pos = screen.at(Spot::Destination(stream, 9)).center();
        let click = |pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(pos)]);
        assert_eq!(screen.frame(vec![click(true)]), Outcome::Stay);
        screen.status.sinks = crate::mixer::sinks(
            r#"[
            {"index":4,"name":"speakers","description":"Altavoces"},
            {"index":9,"name":"replacement","description":"Auriculares"}
        ]"#,
        );
        assert_eq!(screen.frame(vec![click(false)]), Outcome::Stay);
        assert!(screen.view.choosing.is_none());
        screen.status.sinks.pop();
        screen.frame(vec![]);
        assert!(
            !screen
                .view
                .spots
                .iter()
                .any(|(s, _)| matches!(s, Spot::AppOutput(_)))
        );
        assert!(screen.at(Spot::AppVolume(stream)).is_positive());
    }

    #[test]
    fn the_app_slider_and_mute_button_target_only_their_own_row() {
        let mut screen = Screen::new();
        let app = crate::mixer::parse(
            r#"[{"index":4,"client":"12","mute":true,
            "volume":{"mono":{"value":8192}},
            "properties":{"application.name":"Juego"}}]"#,
        )
        .apps
        .remove(0);
        let mute = Spot::AppMute(app.first());
        let volume = Spot::AppVolume(app.first());
        screen.click(Spot::Sound);
        screen.status.playback.push(app.clone());
        screen.frame(vec![]);
        assert!(screen.at(Spot::Volume).bottom() < screen.at(mute).top());
        assert!(screen.at(mute).right() < screen.at(volume).left());
        assert_eq!(
            screen.click(mute),
            Outcome::Act(Action::Mix(app.target.clone(), Change::Mute(false)))
        );
        assert_eq!(
            screen.click(volume),
            Outcome::Act(Action::Mix(app.target, Change::Volume(50)))
        );
        screen.click(Spot::Sound);
        assert!(
            !screen
                .view
                .spots
                .iter()
                .any(|(s, _)| *s == mute || *s == volume)
        );
    }

    #[test]
    fn the_sound_goes_where_it_is_told() {
        let mut screen = Screen::new();
        assert_eq!(
            screen.click(Spot::Sound),
            Outcome::Act(Action::Look(List::Sound))
        );
        let device = |id, current| Device {
            id,
            name: format!("{id}"),
            current,
        };
        screen.status.sound = Devices {
            outputs: vec![device(1, true), device(2, false)],
            inputs: vec![device(3, true), device(4, false)],
        };
        screen.frame(Vec::new());
        assert_eq!(screen.click(Spot::Row(1)), Outcome::Act(Action::Output(2)));
        // The one already in use has nothing to change.
        assert_eq!(screen.click(Spot::Row(2)), Outcome::Stay);
        assert_eq!(screen.click(Spot::Row(3)), Outcome::Act(Action::Input(4)));
        // A second press on the arrow folds the list away.
        assert_eq!(screen.click(Spot::Sound), Outcome::Stay);
        assert!(!screen.view.spots.iter().any(|(s, _)| *s == Spot::Row(0)));
    }

    #[test]
    fn a_drag_from_mute_requests_sound_at_the_new_level() {
        let mut screen = Screen::new();
        screen.status.volume = Some((0.9, true));
        screen.frame(Vec::new());
        let Outcome::Act(Action::RestoreVolume(level)) = screen.click(Spot::Volume) else {
            panic!("missing unmute");
        };
        assert!((level - 0.5).abs() < 0.02);
    }

    #[test]
    fn only_a_confirmed_current_microphone_can_be_switched() {
        let mut screen = Screen::new();
        screen.click(Spot::Sound);
        assert!(screen.view.sound_open());
        screen.status.sound.inputs.push(Device {
            id: 48,
            name: "USB".into(),
            current: true,
        });
        let mic = Spot::Microphone(48);
        screen.frame(Vec::new());
        assert!(!screen.view.spots.iter().any(|(s, _)| *s == mic));
        screen.status.microphone = Some((0.75, false));
        screen.frame(Vec::new());
        assert_eq!(screen.click(mic), Outcome::Act(Action::Mic(48, true)));
        screen.status.mic_pending = true;
        screen.frame(Vec::new());
        assert!(!screen.view.spots.iter().any(|(s, _)| *s == mic));
        screen.status.mic_pending = false;
        screen.status.microphone = Some((0.75, true));
        screen.frame(Vec::new());
        assert_eq!(screen.click(mic), Outcome::Act(Action::Mic(48, false)));
        screen.status.sound.inputs.clear();
        screen.frame(Vec::new());
        assert!(!screen.view.spots.iter().any(|(s, _)| *s == mic));
        screen.click(Spot::Sound);
        assert!(!screen.view.sound_open());
    }

    #[test]
    fn a_small_screen_keeps_settings_fixed_and_the_last_network_reachable() {
        let mut screen = with_networks();
        assert!(screen.view.card.unwrap().0.bottom() < 600.0);
        screen.status.keyboard = Some(("kbd_backlight".into(), 1, 3));
        screen.status.sharing = Some(false);
        screen.size = vec2(320.0, 340.0);
        screen.frame(Vec::new());
        let header = screen.at(Spot::Power);
        let (card, whole) = screen.view.card.unwrap();
        assert!(whole.contains_rect(card));
        assert!(screen.at(Spot::Elsewhere).top() > card.bottom());
        screen.frame(vec![key(Key::PageDown)]);
        screen.frame(Vec::new());
        assert_eq!(screen.at(Spot::Power), header);
        assert!(
            screen.at(Spot::Volume).top() < header.top(),
            "{:?}",
            screen.view.spots
        );
        screen.frame(vec![key(Key::End)]);
        screen.frame(Vec::new());
        assert!(card.contains_rect(screen.at(Spot::Elsewhere)));
        assert_eq!(
            screen.click(Spot::Elsewhere),
            Outcome::Act(Action::Settings)
        );
        assert_eq!(screen.click(Spot::Power), Outcome::Stay);
        assert!(screen.at(Spot::Item(Power::Lock)).top() > header.bottom());
        assert_eq!(
            screen.click(Spot::Item(Power::Lock)),
            Outcome::Act(Action::Power(Power::Lock))
        );
    }

    #[test]
    fn a_rejected_network_password_scrolls_back_into_view() {
        let mut screen = with_networks();
        screen.size = vec2(480.0, 300.0);
        screen.status.failed = Some("Vecino".into());
        screen.frame(Vec::new());
        screen.frame(Vec::new());
        let row = screen.at(Spot::Row(1));
        assert!(row.top() > screen.at(Spot::Settings).bottom());
        assert!(
            row.bottom() + LINE <= screen.view.card.unwrap().0.bottom(),
            "{row:?} {:?}",
            screen.view.card
        );
        screen.frame(vec![key(Key::Home)]);
        screen.frame(Vec::new());
        assert!(screen.at(Spot::Volume).top() > screen.at(Spot::Settings).bottom());
        screen.size = vec2(1280.0, 720.0);
        screen.frame(Vec::new());
        assert!(
            screen
                .view
                .card
                .unwrap()
                .0
                .contains_rect(screen.at(Spot::Elsewhere))
        );
    }

    #[test]
    fn escape_or_a_press_outside_closes() {
        let mut screen = Screen::new();
        assert_eq!(screen.click_at(pos2(100.0, 500.0)), Outcome::Close);
        // A press on the card's own empty room does not.
        let inside = screen.at(Spot::Settings).left_center() - vec2(60.0, 0.0);
        assert_eq!(screen.click_at(inside), Outcome::Stay);
        let escape = Event::Key {
            key: Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(screen.frame(vec![escape]), Outcome::Close);
    }
}
