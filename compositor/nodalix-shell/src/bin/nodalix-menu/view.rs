// SPDX-License-Identifier: GPL-3.0-or-later
//! The open menu: the title it hangs from, its items and the submenus beside them.

use egui::{
    Color32, FontId, Rect, Sense, Stroke, StrokeKind, Ui, UiBuilder, pos2, scroll_area, vec2,
};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::menu::{self, BAR_HEIGHT, Mark, Node, TITLE_PAD};

const ROW: f32 = 28.0;
const LINE: f32 = 9.0;
/// The room above and below the rows, inside the card.
const PAD: f32 = 6.0;
/// The column of the check marks, and of the arrow of a submenu.
const MARK: f32 = 22.0;
const ARROW: f32 = 24.0;
const MIN_WIDTH: f32 = 220.0;
const MAX_WIDTH: f32 = 420.0;
/// The room kept to the edges of the screen.
const EDGE: f32 = 4.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    Stay,
    Close,
    /// Press the item with this key.
    Activate(String),
}

pub struct View {
    /// Which title's menu is open.
    open: usize,
    /// Where the first title of the bar starts.
    left: f32,
    /// The highlighted row of the menu and of each submenu open from it.
    levels: Vec<Option<usize>>,
    /// The keyboard moved the highlight, which may have left what is in sight.
    follow: bool,
    /// Where everything was drawn last.
    titles: Vec<Rect>,
    cards: Vec<Rect>,
    rows: Vec<(usize, usize, Rect)>,
}

fn pressable(node: &Node) -> bool {
    !node.separator && node.enabled
}

/// The items of the card at a level of what is open.
fn items<'a>(menus: &'a [Node], open: usize, levels: &[Option<usize>], level: usize) -> &'a [Node] {
    let mut items = menus.get(open).map_or(&[][..], |menu| &menu.children);
    for chosen in levels.iter().take(level) {
        items = chosen
            .and_then(|index| items.get(index))
            .map_or(&[][..], |node| &node.children);
    }
    items
}

/// The next row that can be pressed, going down or up from `from` and round.
fn step(items: &[Node], from: Option<usize>, down: bool) -> Option<usize> {
    let count = items.len();
    let start = from.unwrap_or(if down { count.wrapping_sub(1) } else { 0 });
    (1..=count)
        .map(|by| {
            if down {
                (start + by) % count
            } else {
                (start + count - by) % count
            }
        })
        .find(|&index| pressable(&items[index]))
}

fn height(items: &[Node]) -> f32 {
    let rows: f32 = items
        .iter()
        .map(|node| if node.separator { LINE } else { ROW })
        .sum();
    rows + 2.0 * PAD
}

fn layout(ui: &Ui, text: &str, ink: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job =
        egui::text::LayoutJob::simple_singleline(text.to_owned(), FontId::proportional(13.0), ink);
    job.wrap.max_width = MAX_WIDTH - MARK - ARROW;
    job.wrap.max_rows = 1;
    job.wrap.break_anywhere = true;
    ui.painter().layout_job(job)
}

impl View {
    pub fn new(open: usize, left: f32) -> Self {
        Self {
            open,
            left,
            levels: vec![None],
            follow: false,
            titles: Vec::new(),
            cards: Vec::new(),
            rows: Vec::new(),
        }
    }

    #[cfg(test)]
    fn open(&self) -> usize {
        self.open
    }

    #[cfg(test)]
    fn title(&self, index: usize) -> Option<Rect> {
        self.titles.get(index).copied()
    }

    #[cfg(test)]
    fn dropdown(&self) -> Option<Rect> {
        self.cards.first().copied()
    }

    #[cfg(test)]
    fn row(&self, level: usize, index: usize) -> Option<Rect> {
        self.rows
            .iter()
            .find(|row| row.0 == level && row.1 == index)
            .map(|row| row.2)
    }

    fn turn_to(&mut self, open: usize) {
        self.open = open;
        self.levels = vec![None];
    }

    /// Highlights a row, and opens what hangs from it.
    fn choose(&mut self, menus: &[Node], level: usize, index: usize) {
        self.levels.truncate(level + 1);
        self.levels[level] = Some(index);
        let parent = items(menus, self.open, &self.levels, level)
            .get(index)
            .is_some_and(|node| pressable(node) && !node.children.is_empty());
        if parent {
            self.levels.push(None);
        }
    }

