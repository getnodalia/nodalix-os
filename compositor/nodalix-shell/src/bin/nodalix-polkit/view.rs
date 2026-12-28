// SPDX-License-Identifier: GPL-3.0-or-later
//! What asking for permission looks like: the desktop dimmed and a card in the middle of it
//! saying what wants to be done, with a field for the password.

use egui::{Align2, CursorIcon, FontId, Key, Rect, Sense, Ui, pos2, text::LayoutJob, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::secret::{Entry, Secret};

use crate::helper::Said;

const WIDTH: f32 = 420.0;
const PAD: f32 = 24.0;
const ROW: f32 = 40.0;

#[derive(Debug, PartialEq)]
pub enum Outcome {
    Stay,
    Cancel,
    Answer(Secret),
}

pub struct View {
    pub card: Option<(Rect, Rect)>,
    /// What the program that wants permission says of itself, as polkit words it.
    message: String,
    user: String,
    /// What is being asked and whether the answer is kept out of sight.
    question: Option<(String, bool)>,
    note: Option<String>,
    refused: bool,
    entry: Entry,
    /// What has been written, to show it when it need not be hidden.
    shown: String,
    /// Where "Cancelar" and "Autorizar" were on the last frame.
    buttons: [Rect; 2],
}

impl View {
    pub fn new(message: String, user: String) -> Self {
        Self {
            card: None,
            message,
            user,
            question: None,
            note: None,
            refused: false,
            entry: Entry::default(),
            shown: String::new(),
            buttons: [Rect::NOTHING; 2],
        }
    }

    pub fn hear(&mut self, said: Said) {
        match said {
            Said::Ask { question, hidden } => {
                let question = question.trim().trim_end_matches(':');
                // The system's own module asks in English; anything else is shown as is.
                let question = match question {
                    "Password" => "Contraseña",
                    other => other,
                };
                self.question = Some((question.to_owned(), hidden));
                self.forget();
            }
            Said::Note(note) => {
                self.refused = false;
                self.note = Some(note);
            }
            Said::Verdict(right) => {
                self.question = None;
                self.forget();
                self.refused = !right;
                if !right {
                    self.note = Some("La contraseña no es correcta. Prueba otra vez.".to_owned());
                }
            }
        }
    }

    fn forget(&mut self) {
        self.entry = Entry::default();
        self.shown.clear();
    }

    fn ready(&self) -> bool {
        self.question.is_some() && !self.entry.checking && self.entry.length() > 0
    }

    fn send(&mut self) -> Outcome {
        if !self.ready() {
            return Outcome::Stay;
        }
        self.shown.clear();
        match self.entry.submit() {
            Some(password) => Outcome::Answer(Secret(password)),
            None => Outcome::Stay,
        }
    }

    /// A key, taken before anything else can see what is written.
    pub fn key(&mut self, key: Option<Key>, text: &str) -> Outcome {
        match key {
            Some(Key::Escape) => return Outcome::Cancel,
            _ if self.question.is_none() || self.entry.checking => {}
            Some(Key::Enter) => return self.send(),
            Some(Key::Backspace) => {
                self.entry.erase();
                self.shown.pop();
            }
            _ if !text.is_empty() => {
                if self.refused {
                    self.refused = false;
                    self.note = None;
                }
                self.entry.write(text);
                if matches!(self.question, Some((_, false))) {
                    self.shown.push_str(text);
                }
            }
            _ => {}
        }
        Outcome::Stay
    }

    fn button(&mut self, ui: &Ui, palette: &Palette, area: Rect, label: &str, main: bool) -> bool {
        let enabled = !main || self.ready();
        let sense = if enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let response = ui.interact(area, ui.scope_id().with(label), sense);
        let (fill, ink) = match (enabled, main, response.hovered()) {
            (false, _, _) => (palette.control_bg, palette.text_tertiary),
            (true, true, false) => (palette.accent_default, palette.text_on_accent),
            (true, true, true) => (palette.accent_hover, palette.text_on_accent),
            (true, false, false) => (palette.control_bg, palette.text_primary),
            (true, false, true) => (palette.control_bg_hover, palette.text_primary),
        };
        if enabled && response.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        ui.painter().rect_filled(area, 10.0, color(fill));
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(14.0),
            color(ink),
        );
        enabled && response.clicked()
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette) -> Outcome {
        let whole = ui.max_rect();
        // Everything behind waits.
        ui.painter()
            .rect_filled(whole, 0.0, egui::Color32::from_black_alpha(140));
        let width = (whole.width() - 32.0).clamp(2.0 * PAD + 12.0, WIDTH);
        let inner = width - 2.0 * PAD;
        let words = |text: &str, size: f32, ink| {
            let job = LayoutJob::simple(
                text.to_owned(),
                FontId::proportional(size),
                color(ink),
                inner,
            );
            ui.painter().layout_job(job)
        };
        let title = words("Se necesita permiso", 18.0, palette.text_primary);
        let message = words(&self.message, 14.0, palette.text_primary);
        let asks = self
            .question
            .as_ref()
            .map_or("Un momento…", |(question, _)| question.as_str());
        let asks = words(
            &format!("{asks} de {}", self.user),
            12.0,
            palette.text_secondary,
        );
        let note = self
            .note
            .as_ref()
            .map(|note| words(note, 12.0, palette.status_danger_fg));
        let noted = note.as_ref().map_or(0.0, |note| note.size().y + 10.0);
        let height = PAD
            + title.size().y
            + 12.0
            + message.size().y
            + 18.0
            + asks.size().y
            + 6.0
            + ROW
            + 10.0
            + noted
            + 8.0
            + ROW
            + PAD;
        let card = Rect::from_center_size(whole.center(), vec2(width, height));
        self.card = Some((card, whole));
        ui.painter()
            .add(nodalix_shell::theme::card(ui.ctx(), card, palette));
        let left = card.left() + PAD;
        let mut top = card.top() + PAD;
        for (galley, after) in [(title, 12.0), (message, 18.0), (asks, 6.0)] {
            let tall = galley.size().y;
            ui.painter()
                .galley(pos2(left, top), galley, egui::Color32::WHITE);
            top += tall + after;
        }
        let field = Rect::from_min_size(pos2(left, top), vec2(inner, ROW));
        nodalix_shell::theme::password_field(ui, field, palette, self.refused);
        let at = field.left_center() + vec2(14.0, 0.0);
        if self.shown.is_empty() {
            nodalix_shell::theme::password_dots(ui, field, palette, self.entry.length(), false);
        } else {
            ui.painter().with_clip_rect(field.shrink(8.0)).text(
                at,
                Align2::LEFT_CENTER,
                &self.shown,
                FontId::proportional(14.0),
                color(palette.text_primary),
            );
        }
        top += ROW + 10.0;
        if let Some(note) = note {
            ui.painter()
                .galley(pos2(left, top), note, egui::Color32::WHITE);
            top += noted;
        }
        top += 8.0;
        let half = (inner - 10.0) / 2.0;
        let cancel = Rect::from_min_size(pos2(left, top), vec2(half, ROW));
        let accept = cancel.translate(vec2(half + 10.0, 0.0));
        self.buttons = [cancel, accept];
        if self.button(ui, palette, cancel, "Cancelar", false) {
            return Outcome::Cancel;
        }
        let action = if self.entry.checking {
            "Comprobando…"
        } else {
            "Autorizar"
        };
        if self.button(ui, palette, accept, action, true) {
            return self.send();
        }
        Outcome::Stay
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    fn view() -> View {
        View::new("Hace falta permiso".into(), "daniel".into())
    }

    fn asked(view: &mut View) {
        view.hear(Said::Ask {
            question: "Password: ".into(),
            hidden: true,
        });
    }

    fn write(view: &mut View, text: &str) {
        for letter in text.chars() {
            assert_eq!(view.key(None, &letter.to_string()), Outcome::Stay);
        }
    }

    fn secret(text: &str) -> Outcome {
        Outcome::Answer(Secret(text.to_owned().into()))
    }

    #[test]
    fn what_is_written_is_handed_over_once() {
        let mut view = view();
        // Nothing is taken before something has been asked.
        write(&mut view, "x");
        assert_eq!(view.key(Some(Key::Enter), ""), Outcome::Stay);
        asked(&mut view);
        write(&mut view, "clavex");
        view.key(Some(Key::Backspace), "");
        assert_eq!(view.key(Some(Key::Enter), ""), secret("clave"));
        assert_eq!(view.key(Some(Key::Enter), ""), Outcome::Stay);
    }

    #[test]
    fn a_refusal_is_said_and_it_can_be_tried_again() {
        let mut view = view();
        asked(&mut view);
        write(&mut view, "mala");
        view.key(Some(Key::Enter), "");
        view.hear(Said::Verdict(false));
        assert!(
            view.note
                .as_deref()
                .is_some_and(|note| note.contains("no es"))
        );
        asked(&mut view);
        assert!(view.refused);
        assert!(!view.ready());
        write(&mut view, "buena");
        assert!(!view.refused);
        assert!(view.note.is_none());
        assert!(view.ready());
        assert_eq!(view.key(Some(Key::Enter), ""), secret("buena"));
    }

    #[test]
    fn a_blank_or_pending_request_cannot_be_submitted() {
        let mut view = view();
        asked(&mut view);
        assert!(!view.ready());
        assert_eq!(view.send(), Outcome::Stay);
        write(&mut view, "a");
        assert!(view.ready());
        assert_eq!(view.send(), secret("a"));
        assert!(!view.ready());
        assert_eq!(view.send(), Outcome::Stay);
    }

    #[test]
    fn escape_gives_up() {
        assert_eq!(view().key(Some(Key::Escape), ""), Outcome::Cancel);
    }

    fn click(view: &mut View, ctx: &egui::Context, at: Pos2) -> Outcome {
        let palette = Mode::Light.palette_with(Accent::Nodalix);
        let mut outcome = Outcome::Stay;
        let mut frame = |events| {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, 720.0))),
                events,
                ..RawInput::default()
            };
            let mut run = ctx.run_ui(input, |ui| {
                let shown = view.show(ui, &palette);
                if shown != Outcome::Stay {
                    outcome = shown;
                }
            });
            run.textures_delta.clear();
        };
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![button(true)]);
        frame(vec![button(false)]);
        outcome
    }

    #[test]
    fn the_buttons_do_what_they_say() {
        let ctx = egui::Context::default();
        let mut view = view();
        asked(&mut view);
        write(&mut view, "clave");
        click(&mut view, &ctx, Pos2::ZERO);
        let [cancel, accept] = view.buttons;
        assert_eq!(click(&mut view, &ctx, accept.center()), secret("clave"));
        assert_eq!(click(&mut view, &ctx, cancel.center()), Outcome::Cancel);
    }
}
