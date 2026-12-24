// SPDX-License-Identifier: GPL-3.0-or-later
//! What quick settings looks like: a card under the right end of the bar.

use egui::{
    Align2, CursorIcon, FontId, Key, Modifiers, Rect, Response, Sense, Stroke, StrokeKind, Ui,
    pos2, vec2,
};
use nodalia_theme::{Palette, for_egui::color};

use crate::system::{Action, Power, Status, next_profile};

const WIDTH: f32 = 360.0;
const MARGIN: f32 = 8.0;
const PAD: f32 = 16.0;
const ROW: f32 = 36.0;
const GAP: f32 = 8.0;
const TILE: f32 = 52.0;
/// The lowest the screen's light goes, so that it is never left black.
const DARKEST: f32 = 0.05;

/// The things that can be pressed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Spot {
    Mute,
    Volume,
    Light,
    Wifi,
    Bluetooth,
    Dark,
    Quiet,
    Profile,
    Settings,
    Power,
    Item(Power),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Close,
    Act(Action),
}

#[derive(Default)]
pub struct View {
    /// The list of ways to stop is open.
    stopping: bool,
    /// Which of them has had its first press.
    armed: Option<Power>,
    /// Where each thing was on the last frame.
    pub spots: Vec<(Spot, Rect)>,
}

impl View {
    fn spot(&mut self, ui: &Ui, spot: Spot, area: Rect, sense: Sense) -> Response {
        self.spots.push((spot, area));
        ui.interact(area, ui.scope_id().with(format!("{spot:?}")), sense)
            .on_hover_cursor(CursorIcon::PointingHand)
    }

    /// A round button of the top row.
    fn round(&mut self, ui: &Ui, palette: &Palette, spot: Spot, area: Rect, on: bool) -> bool {
        let response = self.spot(ui, spot, area, Sense::click());
        let fill = if on || response.hovered() {
            palette.control_bg_hover
        } else {
            palette.control_bg
        };
        ui.painter()
            .circle_filled(area.center(), area.width() / 2.0, color(fill));
        response.clicked()
    }

    /// A bar that fills up to `level`. Returns where it is pressed or dragged to.
    fn slider(
        &mut self,
        ui: &Ui,
        palette: &Palette,
        spot: Spot,
        area: Rect,
        level: f32,
    ) -> Option<f32> {
        let response = self.spot(ui, spot, area, Sense::click_and_drag());
        let track = Rect::from_center_size(area.center(), vec2(area.width(), 6.0));
        ui.painter()
            .rect_filled(track, 3.0, color(palette.control_track));
        let x = track.left() + track.width() * level.clamp(0.0, 1.0);
        ui.painter().rect_filled(
            Rect::from_min_max(track.min, pos2(x, track.bottom())),
            3.0,
            color(palette.accent_default),
        );
        ui.painter().circle(
            pos2(x, track.center().y),
            9.0,
            color(palette.surface_raised),
            Stroke::new(1.0, color(palette.border_strong)),
        );
        let pressed = response.is_pointer_button_down_on() || response.clicked();
        let at = response.interact_pointer_pos().filter(|_| pressed)?;
        Some(((at.x - track.left()) / track.width()).clamp(0.0, 1.0))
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
        title: &str,
        state: &str,
    ) -> bool {
        let response = self.spot(ui, spot, area, Sense::click());
        let fill = match (on, response.hovered()) {
            (true, false) => palette.accent_default,
            (true, true) => palette.accent_hover,
            (false, true) => palette.control_bg_hover,
            (false, false) => palette.control_bg,
        };
        let (ink, soft) = if on {
            (palette.text_on_accent, palette.text_on_accent)
        } else {
            (palette.text_primary, palette.text_secondary)
        };
        ui.painter().rect_filled(area, 14.0, color(fill));
        let painter = ui.painter().with_clip_rect(area.shrink(8.0));
        painter.text(
            area.left_top() + vec2(14.0, 10.0),
            Align2::LEFT_TOP,
            title,
            FontId::proportional(14.0),
            color(ink),
        );
        painter.text(
            area.left_bottom() + vec2(14.0, -9.0),
            Align2::LEFT_BOTTOM,
            state,
            FontId::proportional(12.0),
            color(soft),
        );
        response.clicked()
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, status: &Status) -> Outcome {
        self.spots.clear();
        let whole = ui.max_rect();
        let outside = ui.interact(whole, ui.scope_id().with("outside"), Sense::click());
        if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            return Outcome::Close;
        }
        let left = whole.right() - WIDTH - MARGIN + PAD;
        let width = WIDTH - 2.0 * PAD;
        let mut top = whole.top() + MARGIN + PAD;
        // Drawn once its height is known.
        let background = ui.painter().add(egui::Shape::Noop);
        let mut outcome = Outcome::Stay;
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
        ui.painter().text(
            pos2(left, top + ROW / 2.0),
            Align2::LEFT_CENTER,
            about,
            FontId::proportional(13.0),
            color(palette.text_secondary),
        );
        let settings = circle(2.0 * ROW + GAP);
        if self.round(ui, palette, Spot::Settings, settings, false) {
            outcome = act(Action::Settings);
        }
        gear(ui, palette, settings);
        let power = circle(ROW);
        if self.round(ui, palette, Spot::Power, power, self.stopping) {
            self.stopping = !self.stopping;
            self.armed = None;
            ui.ctx().request_repaint();
        }
        power_mark(ui, palette, power);
        top += ROW + GAP;

