// SPDX-License-Identifier: GPL-3.0-or-later
//! Independent desktop tiles. The stored coordinates describe travel rather
//! than pixels, so a card placed against an edge remains there after resizing.
use super::*;
use egui::Vec2;
use std::collections::BTreeMap;

const GAP: f32 = 12.;
const RAIL: f32 = 106.;
type Positions = BTreeMap<String, [u16; 2]>;

#[derive(Clone, Debug)]
pub(super) struct Tile {
    pub kind: Option<Kind>,
    pub rect: Rect,
}

impl Tile {
    fn key(&self) -> String {
        self.kind
            .as_ref()
            .map_or_else(|| "header".into(), Kind::key)
    }
}

fn travel(bounds: Rect, size: Vec2) -> Vec2 {
    (bounds.size() - size).max(Vec2::ZERO)
}

fn encode(bounds: Rect, r: Rect) -> [u16; 2] {
    let fraction = (r.min - bounds.min) / travel(bounds, r.size()).max(Vec2::splat(1.));
    [fraction.x, fraction.y].map(|v| (v.clamp(0., 1.) * 65535.).round() as u16)
}

fn decode(bounds: Rect, size: Vec2, [x, y]: [u16; 2]) -> Rect {
    let delta = travel(bounds, size) * vec2(f32::from(x), f32::from(y)) / 65535.;
    Rect::from_min_size(bounds.min + delta.round(), size)
}

fn limit(r: Rect, bounds: Rect) -> Rect {
    let max = bounds.min + travel(bounds, r.size());
    let mut at = r.min.clamp(bounds.min, max);
    for axis in 0..2 {
        if at[axis] - bounds.min[axis] < 8. {
            at[axis] = bounds.min[axis];
        } else if max[axis] - at[axis] < 8. {
            at[axis] = max[axis];
        }
    }
    Rect::from_min_size(at.round(), r.size())
}

/// Find the nearest open spot, including narrow spaces between neighbours.
/// This runs on release and on a change of geometry, never on a system worker.
fn fit(r: Rect, bounds: Rect, others: &[Rect]) -> Option<Rect> {
    let valid = |area: Rect| {
        bounds.contains_rect(area)
            && others
                .iter()
                .all(|other| !other.expand(GAP - 0.5).intersects(area))
    };
    if valid(r) {
        return Some(r);
    }
    let end = bounds.max - r.size();
    let mut xs = vec![r.left(), bounds.left(), end.x];
    let mut ys = vec![r.top(), bounds.top(), end.y];
    for other in others {
        xs.extend([other.left() - GAP - r.width(), other.right() + GAP]);
        ys.extend([other.top() - GAP - r.height(), other.bottom() + GAP]);
    }
    xs.into_iter()
        .flat_map(|x| {
            ys.iter()
                .map(move |y| Rect::from_min_size(pos2(x, *y), r.size()))
        })
        .filter(|a| valid(*a))
        .min_by(|a, b| {
            a.min
                .distance_sq(r.min)
                .total_cmp(&b.min.distance_sq(r.min))
        })
}

pub(super) fn bounds(screen: Rect) -> Rect {
    let min = screen.min + vec2(MARGIN, MARGIN);
    let room = screen.height() - MARGIN;
    let reserve = (room - RAIL - GAP - 128.).clamp(0., 92.);
    Rect::from_min_max(min, screen.max - vec2(MARGIN, reserve))
}

