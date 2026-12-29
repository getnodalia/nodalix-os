// SPDX-License-Identifier: GPL-3.0-or-later
//! What a notification looks like: a card under the middle of the bar, one below another.

use std::{cell::Cell, collections::HashMap, rc::Rc, time::Instant};

use egui::{
    Color32, FontId, Rect, Sense, Stroke, TextureHandle, TextureOptions, Ui, UiBuilder,
    emath::TSTransform, pos2, text::LayoutJob, vec2,
};
use nodalia_theme::{Palette, Rgba, for_egui::color};
use nodui_core::{
    geometry::Point,
    reactive::Signal,
    scene::{Color, TextStyle},
    view::{Align, FrameStyle, button, frame, row_with, stack, styled_text},
};
use nodui_egui::Host;

use crate::model::Notice;

pub const WIDTH: f32 = 380.0;
/// The room between the bar and the first card, and between cards.
const GAP: f32 = 8.0;
const PAD: f32 = 12.0;
const ICON: f32 = 36.0;
const CLOSE: f32 = 24.0;
const BUTTON: f32 = 28.0;
const ACTION_PAD: f32 = 8.0;
/// How long a card takes to arrive, in seconds.
const ARRIVAL: f32 = 0.2;

/// What the person asked of a notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Click {
    Dismiss(u32),
    /// One of its actions, by its key; `default` for the card itself.
    Act(u32, String),
}

/// Draws a notification's icon to the given side, in pixels.
pub type Draw<'a> = dyn FnMut(&Notice, u32) -> Option<Vec<u8>> + 'a;

/// Where a card and its buttons were on the last frame.
#[derive(Clone, Debug)]
pub struct Card {
    pub id: u32,
    pub area: Rect,
    /// For the tests, which press them.
    #[cfg_attr(not(test), allow(dead_code))]
    pub close: Rect,
    pub buttons: Vec<Rect>,
}

#[derive(Clone, Copy, PartialEq)]
struct ActionColors {
    text: Color,
    idle: Color,
    hover: Color,
    pressed: Color,
}

impl From<&Palette> for ActionColors {
    fn from(p: &Palette) -> Self {
        let rgba = |c: Rgba| Color::rgba(c.r, c.g, c.b, c.a);
        Self {
            text: rgba(p.text_primary),
            idle: rgba(p.control_bg),
            hover: rgba(p.control_bg_hover),
            pressed: rgba(p.control_bg_pressed),
        }
    }
}

/// Each action keeps its pointer capture and label until the notification is replaced.
struct Action {
    host: Host,
    label: Rc<str>,
    fired: Rc<Cell<bool>>,
    colors: Signal<ActionColors>,
}

impl Action {
    fn new(label: &str, palette: &Palette) -> Self {
        let fired = Rc::new(Cell::new(false));
        let send = Rc::clone(&fired);
        let colors = Signal::new(ActionColors::from(palette));
        let bg = colors.clone();
        let fg = colors.clone();
        let label: Rc<str> = Rc::from(label);
        let full = Rc::clone(&label);
        let host = Host::new(button(
            Rc::clone(&label),
            move || send.set(true),
            move |state| {
                let text = styled_text(label, TextStyle::new(13.0).one_line(), move || {
                    fg.get().text
                });
                frame(
                    Point::new(ACTION_PAD, 0.0),
                    move || {
                        let c = bg.get();
                        FrameStyle {
                            fill: if state.pressed.get() {
                                c.pressed
                            } else if state.hovered.get() || state.focused.get() {
                                c.hover
                            } else {
                                c.idle
                            },
                            radius: 8.0,
                            ..Default::default()
                        }
                    },
                    row_with(0.0, Align::Center, [stack(Align::Center, [text]).flex(1.0)]),
                )
            },
        ));
        Self {
            host,
            label: full,
            fired,
            colors,
        }
    }