        if self.stopping {
            let ways = [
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
                    // Suspending loses nothing.
                    if armed || way == Power::Suspend {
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
                Rect::from_min_size(pos2(left + ROW + 12.0, top), vec2(width - ROW - 22.0, ROW)),
            )
        };
        if let Some((level, muted)) = status.volume {
            let (button, bar) = row(top);
            if self.round(ui, palette, Spot::Mute, button, muted) {
                outcome = act(Action::Mute(!muted));
            }
            speaker(ui, palette, button, muted);
            let shown = if muted { 0.0 } else { level };
            if let Some(level) = self.slider(ui, palette, Spot::Volume, bar, shown)
                // Programs are told in hundredths, and only of a change.
                && (level * 100.0).round() != (shown * 100.0).round()
            {
                outcome = act(Action::Volume(level));
            }
            top += ROW + GAP;
        }
        if let Some((device, light, most)) = &status.brightness {
            let (mark, bar) = row(top);
            sun(ui, palette, mark);
            let level = *light as f32 / *most as f32;
            if let Some(level) = self.slider(ui, palette, Spot::Light, bar, level) {
                let value = (level.max(DARKEST) * *most as f32).round() as u32;
                if value != *light {
                    outcome = act(Action::Brightness(device.clone(), value));
                }
            }
            top += ROW + GAP;
        }

        let tile_width = (width - GAP) / 2.0;
        let mut placed = 0;
        let mut next = || {
            let area = Rect::from_min_size(
                pos2(
                    left + (placed % 2) as f32 * (tile_width + GAP),
                    top + (placed / 2) as f32 * (TILE + GAP),
                ),
                vec2(tile_width, TILE),
            );
            placed += 1;
            area
        };
        if let Some(on) = status.wifi {
            let name = match &status.network {
                Some((name, false)) if on => name.as_str(),
                _ if on => "Sin conexión",
                _ => "Desactivado",
            };
            if self.tile(ui, palette, Spot::Wifi, next(), on, "Wi-Fi", name) {
                outcome = act(Action::Wifi(!on));
            }
        }
        let said = |on| if on { "Activado" } else { "Desactivado" };
        if let Some(on) = status.bluetooth
            && {
                let area = next();
                self.tile(
                    ui,
                    palette,
                    Spot::Bluetooth,
                    area,
                    on,
                    "Bluetooth",
                    said(on),
                )
            }
        {
            outcome = act(Action::Bluetooth(!on));
        }
        let dark = status.dark;
        if self.tile(
            ui,
            palette,
            Spot::Dark,
            next(),
            dark,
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
            if self.tile(ui, palette, Spot::Profile, area, false, "Energía", says) {
                outcome = act(Action::Profile(next_profile(profile).to_owned()));
            }
        }
        let rows = (placed as f32 / 2.0).ceil();
        top += rows * (TILE + GAP) - GAP + PAD;

        let card = Rect::from_min_max(
            pos2(left - PAD, whole.top() + MARGIN),
            pos2(left + width + PAD, top),
        );
        ui.painter().set(
            background,
            egui::Shape::Rect(egui::epaint::RectShape::new(
                card,
                20.0,
                color(palette.surface_panel),
                Stroke::new(1.0, color(palette.border_default)),
                StrokeKind::Inside,
            )),
        );
        let past = |at: egui::Pos2| !card.contains(at);
        if outside.clicked() && outside.interact_pointer_pos().is_some_and(past) {
            return Outcome::Close;
        }
        outcome
    }
}