/// Fill the outer columns first. Leave the centre available for documents,
/// then use it before asking the user to switch pages.
pub(super) fn pages(bounds: Rect, width: f32, kinds: &[Kind], data: &Data) -> Vec<Vec<Tile>> {
    let count = (((bounds.width() + GAP) / (width + GAP)).floor() as usize).clamp(1, 6);
    let mut columns = vec![bounds.left()];
    if count > 1 {
        columns.push(bounds.right() - width);
        for i in 1..count - 1 {
            columns.push(bounds.left() + i as f32 * (bounds.width() - width) / (count - 1) as f32);
        }
    }
    let mut all = Vec::new();
    let mut index = 0;
    loop {
        let header = Rect::from_min_size(bounds.min, vec2(width, RAIL));
        let mut group = vec![Tile {
            kind: None,
            rect: header,
        }];
        let mut tops = vec![bounds.top(); count];
        tops[0] = header.bottom() + GAP;
        let mut col = 0;
        let first = index;
        while let Some(kind) = kinds.get(index) {
            let h = kind.height(data).min(bounds.height() - RAIL - GAP);
            if count > 1 && index - first == 2 && kinds.len() - index <= 2 && col == 0 {
                col = 1;
            }
            if group.len() >= 32 {
                break;
            }
            let Some(next) = (0..count)
                .map(|offset| (col + offset) % count)
                .find(|&c| tops[c] + h <= bounds.bottom())
            else {
                break;
            };
            col = next;
            let rect = Rect::from_min_size(pos2(columns[col], tops[col]), vec2(width, h));
            tops[col] = rect.bottom() + GAP;
            group.push(Tile {
                kind: Some(kind.clone()),
                rect,
            });
            index += 1;
        }
        all.push(group);
        if index == first || index >= kinds.len() {
            break;
        }
    }
    all
}

fn restore(
    tiles: &mut [Tile],
    bounds: Rect,
    positions: &Positions,
    sizes: &Positions,
    data: &Data,
) -> bool {
    if positions.is_empty() && sizes.is_empty() {
        return true;
    }
    let mut used = Vec::new();
    let mut result = Vec::new();
    let mut order: Vec<_> = (0..tiles.len()).collect();
    order.sort_by_key(|i| {
        let key = tiles[*i].key();
        (!sizes.contains_key(&key), !positions.contains_key(&key))
    });
    for index in order {
        let tile = &tiles[index];
        let key = tile.key();
        let size = match (&tile.kind, sizes.get(&key)) {
            (Some(kind), Some([w, h])) => {
                clamp_size(kind, vec2(f32::from(*w), f32::from(*h)), bounds, data)
            }
            _ => tile.rect.size(),
        };
        let desired = decode(
            bounds,
            size,
            positions
                .get(&key)
                .copied()
                .unwrap_or_else(|| encode(bounds, tile.rect)),
        );
        // A much smaller display can make the saved arrangement impossible.
        // Fall back to the automatic columns without losing the saved positions.
        let Some(r) = fit(desired, bounds, &used) else {
            return false;
        };
        result.push((index, r));
        used.push(r);
    }
    for (i, r) in result {
        tiles[i].rect = r
    }
    true
}

fn clamp_size(kind: &Kind, requested: Vec2, bounds: Rect, data: &Data) -> Vec2 {
    let (min, max) = kind.height_range(data);
    let hi = bounds.size().min(vec2(540., max));
    requested.round().clamp(vec2(260., min).min(hi), hi)
}

fn corner(rect: Rect, left: bool) -> Rect {
    let at = if left {
        rect.left_bottom() + vec2(12., -12.)
    } else {
        rect.right_bottom() - vec2(12., 12.)
    };
    Rect::from_center_size(at, vec2(24., 24.))
}

fn resize_origin(rect: Rect, size: Vec2, left: bool, bounds: Rect) -> Rect {
    let origin = if left {
        rect.right_top() - vec2(size.x, 0.)
    } else {
        rect.min
    };
    limit(Rect::from_min_size(origin, size), bounds)
}

#[derive(Clone)]
struct Drag {
    key: String,
    start: Pos2,
    origin: Rect,
    moved: bool,
    resize: Option<bool>,
}