    fn show(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        area: Rect,
        lift: egui::Vec2,
        opacity: f32,
    ) -> bool {
        self.colors.set(ActionColors::from(palette));
        // Only the paint moves. The target stays put throughout the entrance.
        ui.set_clip_rect(area.intersect(ui.clip_rect()));
        ui.multiply_opacity(opacity);
        let response = ui
            .with_visual_transform(TSTransform::from_translation(lift), |ui| {
                self.host.show(ui, area.size())
            })
            .inner;
        if response.hovered() {
            let width = ui
                .painter()
                .layout_no_wrap(
                    self.label.to_string(),
                    FontId::proportional(13.0),
                    Color32::WHITE,
                )
                .size()
                .x;
            if width > area.width() - 2.0 * ACTION_PAD {
                response.on_hover_text(self.label.as_ref());
            }
        }
        self.fired.take()
    }
}

struct Seen {
    since: Instant,
    icon: Option<TextureHandle>,
    drawn: bool,
    actions: Vec<Action>,
}

#[derive(Default)]
pub struct View {
    seen: HashMap<u32, Seen>,
    pub cards: Vec<Card>,
    /// The pointer is on a card.
    pub hovered: bool,
}

impl View {
    pub fn refresh_icons(&mut self) {
        // Keep the notification lifetime and arrival time.
        for seen in self.seen.values_mut() {
            seen.icon = None;
            seen.drawn = false;
        }
    }

    /// How tall the surface has to be for what was last drawn; 0 with nothing to show.
    pub fn height(&self) -> f32 {
        self.cards.last().map_or(0.0, |card| card.area.bottom())
    }

    /// Forgets what it kept about one, so that a new text or icon is read again.
    pub fn forget(&mut self, id: u32) {
        self.seen.remove(&id);
    }

