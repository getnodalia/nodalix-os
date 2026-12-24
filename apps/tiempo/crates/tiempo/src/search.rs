//! The card to look a town up and add it. The geocoder is only asked on Enter.

use nodalix_nui::dialogs::{heading, sheet};
use nodalix_nui::ndl::creator;
use nodalix_nui::theme::{self, Look};
use nodalix_nui::ui::{
    self, pos2, vec2, Align2, Id, Key, Margin, Modifiers, Role, Sense, Ui, WidgetInfo,
};
use nodalix_online::places::{self, Place};

use crate::i18n::tr;
use crate::net::Trouble;

pub enum Answer {
    Look(String),
    Add(Place),
}

pub struct Search {
    turn: u64,
    pub query: String,
    /// What the card says under the field.
    note: Option<&'static str>,
    found: Vec<Place>,
    fresh: bool,
}

impl Search {
    pub fn new(turn: u64) -> Self {
        Self {
            turn,
            query: String::new(),
            note: Some(tr("Press Enter to search")),
            found: Vec::new(),
            fresh: true,
        }
    }

    /// Takes the answer to `query`, unless something else has been written since.
    pub fn found(&mut self, query: &str, found: Result<Vec<Place>, Trouble>) {
        if self.query.trim() != query {
            return;
        }
        match found {
            Ok(found) => {
                self.note = found.is_empty().then(|| tr("Nothing found."));
                self.found = found;
            }
            Err(Trouble::Off) => self.note = Some(tr("The place search is switched off.")),
            Err(Trouble::Unreachable) => {
                self.note = Some(tr("The place search can't be reached."));
            }
        }
    }

    /// What was decided, and whether to leave.
    pub fn show(&mut self, ctx: &ui::Context, look: &Look) -> (Option<Answer>, bool) {
        let id = Id::unique(("search", self.turn));
        let mut answer = None;
        let mut cancelled = false;
        let left = sheet(ctx, look, id, 420.0, |ui| {
            heading(ui, look, tr("Add a place"));
            let field = self.field(ui, look);
            if field.lost_focus() && ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Enter)) {
                let query = self.query.trim().to_string();
                if !query.is_empty() {
                    self.found.clear();
                    self.note = Some(tr("Searching…"));
                    answer = Some(Answer::Look(query));
                }
                field.request_focus();
            }
            ui.add_space(8.0);
            if let Some(note) = self.note {
                ui.label(ui::RichText::new(note).color(look.quiet()));
            }
            ui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                for place in &self.found {
                    if result(ui, look, place) {
                        answer = Some(Answer::Add(place.clone()));
                    }
                }
            });
            ui.add_space(8.0);
            ui.label(
                ui::RichText::new(places::CREDIT)
                    .font(look.regular(11.0))
                    .color(look.faint()),
            );
            ui.add_space(8.0);
            ui.with_layout(ui::Layout::right_to_left(ui::Align::Center), |ui| {
                cancelled =
                    creator::secondary_button(ui, &look.shared(), tr("Cancel"), true).clicked();
            });
        });
        (answer, left || cancelled)
    }

    fn field(&mut self, ui: &mut Ui, look: &Look) -> ui::Response {
        let name = tr("Search a town or city");
        let response = creator::field_frame(&look.shared())
            .inner_margin(Margin::symmetric(10, 8))
            .show(ui, |ui| {
                ui.add(
                    ui::TextEdit::singleline(&mut self.query)
                        .frame(ui::Frame::NONE)
                        .margin(Margin::ZERO)
                        .align(Align2::LEFT_CENTER)
                        .min_size(vec2(0.0, 20.0))
                        .hint_text(name)
                        .desired_width(f32::INFINITY),
                )
            })
            .inner;
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_label(name));
        if std::mem::take(&mut self.fresh) {
            response.request_focus();
        }
        response
    }
}

/// One place that was found: its name and where it is.
fn result(ui: &mut Ui, look: &Look, place: &Place) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
    let enabled = ui.is_enabled();
    let spoken = format!("{}, {}", place.name, place.detail);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, &spoken));
    let hover = ui
        .ctx()
        .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
    ui.painter()
        .rect_filled(rect, 8.0, theme::row_fill(look, hover, false));
    let painter = ui.painter().with_clip_rect(rect.shrink(6.0));
    painter.text(
        pos2(rect.left() + 8.0, rect.top() + 6.0),
        Align2::LEFT_TOP,
        &place.name,
        look.medium(13.5),
        look.ink(),
    );
    painter.text(
        pos2(rect.left() + 8.0, rect.bottom() - 6.0),
        Align2::LEFT_BOTTOM,
        &place.detail,
        look.regular(12.0),
        look.quiet(),
    );
    response.clicked()
}