/// A cog: a ring with teeth.
fn gear(ui: &Ui, palette: &Palette, area: Rect) {
    let ink = Stroke::new(2.0, color(palette.text_primary));
    let centre = area.center();
    ui.painter().circle_stroke(centre, 5.0, ink);
    for tooth in 0..8 {
        let angle = tooth as f32 * std::f32::consts::FRAC_PI_4;
        let way = vec2(angle.cos(), angle.sin());
        ui.painter()
            .line_segment([centre + way * 5.0, centre + way * 8.5], ink);
    }
}

/// The sign of power: a broken ring with a line through the gap.
fn power_mark(ui: &Ui, palette: &Palette, area: Rect) {
    let ink = Stroke::new(2.0, color(palette.text_primary));
    let centre = area.center() + vec2(0.0, 1.0);
    let ring: Vec<_> = (0..=24)
        .map(|step| {
            // From just right of the top, all the way round to just left of it.
            let angle = -1.0 + step as f32 / 24.0 * 5.14;
            centre + vec2(angle.cos(), angle.sin()) * 7.0
        })
        .collect();
    ui.painter().add(egui::Shape::line(ring, ink));
    ui.painter()
        .line_segment([centre - vec2(0.0, 9.0), centre - vec2(0.0, 1.0)], ink);
}

fn speaker(ui: &Ui, palette: &Palette, area: Rect, muted: bool) {
    let ink = color(palette.text_primary);
    let centre = area.center();
    let at = |x: f32, y: f32| centre + vec2(x, y);
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            at(-8.0, -3.0),
            at(-4.0, -3.0),
            at(1.0, -7.0),
            at(1.0, 7.0),
            at(-4.0, 3.0),
            at(-8.0, 3.0),
        ],
        ink,
        Stroke::NONE,
    ));
    let line = Stroke::new(1.5, ink);
    if muted {
        ui.painter()
            .line_segment([at(4.0, -3.0), at(9.0, 3.0)], line);
        ui.painter()
            .line_segment([at(4.0, 3.0), at(9.0, -3.0)], line);
    } else {
        ui.painter()
            .line_segment([at(5.0, -3.0), at(5.0, 3.0)], line);
        ui.painter()
            .line_segment([at(8.0, -6.0), at(8.0, 6.0)], line);
    }
}

fn sun(ui: &Ui, palette: &Palette, area: Rect) {
    let ink = color(palette.text_primary);
    let centre = area.center();
    ui.painter().circle_filled(centre, 4.0, ink);
    for ray in 0..8 {
        let angle = ray as f32 * std::f32::consts::FRAC_PI_4;
        let way = vec2(angle.cos(), angle.sin());
        ui.painter().line_segment(
            [centre + way * 6.5, centre + way * 9.0],
            Stroke::new(1.5, ink),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    struct Screen {
        ctx: egui::Context,
        view: View,
        status: Status,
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
                status,
            };
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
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
                Spot::Item(Power::Suspend),
                Spot::Item(Power::Restart),
                Spot::Item(Power::Off),
                Spot::Dark,
                Spot::Quiet,
            ]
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