/// Moving a card and clicking its controls share the same pointer. A press
/// remains a click until it has travelled beyond the normal drag threshold.
pub(super) fn place(ui: &Ui, board: &mut Board, tiles: &mut [Tile], bounds: Rect) -> Option<usize> {
    let profile = board.layout.profile as usize;
    let positions = &mut board.layout.positions[profile];
    let sizes = &mut board.layout.sizes[profile];
    let automatic = tiles.to_vec();
    if !restore(tiles, bounds, positions, sizes, &board.data) {
        restore(tiles, bounds, positions, &Positions::new(), &board.data);
    }
    let id = ui
        .scope_id()
        .with(("moving-tile", board.layout.profile as usize, board.page));
    let mut drag = ui.ctx().data(|d| d.get_temp::<Drag>(id));
    let (pointer, pressed, down, released) = ui.input(|i| {
        let p = &i.pointer;
        (
            p.interact_pos(),
            p.primary_pressed(),
            p.primary_down(),
            p.primary_released(),
        )
    });
    let hovered = pointer.and_then(|at| tiles.iter().position(|t| t.rect.contains(at)));
    if pressed {
        drag = hovered.zip(pointer).map(|(i, start)| Drag {
            key: tiles[i].key(),
            start,
            origin: tiles[i].rect,
            moved: false,
            resize: (i != 0)
                .then(|| {
                    [false, true]
                        .into_iter()
                        .find(|left| corner(tiles[i].rect, *left).contains(start))
                })
                .flatten(),
        });
    }
    let mut moving = None;
    if let Some(state) = drag.as_mut()
        && let Some(at) = pointer
        && let Some(index) = tiles.iter().position(|t| t.key() == state.key)
    {
        let delta = at - state.start;
        state.moved |= delta.length_sq() > 36.;
        if state.moved && (down || released) {
            moving = Some(index);
            let area = if let (Some(left), Some(kind)) = (state.resize, tiles[index].kind.as_ref())
            {
                let wanted =
                    state.origin.size() + vec2(if left { -delta.x } else { delta.x }, delta.y);
                let size = clamp_size(kind, wanted, bounds, &board.data);
                resize_origin(state.origin, size, left, bounds)
            } else {
                limit(state.origin.translate(delta), bounds)
            };
            if state.resize.is_some() {
                let mut candidate = automatic;
                let mut resized = sizes.clone();
                let mut placed = positions.clone();
                resized.insert(
                    state.key.clone(),
                    [area.width() as u16, area.height() as u16],
                );
                placed.insert(state.key.clone(), encode(bounds, area));
                // Reflow neighbouring cards as a single transaction. A full
                // page that cannot fit the requested size keeps its layout.
                if restore(&mut candidate, bounds, &placed, &resized, &board.data) {
                    tiles.clone_from_slice(&candidate);
                    if released {
                        *sizes = resized;
                        *positions = placed;
                    }
                }
            } else if released {
                let obstacles: Vec<_> = tiles
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != index)
                    .map(|(_, t)| t.rect)
                    .collect();
                if let Some(rect) = fit(area, bounds, &obstacles) {
                    tiles[index].rect = rect;
                    positions.insert(state.key.clone(), encode(bounds, rect));
                }
            } else {
                tiles[index].rect = area;
            }
            if released {
                ui.ctx().request_repaint();
            }
        }
    }
    let resizing = drag.as_ref().and_then(|d| d.resize);
    ui.ctx().data_mut(|d| {
        if let Some(state) = drag.filter(|_| down) {
            d.insert_temp(id, state);
        } else {
            d.remove::<Drag>(id);
        }
    });
    if let Some(left) = resizing {
        ui.ctx().set_cursor_icon(if left {
            egui::CursorIcon::ResizeNeSw
        } else {
            egui::CursorIcon::ResizeNwSe
        });
    } else if moving.is_some() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    for (i, tile) in tiles.iter().enumerate() {
        if i != 0 {
            let r = tile.rect;
            board.islands.push([
                r.left() as i32,
                r.top() as i32,
                r.width().ceil() as i32,
                r.height().ceil() as i32,
            ]);
        }
    }
    moving
}

pub(super) fn grip(ui: &Ui, palette: &Palette, r: Rect, moving: bool) {
    if moving || ui.rect_contains_pointer(r) {
        let p = ui.painter();
        let ink = if moving {
            palette.accent_default
        } else {
            palette.text_secondary
        };
        let at = r.center_top() + vec2(0., 6.);
        p.rect_filled(
            Rect::from_center_size(at, vec2(27., 3.)),
            1.5,
            color(ink).gamma_multiply(if moving { 0.95 } else { 0.48 }),
        );
    }
}