    pub fn show<'a>(
        &mut self,
        ui: &mut Ui,
        palette: &Palette,
        notices: impl Iterator<Item = &'a Notice>,
        draw: &mut Draw<'_>,
    ) -> Option<Click> {
        let mut clicked = None;
        let mut top = GAP;
        self.cards.clear();
        self.hovered = false;
        for notice in notices {
            let seen = self.seen.entry(notice.id).or_insert_with(|| Seen {
                since: Instant::now(),
                icon: None,
                drawn: false,
                actions: notice
                    .actions
                    .iter()
                    .map(|(_, label)| Action::new(label, palette))
                    .collect(),
            });
            if !seen.drawn {
                seen.drawn = true;
                seen.icon = texture(ui, notice, draw);
            }
            let arrived = if ui.ctx().global_style().animation_time > 0.0 {
                (seen.since.elapsed().as_secs_f32() / ARRIVAL).min(1.0)
            } else {
                1.0
            };
            if arrived < 1.0 {
                ui.ctx().request_repaint();
            }
            let arrived = 1.0 - (1.0 - arrived).powi(3);
            let icon = seen.icon.clone();

            let left = if icon.is_some() {
                PAD + ICON + PAD
            } else {
                PAD + 4.0
            };
            let room = WIDTH - left - PAD - CLOSE;
            let line = |text: &str, size: f32, ink, rows| {
                let mut job = LayoutJob::simple(
                    text.to_owned(),
                    FontId::proportional(size),
                    color(ink),
                    room,
                );
                job.wrap.max_rows = rows;
                ui.painter().layout_job(job)
            };
            let summary = line(&notice.summary, 14.0, palette.text_primary, 1);
            let body = (!notice.body.is_empty())
                .then(|| line(&notice.body, 13.0, palette.text_secondary, 3));
            let text = summary.size().y + body.as_ref().map_or(0.0, |body| body.size().y + 2.0);
            let buttons = if notice.actions.is_empty() {
                0.0
            } else {
                BUTTON + GAP
            };
            // Without an icon a single line needs no more than its own height.
            let inner = if icon.is_some() {
                text.max(ICON)
            } else {
                text.max(CLOSE - 4.0)
            };
            let height = inner + 2.0 * PAD + buttons;
            let area = Rect::from_min_size(pos2(0.0, top), vec2(WIDTH, height));
            top = area.bottom() + GAP;

            // It comes down a little as it fades in; its buttons are already in place.
            let fade = |ink| color(ink).gamma_multiply(arrived);
            let lift = vec2(0.0, -12.0 * (1.0 - arrived));
            ui.painter().add(nodalix_shell::theme::material(
                ui.ctx(),
                area.translate(lift),
                16,
                palette.surface_raised,
                nodalix_shell::theme::Finish::Notice,
                arrived,
            ));
            let response = ui.interact(area, ui.scope_id().with(notice.id), Sense::click());
            self.hovered |= ui.rect_contains_pointer(area);
            if response.clicked() {
                clicked = Some(if notice.opens {
                    Click::Act(notice.id, "default".to_owned())
                } else {
                    Click::Dismiss(notice.id)
                });
            }
            if let Some(icon) = icon {
                let place = Rect::from_min_size(area.min + vec2(PAD, PAD), vec2(ICON, ICON));
                egui::Image::new(&icon)
                    .corner_radius(8)
                    .tint(Color32::WHITE.gamma_multiply(arrived))
                    .paint_at(ui, place.translate(lift));
            }
            let mut at = area.min + vec2(left, PAD) + lift;
            let lines = summary.size().y;
            ui.painter()
                .galley_with_override_text_color(at, summary, fade(palette.text_primary));
            if let Some(body) = body {
                at.y += lines + 2.0;
                ui.painter().galley_with_override_text_color(
                    at,
                    body,
                    fade(palette.text_secondary),
                );
            }

            let close = Rect::from_min_size(
                pos2(area.right() - PAD - CLOSE + 4.0, area.top() + PAD - 4.0),
                vec2(CLOSE, CLOSE),
            );
            let response = ui.interact(close, ui.scope_id().with((notice.id, "x")), Sense::click());
            if response.hovered() {
                ui.painter().circle_filled(
                    close.center(),
                    CLOSE / 2.0,
                    fade(palette.control_bg_hover),
                );
            }
            let ink = Stroke::new(1.5, fade(palette.text_secondary));
            for end in [vec2(4.0, 4.0), vec2(4.0, -4.0)] {
                ui.painter()
                    .line_segment([close.center() - end, close.center() + end], ink);
            }
            if response.clicked() {
                clicked = Some(Click::Dismiss(notice.id));
            }

            let mut card = Card {
                id: notice.id,
                area,
                close,
                buttons: Vec::new(),
            };
            let count = notice.actions.len().max(1) as f32;
            let width = (WIDTH - 2.0 * PAD - (count - 1.0) * GAP) / count;
            for (index, ((key, _), action)) in
                notice.actions.iter().zip(&mut seen.actions).enumerate()
            {
                let button = Rect::from_min_size(
                    pos2(
                        PAD + index as f32 * (width + GAP),
                        area.bottom() - PAD - BUTTON,
                    ),
                    vec2(width, BUTTON),
                );
                let mut child = ui.new_child(
                    UiBuilder::new()
                        .id_salt(("action", notice.id, index, key))
                        .max_rect(button),
                );
                if action.show(&mut child, palette, button, lift, arrived) {
                    clicked = Some(Click::Act(notice.id, key.clone()));
                }
                card.buttons.push(button);
            }
            self.cards.push(card);
        }
        let cards = &self.cards;
        self.seen
            .retain(|id, _| cards.iter().any(|card| card.id == *id));
        clicked
    }
}

