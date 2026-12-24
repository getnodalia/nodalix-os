//! The strip of small pages beside a PDF: one picture and a number for each page, the one in
//! view selected, a click to go there, a drag to move a page and the page menu on a right click.

use std::collections::HashMap;

use nodalix_nui::theme::{row_fill, Look};
use nodalix_nui::ui::{self, pos2, vec2, Color32, CornerRadius, Id, Rect, Sense, Ui};
use nodalix_nui::widgets;

use crate::document::Document;
use crate::i18n::tr;
use crate::pdf::{PageAction, PAGE_ACTIONS};

/// How wide a small page is drawn.
const WIDTH: f32 = 132.0;
/// Small pages kept drawn: each is a few hundred kilobytes at most.
const KEPT: usize = 120;
const PAD: f32 = 6.0;
const NUMBER: f32 = 18.0;
/// The width of the strip.
pub const STRIP: f32 = WIDTH + 36.0;

/// What was done on the strip.
#[derive(Default)]
pub struct Used {
    pub go: Option<i32>,
    pub action: Option<(i32, PageAction)>,
}

#[derive(Default)]
pub struct Strip {
    /// The small pages drawn so far; `None` for one that could not be drawn.
    drawn: HashMap<i32, Option<ui::TextureHandle>>,
    /// The page the strip last scrolled to.
    followed: i32,
}

impl Strip {
    pub fn clear(&mut self) {
        self.drawn.clear();
        self.followed = -1;
    }

    pub fn forget(&mut self, page: i32) {
        self.drawn.remove(&page);
    }

    fn height(document: &Document, page: i32) -> f32 {
        let (w, h) = document.size(page);
        let shape = if w >= 1.0 && h >= 1.0 {
            (h / w) as f32
        } else {
            4.0 / 3.0
        };
        WIDTH * shape.clamp(0.2, 4.0)
    }

    /// Draws the strip; `current` is the page in view, from 0.
    pub fn show(&mut self, ui: &mut Ui, look: &Look, document: &Document, current: i32) -> Used {
        let mut used = Used::default();
        let pages = document.pages();
        let mut tops = Vec::with_capacity(pages as usize + 1);
        let mut y = 0.0;
        for page in 0..pages {
            tops.push(y);
            y += Self::height(document, page) + NUMBER + PAD * 2.0;
        }
        tops.push(y);
        let follow = self.followed != current;
        self.followed = current;
        let mut wanted = None;
        ui::ScrollArea::vertical()
            .id_salt("vista-thumbs")
            .auto_shrink(false)
            .show_viewport(ui, |ui, viewport| {
                let (content, _) =
                    ui.allocate_exact_size(vec2(ui.available_width(), y), Sense::hover());
                if follow {
                    if let (Some(&top), Some(&end)) =
                        (tops.get(current as usize), tops.get(current as usize + 1))
                    {
                        ui.scroll_to_rect(
                            Rect::from_x_y_ranges(
                                content.x_range(),
                                content.top() + top..=content.top() + end,
                            ),
                            None,
                        );
                    }
                }
                for page in 0..pages {
                    let (top, end) = (tops[page as usize], tops[page as usize + 1]);
                    if end < viewport.min.y || top > viewport.max.y {
                        continue;
                    }
                    let row = Rect::from_min_max(
                        pos2(content.left() + 4.0, content.top() + top),
                        pos2(content.right() - 4.0, content.top() + end),
                    );
                    self.page(ui, look, row, page, current, &mut used);
                    if wanted.is_none() && !self.drawn.contains_key(&page) {
                        wanted = Some(page);
                    }
                }
            });
        if let Some(page) = wanted {
            if self.drawn.len() >= KEPT {
                self.drawn.clear();
            }
            let pixels = (WIDTH * ui.ctx().pixels_per_point()).round() as i32;
            let texture = document.render(page, pixels).map(|bitmap| {
                let image = ui::ColorImage::from_rgba_premultiplied(
                    [bitmap.width, bitmap.height],
                    &bitmap.rgba,
                );
                ui.ctx()
                    .load_texture("vista-thumb", image, ui::TextureOptions::LINEAR)
            });
            self.drawn.insert(page, texture);
            ui.ctx().request_repaint();
        }
        used
    }

    fn page(&self, ui: &mut Ui, look: &Look, row: Rect, page: i32, current: i32, used: &mut Used) {
        let response = ui.interact(
            row,
            Id::unique(("vista-thumb", page)),
            Sense::click_and_drag(),
        );
        let name = format!("{} {}", tr("Page"), page + 1);
        response.widget_info(|| {
            ui::WidgetInfo::selected(ui::Role::Button, true, page == current, &name)
        });
        let hover = ui
            .ctx()
            .animate_bool_responsive(response.id, response.hovered() || response.has_focus());
        ui.painter().rect_filled(
            row,
            CornerRadius::same(8),
            row_fill(look, hover, page == current),
        );
        let picture = Rect::from_min_size(
            pos2(row.center().x - WIDTH / 2.0, row.top() + PAD),
            vec2(WIDTH, row.height() - NUMBER - PAD * 2.0),
        );
        ui.painter()
            .rect_filled(picture, CornerRadius::same(2), Color32::WHITE);
        if let Some(Some(texture)) = self.drawn.get(&page) {
            ui.painter().image(
                texture.id(),
                picture,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        ui.painter().text(
            pos2(row.center().x, picture.bottom() + NUMBER / 2.0),
            ui::Align2::CENTER_CENTER,
            page + 1,
            look.regular(11.5),
            look.quiet(),
        );
        if response.clicked() {
            used.go = Some(page);
        }
        response.context_menu(|ui| {
            ui.set_width(look.size(220.0));
            for (label, icon, action) in PAGE_ACTIONS {
                if widgets::row(ui, look, icon, tr(label), "", false).clicked() {
                    used.action = Some((page, *action));
                    ui.close();
                }
            }
        });
        response.dnd_set_drag_payload(page);
        if response.dnd_hover_payload::<i32>().is_some() {
            ui.painter().hline(
                row.x_range(),
                row.top() + 1.0,
                ui::Stroke::new(2.0, look.color(look.palette.accent_default)),
            );
        }
        if let Some(from) = response.dnd_release_payload::<i32>() {
            used.action = Some((page, PageAction::Move(*from)));
        }
    }
}