    fn keys(&mut self, ui: &Ui, menus: &[Node]) -> Outcome {
        use egui::{Key, Modifiers};
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        let deepest = self.levels.len() - 1;
        // A submenu shown by its parent's highlight is not entered yet.
        let level = if deepest > 0 && self.levels[deepest].is_none() {
            deepest - 1
        } else {
            deepest
        };
        let here = self.levels[level];
        let row = here.and_then(|index| items(menus, self.open, &self.levels, level).get(index));
        let has_menu = row.is_some_and(|node| pressable(node) && !node.children.is_empty());
        let count = menus.len();
        if pressed(Key::Escape) {
            if level == 0 {
                return Outcome::Close;
            }
            self.levels.truncate(level);
            return Outcome::Stay;
        }
        for (key, down) in [(Key::ArrowDown, true), (Key::ArrowUp, false)] {
            if pressed(key) {
                let list = items(menus, self.open, &self.levels, level);
                if let Some(index) = step(list, here, down) {
                    self.choose(menus, level, index);
                    self.follow = true;
                }
            }
        }
        let enter = pressed(Key::Enter);
        if has_menu && (pressed(Key::ArrowRight) || enter) {
            if self.levels.len() == level + 1 {
                self.levels.push(None);
            }
            let list = items(menus, self.open, &self.levels, level + 1);
            self.levels[level + 1] = step(list, None, true);
            self.follow = true;
        } else if enter {
            if let Some(node) = row.filter(|node| pressable(node)) {
                return Outcome::Activate(node.key.clone());
            }
        } else if pressed(Key::ArrowRight) && count > 0 {
            self.turn_to((self.open + 1) % count);
        } else if pressed(Key::ArrowLeft) && count > 0 {
            if level > 0 {
                self.levels.truncate(level);
            } else {
                self.turn_to((self.open + count - 1) % count);
            }
        }
        Outcome::Stay
    }