/// The picture that came with it, or else its icon.
fn texture(ui: &Ui, notice: &Notice, draw: &mut Draw<'_>) -> Option<TextureHandle> {
    let image = match &notice.picture {
        Some(picture) => egui::ColorImage::from_rgba_unmultiplied(picture.size, &picture.rgba),
        None => {
            let side = (ICON * ui.ctx().pixels_per_point()).round() as u32;
            let pixels = draw(notice, side)?;
            let size = [side as usize, side as usize];
            egui::ColorImage::from_rgba_premultiplied(size, &pixels)
        }
    };
    let name = format!("notice-{}", notice.id);
    Some(ui.ctx().load_texture(name, image, TextureOptions::LINEAR))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    struct Screen {
        ctx: egui::Context,
        view: View,
        notices: Vec<Notice>,
    }

    impl Screen {
        fn new() -> Self {
            let notices = vec![
                Notice {
                    id: 1,
                    summary: "Correo nuevo".into(),
                    body: "Un texto\nen dos líneas".into(),
                    opens: true,
                    actions: vec![("reply".into(), "Responder".into())],
                    ..Notice::default()
                },
                Notice {
                    id: 2,
                    summary: "Copiado".into(),
                    ..Notice::default()
                },
            ];
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::default(),
                notices,
            };
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Option<Click> {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(WIDTH, 600.0))),
                events,
                ..RawInput::default()
            };
            let mut clicked = None;
            let mut frame = self.ctx.run_ui(input, |ui| {
                clicked = self
                    .view
                    .show(ui, &palette, self.notices.iter(), &mut |_, _| None);
            });
            frame.textures_delta.clear();
            clicked
        }

        fn click(&mut self, at: Pos2) -> Option<Click> {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.frame(vec![Event::PointerMoved(at)]);
            self.frame(vec![button(true)]);
            self.frame(vec![button(false)])
        }
    }

    #[test]
    fn cards_stack_below_the_bar() {
        let screen = Screen::new();
        let [first, second] = [0, 1].map(|i| screen.view.cards[i].area);
        assert_eq!(first.top(), GAP);
        assert_eq!(second.top(), first.bottom() + GAP);
        // The one with a body and a button is taller.
        assert!(first.height() > second.height() + BUTTON);
        assert_eq!(screen.view.height(), second.bottom());
    }

    #[test]
    fn a_card_opens_closes_or_runs_its_action() {
        let mut screen = Screen::new();
        let cards = screen.view.cards.clone();
        let text = cards[0].area.left_top() + vec2(100.0, 20.0);
        assert_eq!(screen.click(text), Some(Click::Act(1, "default".into())));
        assert_eq!(
            screen.click(cards[0].buttons[0].center()),
            Some(Click::Act(1, "reply".into()))
        );
        assert_eq!(
            screen.click(cards[0].close.center()),
            Some(Click::Dismiss(1))
        );
        // With nothing to open, a press just puts it away.
        assert_eq!(
            screen.click(cards[1].area.left_center() + vec2(100.0, 0.0)),
            Some(Click::Dismiss(2))
        );
        assert!(screen.view.hovered);
        screen.frame(vec![Event::PointerGone]);
        screen.frame(Vec::new());
        assert!(!screen.view.hovered);
    }

    #[test]
    fn long_action_labels_keep_their_own_keys_and_targets() {
        let mut screen = Screen::new();
        screen.notices[0].actions = vec![
            ("read".into(), "Marcar todo como leído".into()),
            ("reply".into(), "Responder a todos los contactos".into()),
            ("save".into(), "Guardar en otra carpeta".into()),
        ];
        screen.view.forget(1);
        screen.frame(vec![]);
        screen.frame(vec![]);
        let card = screen.view.cards[0].clone();
        assert_eq!(card.buttons.len(), 3);
        for (area, key) in card.buttons.iter().zip(["read", "reply", "save"]) {
            assert!(card.area.contains_rect(*area));
            assert_eq!(screen.click(area.center()), Some(Click::Act(1, key.into())));
        }
        let button = card.buttons[0].center();
        let press = |pressed| Event::PointerButton {
            pos: button,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        screen.frame(vec![Event::PointerMoved(button)]);
        screen.frame(vec![press(true)]);
        // Replacing a notice between down and up must discard the old press.
        screen.notices[0].actions[0] = ("archive".into(), "Archivar".into());
        screen.view.forget(1);
        assert_eq!(screen.frame(vec![press(false)]), None);
        assert_eq!(screen.click(button), Some(Click::Act(1, "archive".into())));
    }

    #[test]
    fn with_nothing_to_say_it_takes_no_room() {
        let mut screen = Screen::new();
        screen.notices.clear();
        screen.frame(Vec::new());
        assert_eq!(screen.view.height(), 0.0);
    }
}