/// Keep the handles out of the picture until the pointer enters the card.
pub(super) fn handles(ui: &Ui, palette: &Palette, r: Rect, kind: &Kind, moving: bool) {
    if !moving && !ui.rect_contains_pointer(r) {
        return;
    }
    if moving {
        ui.painter().rect_stroke(
            r.shrink(1.),
            19.,
            Stroke::new(1.5, color(palette.accent_default)),
            egui::StrokeKind::Inside,
        );
    }
    for left in [false, true] {
        let grip = corner(r, left);
        let inside = ui.rect_contains_pointer(grip);
        let id = ui.scope_id().with(("resize-widget", kind, left));
        ui.interact(grip, id, Sense::click_and_drag())
            .on_hover_cursor(if left {
                egui::CursorIcon::ResizeNeSw
            } else {
                egui::CursorIcon::ResizeNwSe
            });
        let c = grip.center();
        let ink = if *kind == Kind::Weather {
            Color32::WHITE
        } else if inside || moving {
            color(palette.accent_text)
        } else {
            color(palette.text_secondary).gamma_multiply(0.65)
        };
        let side = if left { -1. } else { 1. };
        for n in [0., 4.] {
            ui.painter().line_segment(
                [c + vec2((-4. + n) * side, 5.), c + vec2(5. * side, -4. + n)],
                Stroke::new(1.6, ink),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_card_including_apps_is_reachable_without_covering_the_dock() {
        let mut kinds = KINDS.to_vec();
        kinds.extend((0..45).map(|id| Kind::App(id.to_string())));
        for (w, h) in [
            (300., 272.),
            (352., 600.),
            (680., 520.),
            (1280., 688.),
            (1920., 1048.),
            (3840., 2128.),
        ] {
            let b = bounds(Rect::from_min_size(Pos2::ZERO, vec2(w, h)));
            let groups = pages(b, b.width().min(312.), &kinds, &Data::default());
            let mut seen = Vec::new();
            for group in groups {
                assert!(group.len() <= 32);
                for (i, tile) in group.iter().enumerate() {
                    assert!(b.contains_rect(tile.rect));
                    assert!(
                        group[..i]
                            .iter()
                            .all(|other| !other.rect.intersects(tile.rect))
                    );
                    if let Some(kind) = &tile.kind {
                        seen.push(kind.clone())
                    }
                }
            }
            assert_eq!(seen, kinds);
        }
    }

    #[test]
    fn resize_preserves_edge_attachment_and_saves_do_not_mix_profiles() {
        let a = bounds(Rect::from_min_size(Pos2::ZERO, vec2(1920., 1048.)));
        let b = bounds(Rect::from_min_size(Pos2::ZERO, vec2(1280., 688.)));
        let size = vec2(312., 112.);
        let corner = encode(a, Rect::from_min_size(a.max - size, size));
        assert_eq!(decode(b, size, corner).max, b.max);
        let mut layout = Layout::initial();
        layout.positions[0].insert("weather".into(), corner);
        layout.plans[2].mode = policy::Mode::Fixed(policy::Power::Saver);
        layout.select(Profile::Work);
        assert!(layout.positions[1].is_empty());
        assert_eq!(Layout::parse(&layout.encode()), layout);
        layout.select(Profile::Today);
        layout.toggle(Kind::Weather);
        assert!(layout.positions[0].is_empty());
    }

    #[test]
    fn a_drop_over_another_card_finds_a_free_neighbour_or_cancels() {
        let bounds = Rect::from_min_size(Pos2::ZERO, vec2(640., 500.));
        let first = Rect::from_min_size(Pos2::ZERO, vec2(312., 112.));
        let next = fit(first, bounds, &[first]).unwrap();
        assert_eq!(next.top(), 124.);
        assert!(!first.intersects(next));
        assert!(fit(first, first, &[first]).is_none());
    }

    fn drag(start: Pos2, end: Pos2) -> Board {
        use egui::{Context, Event, Modifiers, PointerButton, RawInput};
        let ctx = Context::default();
        let palette = theme::install(&ctx, nodalia_theme::Mode::Dark, None);
        let mut board = Board {
            layout: Layout::initial(),
            ..Board::default()
        };
        let today = NaiveDate::from_ymd_opt(2026, 12, 30).unwrap();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(1280., 688.));

        for (pos, button) in [
            (start, None),
            (start, Some(true)),
            (end, None),
            (end, Some(false)),
            (end, None),
        ] {
            let mut events = vec![Event::PointerMoved(pos)];
            if let Some(pressed) = button {
                events.push(Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                });
            }
            let mut frame = ctx.run_ui(
                RawInput {
                    screen_rect: Some(rect),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let (_, launch) = board.show(ui, &palette, today, Instant::now());
                    assert!(launch.is_none());
                },
            );
            frame.textures_delta.clear();
        }
        board
    }

    #[test]
    fn both_corners_resize_without_launching_and_restore_per_profile() {
        let mut board = drag(pos2(323., 241.), pos2(511., 305.));
        assert_eq!(board.islands[0], [20, 138, 500, 176]);
        assert_eq!(board.layout.sizes[0]["weather"], [500, 176]);
        let encoded = board.layout.encode();
        assert!(encoded.starts_with("v4 "));
        let saved = Layout::parse(&encoded);
        assert_eq!(saved, board.layout);
        let b = bounds(Rect::from_min_size(Pos2::ZERO, vec2(1280., 688.)));
        let mut tiles = pages(b, 312., &saved.order, &board.data).remove(0);
        assert!(restore(
            &mut tiles,
            b,
            &saved.positions[0],
            &saved.sizes[0],
            &board.data
        ));
        for (i, tile) in tiles.iter().enumerate() {
            assert!(b.contains_rect(tile.rect));
            assert!(
                tiles[..i]
                    .iter()
                    .all(|other| !other.rect.intersects(tile.rect))
            );
        }
        assert_eq!(tiles[1].rect.size(), vec2(500., 176.));
        board.layout.select(Profile::Play);
        assert!(board.layout.sizes[2].is_empty());
        board.layout.select(Profile::Today);
        board.layout.toggle(Kind::Weather);
        assert!(board.layout.sizes[0].is_empty());
        let board = drag(pos2(29., 241.), pos2(125., 80.));
        assert_eq!(board.islands[0], [72, 138, 260, 112]);
        assert_eq!(board.layout.sizes[0]["weather"], [260, 112]);
    }

    #[test]
    fn invalid_or_unplaceable_sizes_do_not_hide_cards() {
        let mut layout = Layout::initial();
        layout.sizes[0].insert("weather".into(), [65535, 105]);
        layout.sizes[0].insert("missing".into(), [312, 112]);
        assert!(Layout::parse(&layout.encode()).sizes[0].is_empty());
        let b = bounds(Rect::from_min_size(Pos2::ZERO, vec2(352., 272.)));
        let data = Data::default();
        let mut tiles = pages(b, 312., &layout.order, &data).remove(0);
        let initial = tiles[1].rect;
        layout.sizes[0].insert("weather".into(), [540, 184]);
        assert!(!restore(
            &mut tiles,
            b,
            &layout.positions[0],
            &layout.sizes[0],
            &data
        ));
        assert_eq!(tiles[1].rect, initial);
        assert_eq!(
            clamp_size(&Kind::Weather, vec2(980., 800.), b, &data),
            vec2(312., 184.)
        );
    }

    #[test]
    fn dragging_a_clickable_card_moves_it_without_opening_it() {
        let board = drag(pos2(150., 177.), pos2(620., 388.));
        assert_eq!(board.islands[0], [490, 349, 312, 112]);
        assert_eq!(board.islands.len(), 4);
        let saved = Layout::parse(&board.layout.encode());
        assert!(saved.positions[0].contains_key("weather"));
    }
}