    pub fn show(&mut self, ui: &mut Ui, palette: &Palette, menus: &[Node]) -> Outcome {
        let mut outcome = self.keys(ui, menus);
        let screen = ui.max_rect();
        let moved = ui.input(|input| {
            input.pointer.delta() != egui::Vec2::ZERO
                || input
                    .events
                    .iter()
                    .any(|event| matches!(event, egui::Event::PointerMoved(_)))
        });
        let pointer = ui.input(|input| input.pointer.latest_pos());

        let words: Vec<_> = menus
            .iter()
            .map(|menu| layout(ui, &menu.label, color(palette.text_primary)))
            .collect();
        let widths: Vec<f32> = words.iter().map(|words| words.size().x).collect();
        self.titles = menu::titles(self.left, &widths)
            .into_iter()
            .map(|(left, width)| {
                Rect::from_min_size(pos2(left, screen.top() + 4.0), vec2(width, 24.0))
            })
            .collect();
        // The bar draws the titles; only the one whose menu is open is marked here.
        if let Some(area) = self.titles.get(self.open) {
            ui.painter()
                .rect_filled(*area, 6.0, color(palette.surface_raised));
            ui.painter().galley(
                pos2(
                    area.left() + TITLE_PAD,
                    area.center().y - words[self.open].size().y / 2.0,
                ),
                words[self.open].clone(),
                Color32::PLACEHOLDER,
            );
        }
        let on_title = pointer.and_then(|at| self.titles.iter().position(|area| area.contains(at)));
        if moved
            && let Some(index) = on_title
            && index != self.open
        {
            self.turn_to(index);
        }

        self.cards.clear();
        self.rows.clear();
        let mut level = 0;
        while level < self.levels.len() {
            let list = items(menus, self.open, &self.levels, level);
            if list.is_empty() {
                break;
            }
            let width = list
                .iter()
                .map(|node| {
                    layout(ui, &node.label, color(palette.text_primary))
                        .size()
                        .x
                })
                .fold(0.0, f32::max);
            let width = (width + MARK + ARROW + 2.0 * PAD).clamp(MIN_WIDTH, MAX_WIDTH);
            let tallest = screen.height() - BAR_HEIGHT - 2.0 * EDGE;
            let size = vec2(width, height(list).min(tallest));
            let at = if level == 0 {
                let title = self.titles.get(self.open);
                pos2(title.map_or(self.left, Rect::left), BAR_HEIGHT + EDGE)
            } else {
                let parent = self.cards[level - 1];
                let row = self
                    .rows
                    .iter()
                    .find(|row| row.0 == level - 1 && Some(row.1) == self.levels[level - 1]);
                let right = parent.right() - EDGE;
                let x = if right + width > screen.right() - EDGE {
                    parent.left() - width + EDGE
                } else {
                    right
                };
                pos2(x, row.map_or(parent.top(), |row| row.2.top() - PAD))
            };
            let x =
                at.x.min(screen.right() - EDGE - size.x)
                    .max(screen.left() + EDGE);
            let y =
                at.y.min(screen.bottom() - EDGE - size.y)
                    .max(BAR_HEIGHT + 2.0);
            let card = Rect::from_min_size(pos2(x, y), size);
            self.cards.push(card);
            self.card(ui, palette, level, list.to_vec().as_slice(), card);
            level += 1;
        }
        self.follow = false;

        let hovered = moved
            .then(|| {
                pointer.and_then(|at| {
                    // The card on top of the others is the last.
                    let level = self.cards.iter().rposition(|card| card.contains(at))?;
                    self.rows
                        .iter()
                        .find(|row| row.0 == level && row.2.contains(at))
                        .map(|row| (row.0, row.1))
                })
            })
            .flatten();
        if let Some((level, index)) = hovered
            && self.levels.get(level) != Some(&Some(index))
        {
            self.choose(menus, level, index);
        }

        if ui.input(|input| input.pointer.primary_clicked())
            && let Some(at) = ui.input(|input| input.pointer.interact_pos())
        {
            let card = self.cards.iter().rposition(|card| card.contains(at));
            match card {
                Some(level) => {
                    let row = self
                        .rows
                        .iter()
                        .find(|row| row.0 == level && row.2.contains(at));
                    let node =
                        row.and_then(|row| items(menus, self.open, &self.levels, level).get(row.1));
                    if let Some(node) = node
                        && pressable(node)
                        && node.children.is_empty()
                    {
                        outcome = Outcome::Activate(node.key.clone());
                    }
                }
                None => {
                    let title = self.titles.iter().position(|area| area.contains(at));
                    if title.is_none_or(|index| index == self.open) {
                        outcome = Outcome::Close;
                    }
                }
            }
        }
        outcome
    }

    /// Draws one card of items, scrolling what does not fit.
    fn card(&mut self, ui: &mut Ui, palette: &Palette, level: usize, list: &[Node], card: Rect) {
        ui.painter().rect(
            card,
            12.0,
            color(palette.surface_raised),
            Stroke::new(1.0, color(palette.border_subtle)),
            StrokeKind::Inside,
        );
        let chosen = self.levels.get(level).copied().flatten();
        let follow = self.follow;
        let inside = card.shrink2(vec2(PAD, PAD));
        let mut child = ui.new_child(
            UiBuilder::new()
                .id_salt(("menu", self.open, level))
                .max_rect(inside),
        );
        let rows = &mut self.rows;
        scroll_area::ScrollArea::vertical()
            .auto_shrink(false)
            // The keyboard is followed at once.
            .animated(false)
            .scroll_source(
                scroll_area::ScrollSource::MOUSE_WHEEL | scroll_area::ScrollSource::SCROLL_BAR,
            )
            .show(&mut child, |ui| {
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                for (index, node) in list.iter().enumerate() {
                    let tall = if node.separator { LINE } else { ROW };
                    let (row, response) =
                        ui.allocate_exact_size(vec2(inside.width(), tall), Sense::hover());
                    // Only what is in sight can be pointed at.
                    if ui.clip_rect().contains(row.center()) {
                        rows.push((level, index, row));
                    }
                    if node.separator {
                        ui.painter().hline(
                            row.shrink2(vec2(6.0, 0.0)).x_range(),
                            row.center().y,
                            Stroke::new(1.0, color(palette.border_default)),
                        );
                        continue;
                    }
                    let lit = chosen == Some(index);
                    if lit && follow {
                        response.scroll_to_me(None);
                    }
                    if lit && node.enabled {
                        ui.painter()
                            .rect_filled(row, 6.0, color(palette.control_bg_hover));
                    }
                    let ink = color(if node.enabled {
                        palette.text_primary
                    } else {
                        palette.text_tertiary
                    });
                    let words = layout(ui, &node.label, ink);
                    ui.painter().galley(
                        pos2(row.left() + MARK, row.center().y - words.size().y / 2.0),
                        words,
                        Color32::PLACEHOLDER,
                    );
                    mark(
                        ui,
                        node.mark,
                        pos2(row.left() + MARK / 2.0, row.center().y),
                        ink,
                    );
                    if !node.children.is_empty() {
                        let tip = pos2(row.right() - 9.0, row.center().y);
                        ui.painter().line(
                            vec![tip + vec2(-4.0, -4.0), tip, tip + vec2(-4.0, 4.0)],
                            Stroke::new(1.5, ink),
                        );
                    }
                }
            });
    }
}

fn mark(ui: &Ui, mark: Mark, at: egui::Pos2, ink: Color32) {
    match mark {
        Mark::None => {}
        Mark::Radio => {
            ui.painter().circle_filled(at, 3.0, ink);
        }
        Mark::Check => {
            ui.painter().line(
                vec![
                    at + vec2(-4.0, 0.0),
                    at + vec2(-1.0, 3.0),
                    at + vec2(5.0, -4.0),
                ],
                Stroke::new(1.5, ink),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};

    fn item(label: &str) -> Node {
        Node {
            label: label.into(),
            key: label.into(),
            enabled: true,
            ..Node::default()
        }
    }

    fn with(label: &str, children: Vec<Node>) -> Node {
        Node {
            children,
            ..item(label)
        }
    }

    fn menus() -> Vec<Node> {
        let grey = Node {
            enabled: false,
            ..item("Gris")
        };
        let line = Node {
            separator: true,
            ..Node::default()
        };
        vec![
            with("Editor", vec![item("Salir")]),
            with(
                "Archivo",
                vec![
                    item("Abrir"),
                    line,
                    grey,
                    with("Recientes", vec![item("uno"), item("dos")]),
                ],
            ),
        ]
    }

    struct Screen {
        ctx: egui::Context,
        view: View,
        menus: Vec<Node>,
    }

    const SIZE: egui::Vec2 = egui::vec2(1280.0, 720.0);

    impl Screen {
        fn new(open: usize, menus: Vec<Node>) -> Self {
            let mut screen = Self {
                ctx: egui::Context::default(),
                view: View::new(open, 100.0),
                menus,
            };
            screen.frame(Vec::new());
            screen.frame(Vec::new());
            screen
        }

        fn frame(&mut self, events: Vec<Event>) -> Outcome {
            let palette = Mode::Light.palette_with(Accent::Nodalix);
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                events,
                ..RawInput::default()
            };
            let mut outcome = Outcome::Stay;
            let mut frame = self.ctx.run_ui(input, |ui| {
                outcome = self.view.show(ui, &palette, &self.menus);
            });
            frame.textures_delta.clear();
            outcome
        }

        fn point(&mut self, at: Pos2) -> Outcome {
            let moved = self.frame(vec![Event::PointerMoved(at)]);
            self.frame(Vec::new());
            moved
        }

        fn click(&mut self, at: Pos2) -> Outcome {
            let button = |pressed| Event::PointerButton {
                pos: at,
                button: PointerButton::Primary,
                pressed,
                modifiers: Modifiers::NONE,
            };
            self.point(at);
            self.frame(vec![button(true)]);
            let outcome = self.frame(vec![button(false)]);
            self.frame(Vec::new());
            outcome
        }

        fn key(&mut self, key: Key) -> Outcome {
            let outcome = self.frame(vec![Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            }]);
            self.frame(Vec::new());
            outcome
        }

        fn row(&self, level: usize, index: usize) -> Pos2 {
            self.view
                .row(level, index)
                .unwrap_or_else(|| panic!("no row {level} {index}"))
                .center()
        }
    }

    #[test]
    fn a_click_on_an_item_presses_it() {
        let mut screen = Screen::new(1, menus());
        let at = screen.row(0, 0);
        assert_eq!(screen.click(at), Outcome::Activate("Abrir".into()));
    }

    #[test]
    fn a_greyed_item_and_a_line_do_nothing() {
        let mut screen = Screen::new(1, menus());
        for index in [1, 2] {
            let at = screen.row(0, index);
            assert_eq!(screen.click(at), Outcome::Stay);
        }
    }

    #[test]
    fn a_submenu_opens_beside_the_item_under_the_pointer() {
        let mut screen = Screen::new(1, menus());
        assert_eq!(screen.view.row(1, 0), None);
        let parent = screen.row(0, 3);
        screen.point(parent);
        let child = screen.row(1, 1);
        assert!(child.x > parent.x);
        assert_eq!(screen.click(child), Outcome::Activate("dos".into()));
    }

    #[test]
    fn pointing_at_another_title_changes_the_menu() {
        let mut screen = Screen::new(1, menus());
        let title = screen.view.title(0).expect("a title").center();
        screen.point(title);
        assert_eq!(screen.view.open(), 0);
        let at = screen.row(0, 0);
        assert_eq!(screen.click(at), Outcome::Activate("Salir".into()));
    }

    #[test]
    fn a_click_outside_or_on_the_open_title_closes() {
        let mut screen = Screen::new(1, menus());
        assert_eq!(screen.click(pos2(900.0, 600.0)), Outcome::Close);
        let mut screen = Screen::new(1, menus());
        let title = screen.view.title(1).expect("a title").center();
        assert_eq!(screen.click(title), Outcome::Close);
    }

    #[test]
    fn the_keyboard_walks_the_items_that_can_be_pressed() {
        let mut screen = Screen::new(1, menus());
        screen.key(Key::ArrowDown);
        assert_eq!(screen.key(Key::Enter), Outcome::Activate("Abrir".into()));
        // Past the line and the greyed one, into the submenu and back.
        screen.key(Key::ArrowDown);
        screen.key(Key::ArrowRight);
        screen.key(Key::ArrowDown);
        assert_eq!(screen.key(Key::Enter), Outcome::Activate("dos".into()));
        assert_eq!(screen.key(Key::Escape), Outcome::Stay);
        assert_eq!(screen.view.row(1, 0), None);
        assert_eq!(screen.key(Key::Escape), Outcome::Close);
    }

    #[test]
    fn the_arrows_go_from_menu_to_menu() {
        let mut screen = Screen::new(0, menus());
        screen.key(Key::ArrowRight);
        assert_eq!(screen.view.open(), 1);
        screen.key(Key::ArrowRight);
        assert_eq!(screen.view.open(), 0);
        screen.key(Key::ArrowLeft);
        assert_eq!(screen.view.open(), 1);
    }

    #[test]
    fn a_long_menu_stays_on_the_screen_and_scrolls_to_the_keyboard() {
        let many: Vec<Node> = (0..80).map(|i| item(&format!("Elemento {i}"))).collect();
        let mut screen = Screen::new(0, vec![with("Largo", many)]);
        let shown = screen.view.dropdown().expect("a menu");
        assert!(shown.bottom() <= SIZE.y && shown.top() >= BAR_HEIGHT);
        // Up from nowhere is the last one.
        screen.key(Key::ArrowUp);
        screen.frame(Vec::new());
        let last = screen.view.row(0, 79).expect("the last row");
        assert!(shown.contains(last.center()), "{last:?} outside {shown:?}");
        assert_eq!(
            screen.key(Key::Enter),
            Outcome::Activate("Elemento 79".into())
        );
    }

    #[test]
    fn a_menu_near_the_edge_opens_its_submenu_the_other_way() {
        let tree = vec![with("M", vec![with("Sub", vec![item("x")])])];
        let mut screen = Screen::new(0, tree);
        screen.view = View::new(0, SIZE.x - 40.0);
        screen.frame(Vec::new());
        screen.frame(Vec::new());
        let parent = screen.view.dropdown().expect("a menu");
        assert!(parent.right() <= SIZE.x);
        let at = screen.row(0, 0);
        screen.point(at);
        assert!(screen.row(1, 0).x < parent.left());
    }
}
