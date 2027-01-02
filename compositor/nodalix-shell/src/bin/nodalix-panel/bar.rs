// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar looks like: the active application and its menus on the left, the date and time in the middle.

use crate::scroll::Scroll;
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, pos2, vec2};
use nodalia_theme::{Accent, Mode, Palette, for_egui::color};
use nodalix_shell::{
    signs,
    status::{Link, Status},
};

/// The height of the bar, in logical pixels.
pub const HEIGHT: u32 = 32;

const MORE: f32 = 34.0;
const GAP: f32 = 4.0;
const MARK: f32 = 8.0;
const MARK_GAP: f32 = 8.0;
const ACTIVE_MARK: f32 = 24.0;
const APPS_WIDTH: f32 = 74.0;
const STRIDE: f32 = (ACTIVE_MARK + MARK) / 2.0 + MARK_GAP;
const MIN_TITLE: f32 = 72.0;
/// The room of each sign at the right end, and of the battery's number.
const SIGN: f32 = 26.0;
const PERCENT: f32 = 40.0;

/// What the person clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The button of the application view.
    Apps,
    Menu(Option<usize>, i32),
    Workspace(usize),
    /// The sound, the battery and the rest, at the right end.
    Quick,
    Mixer,
    ToggleQuiet,
    ToggleMute,
    /// One media-key step, true for louder and false for quieter.
    Volume(bool),
    Playback(usize, crate::media::Transport),
    /// The date and time.
    Clock,
}

fn highlight(ui: &Ui, response: &egui::Response, palette: &Palette) {
    let light = nodalix_shell::theme::emphasis(ui.ctx(), response.id, response.hovered());
    if light > 0.0 {
        ui.painter().rect_filled(
            response.rect,
            8.0,
            color(palette.control_bg_hover).gamma_multiply(light),
        );
    }
}

fn apps_button(ui: &Ui, palette: &Palette, font: FontId, width: f32) -> bool {
    let whole = ui.max_rect();
    let area = Rect::from_min_size(
        pos2(whole.left() + 8.0, whole.top() + 4.0),
        vec2(width, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("apps"), Sense::click());
    highlight(ui, &response, palette);
    if width < APPS_WIDTH {
        signs::SEARCH.paint(ui, area, palette.text_primary);
    } else {
        ui.painter().text(
            area.center(),
            Align2::CENTER_CENTER,
            "Buscar",
            font,
            color(palette.text_primary),
        );
    }
    response.clicked()
}

/// Keep the current item visible, retaining original protocol indices for clicks.
fn visible(count: usize, active: Option<usize>, capacity: usize) -> std::ops::Range<usize> {
    let length = capacity.min(count);
    let start = active
        .unwrap_or_default()
        .saturating_sub(length / 2)
        .min(count - length);
    start..start + length
}

/// The active mark travels between stationary hit targets. No targets move under
/// the pointer, even halfway through a switch or when a workspace disappears.
fn marks(
    ui: &Ui,
    palette: &Palette,
    left: f32,
    active: &[bool],
    room: f32,
) -> (f32, Option<usize>) {
    let whole = ui.max_rect();
    let mut clicked = None;
    let current = active.iter().position(|&on| on);
    let range = visible(active.len(), current, (room / STRIDE).floor() as usize);
    if range.is_empty() {
        return (left, None);
    }
    let at = current.map(|index| {
        let index = index - range.start;
        let duration = ui.ctx().global_style().animation_time;
        if duration <= 0.0 {
            return index as f32;
        }
        let slide = ui.ctx().animate_value_with_time(
            ui.scope_id().with("workspace-slide"),
            index as f32,
            duration,
        );
        let fraction = slide.fract();
        (slide.floor() + fraction * fraction * (3.0 - 2.0 * fraction))
            .clamp(0.0, range.len() as f32 - 1.0)
    });
    for (slot, position) in range.clone().enumerate() {
        let x = left + slot as f32 * STRIDE;
        let area = Rect::from_min_size(pos2(x, whole.top()), vec2(STRIDE, whole.height()));
        let response = ui.interact(
            area,
            ui.scope_id().with(("workspace", position)),
            Sense::click(),
        );
        let ink = if response.hovered() {
            palette.text_secondary
        } else {
            palette.text_tertiary
        };
        ui.painter()
            .circle_filled(area.center(), MARK / 2.0, color(ink));
        if response.clicked() {
            clicked = Some(position);
        }
    }
    let strip = Rect::from_min_size(
        pos2(left, whole.top()),
        vec2(range.len() as f32 * STRIDE, whole.height()),
    );
    if clicked.is_none()
        && let Some(index) = current
        && ui.rect_contains_pointer(strip)
        && !ui.input(|i| i.pointer.any_down())
    {
        let id = ui.scope_id().with("workspace-wheel");
        let next = Scroll::read(ui, id, index, active.len());
        if next != index {
            clicked = Some(next);
        }
    }
    if let Some(at) = at {
        let mid = pos2(left + (at + 0.5) * STRIDE, whole.center().y);
        let stretch = 4.0 * at.fract() * (1.0 - at.fract());
        let width = ACTIVE_MARK - 4.0 + 8.0 * stretch;
        ui.painter().rect_filled(
            Rect::from_center_size(mid, vec2(width, MARK)),
            MARK / 2.0,
            color(palette.text_primary),
        );
    }
    (left + range.len() as f32 * STRIDE, clicked)
}

/// Keep complete menu labels or a single overflow button, never clipped actions.
fn menu_fits(room: f32, widths: &[f32]) -> bool {
    widths.iter().sum::<f32>() + GAP * widths.len().saturating_sub(1) as f32 <= room
}

/// v1 provides contrast bounds. In v2 the compositor also sends the
/// mean colour of each blurred column to keep the top edge in the scene.
#[derive(Clone, Copy)]
pub struct Samples {
    range: [u8; 64],
    edge: Option<[[u8; 3]; 32]>,
}

impl From<&[u8; 64]> for Samples {
    fn from(range: &[u8; 64]) -> Self {
        Self {
            range: *range,
            edge: None,
        }
    }
}

impl Samples {
    pub fn decode(packet: &[u8]) -> Option<Self> {
        match packet.len() {
            64 => Some(Self::from(packet.first_chunk::<64>()?)),
            160 => Some(Self {
                range: *packet.first_chunk()?,
                edge: Some(packet[64..].as_chunks::<3>().0.try_into().ok()?),
            }),
            _ => None,
        }
    }

    fn color_at(&self, column: usize) -> Option<Color32> {
        let colors = self.edge.as_ref()?;
        let left = colors[column.saturating_sub(1)];
        let right = colors[column.min(31)];
        let [r, g, b] = std::array::from_fn(|i| u8::midpoint(left[i], right[i]));
        Some(Color32::from_rgb(r, g, b))
    }
}

/// A wallpaper update replaces this object. Between updates the clock,
/// pointer, media and status changes all share a single immutable mesh.
pub struct Backdrop {
    samples: Samples,
    cached: Option<Fade>,
}

pub struct Fade {
    bounds: Rect,
    ink: &'static Palette,
    mesh: std::sync::Arc<egui::Mesh>,
}

impl Backdrop {
    pub fn new(samples: Samples) -> Self {
        Self {
            samples,
            cached: None,
        }
    }

    pub fn fit(&mut self, bounds: Rect) -> &Fade {
        self.cached.take_if(|last| last.bounds != bounds);
        self.cached.get_or_insert_with(|| {
            let (ink, mesh) = adaptive_fade(bounds, self.samples);
            Fade {
                bounds,
                ink,
                mesh: mesh.into(),
            }
        })
    }
}

/// What the bar has to show.
pub struct Contents<'a> {
    pub strip: Option<&'a Fade>,
    /// For each workspace in order, whether it is the one on screen.
    pub workspaces: &'a [bool],
    pub application: &'a str,
    pub menus: &'a [crate::appmenu::Section],
    pub time: &'a str,
    pub status: &'a Status,
    /// A notification has come that has not been looked at.
    pub unread: bool,
    pub sources: &'a [crate::media::Source],
}

/// Glass belongs to the wallpaper. A common dark shade keeps the clock and
/// status signs light when the menus change theme. Opaque bars follow the theme.
fn bar_style(theme: &Palette, glass: bool) -> (&Palette, Color32, Color32) {
    if !glass {
        let solid = color(theme.surface_panel);
        return (theme, solid, solid);
    }
    static NIGHT: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    let ink = NIGHT.get_or_init(|| Mode::Dark.palette_with(Accent::Nodalix));
    (ink, color(ink.surface_panel), Color32::TRANSPARENT)
}

/// Keep enough shade under the lower edge of the glyphs even on a white picture.
/// The last few rows still taper all the way to the wallpaper.
fn bar_fade(whole: Rect, top: Color32, bottom: Color32) -> egui::Mesh {
    let mut fade = egui::Mesh::default();
    let knee = whole.top() + whole.height() * 0.72;
    let middle = top.lerp_to_gamma(bottom, 0.32);
    for (y, ink) in [(whole.top(), top), (knee, middle), (whole.bottom(), bottom)] {
        fade.colored_vertex(pos2(whole.left(), y), ink);
        fade.colored_vertex(pos2(whole.right(), y), ink);
    }
    for i in [0, 2] {
        fade.add_triangle(i, i + 1, i + 3);
        fade.add_triangle(i, i + 3, i + 2);
    }
    fade
}

/// Use one ink across the bar. Only the tint changes locally, taking the
/// strongest correction on either side of each vertex to protect mixed scenes.
fn adaptive_fade(whole: Rect, samples: impl Into<Samples>) -> (&'static Palette, egui::Mesh) {
    let samples = samples.into();
    let strip = &samples.range;
    static DAY: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    static NIGHT: std::sync::OnceLock<Palette> = std::sync::OnceLock::new();
    let sum = strip.iter().map(|&x| u32::from(x)).sum::<u32>();
    let light = sum >= 144 * 64;
    let palette = if light {
        DAY.get_or_init(|| Mode::Light.palette_with(Accent::Nodalix))
    } else {
        NIGHT.get_or_init(|| Mode::Dark.palette_with(Accent::Nodalix))
    };
    let shade = color(palette.surface_panel);
    let need = |index: usize| {
        let low = f32::from(strip[2 * index]);
        let high = f32::from(strip[2 * index + 1]);
        if light {
            ((163.0 - low) / (250.0 - low).max(1.0)).clamp(0.07, 0.74)
        } else {
            ((high - 86.0) / (high - 24.0).max(1.0)).clamp(0.09, 0.76)
        }
    };
    // A soft shoulder on each side avoids vertical seams without reducing
    // the correction in either column that shares the vertex.
    let needs: [f32; 32] = std::array::from_fn(need);
    let mut mesh = egui::Mesh::default();
    mesh.vertices.reserve(33 * 6);
    mesh.indices.reserve(32 * 5 * 6);
    for column in 0..=32_usize {
        let x = whole.left() + whole.width() * column as f32 / 32.0;
        let minimum = needs[column.saturating_sub(1)].max(needs[column.min(31)]);
        let shoulder = needs[column.saturating_sub(2)].max(needs[(column + 1).min(31)]);
        let strength = minimum + (shoulder - minimum).max(0.0) * 0.08;
        // The edge is opaque, but inherits the wallpaper hue instead of
        // starting every column at paper white or charcoal. A single slope
        // reaches the protected glyph area, then fades into the desktop.
        let (top, amount) = match samples.color_at(column) {
            Some(bg) => {
                let amount = strength + (1.0 - strength) * if light { 0.11 } else { 0.14 };
                (bg.lerp_to_gamma(shade, amount), amount)
            }
            None => (shade, 1.0),
        };
        let tint = |a| shade.gamma_multiply(a);
        let stops = [
            (0.0, top),
            (0.34, tint(f32::midpoint(amount, strength))),
            (0.68, tint(strength)),
            (0.79, tint(strength * 0.76)),
            (0.91, tint(strength * 0.24)),
            (1.0, Color32::TRANSPARENT),
        ];
        let base = mesh.vertices.len() as u32;
        for (t, ink) in stops {
            let point = pos2(x, whole.top() + whole.height() * t);
            mesh.colored_vertex(point, ink);
        }
        if column > 0 {
            let stride = stops.len() as u32;
            for row in 0..stride - 1 {
                let i = base + row;
                mesh.add_triangle(i - stride, i, i + 1);
                mesh.add_triangle(i - stride, i + 1, i + 1 - stride);
            }
        }
    }
    (palette, mesh)
}

/// Draws the bar and returns what the person clicked, if anything.
pub fn draw(ui: &mut Ui, palette: &Palette, contents: &Contents<'_>) -> Option<Click> {
    let &Contents {
        strip,
        workspaces,
        application,
        menus,
        time,
        status,
        unread,
        sources,
    } = contents;
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    // Lets the blurred wallpaper through, which the engine draws behind the bar.
    let glass = nodalix_shell::theme::blur_enabled();
    let (palette, fade) = match strip {
        Some(fade) if glass => (fade.ink, egui::Shape::Mesh(fade.mesh.clone())),
        _ => {
            let (ink, top, bottom) = bar_style(palette, glass);
            (ink, egui::Shape::mesh(bar_fade(whole, top, bottom)))
        }
    };
    painter.add(fade);

    let font = FontId::proportional(13.0);
    let time = if whole.width() < 560.0 {
        time.split_whitespace().next_back().unwrap_or(time)
    } else {
        time
    };
    let clock = painter.layout_no_wrap(time.to_owned(), font.clone(), color(palette.text_primary));
    let clock_left = whole.center().x - clock.size().x / 2.0;
    let date = Rect::from_center_size(whole.center(), vec2(clock.size().x + 24.0, 24.0));
    let date_pressed = ui.interact(date, ui.scope_id().with("clock"), Sense::click());
    highlight(ui, &date_pressed, palette);
    let clock_right = clock_left + clock.size().x;
    painter.galley(
        pos2(clock_left, whole.center().y - clock.size().y / 2.0),
        clock,
        color(palette.text_primary),
    );
    // The wallpaper determines the ink independently of the desktop mode.
    // Choose the matching accent ramp even when the backdrop is cached.
    let mark_mode = if palette.text_primary.r > 128 {
        Mode::Dark
    } else {
        Mode::Light
    };
    let mark = mark_mode
        .palette_with(nodalix_shell::theme::accent().token())
        .accent_default;
    // Something has come that has not been looked at.
    let has_bell = whole.right() - date.right() >= 92.;
    if unread && !has_bell {
        painter.circle_filled(pos2(clock_right + 7.0, whole.center().y), 3.0, color(mark));
    }

    let search_width = if whole.width() < 320.0 {
        32.0
    } else {
        APPS_WIDTH
    };
    let apps = apps_button(ui, palette, font.clone(), search_width);
    let after = whole.left() + 8.0 + search_width + 12.0;
    let right = date.left() - GAP;
    let room = (right - after).max(0.0);
    let reserve = if (!application.is_empty() || !menus.is_empty())
        && room >= 3.0 * STRIDE + 12.0 + MIN_TITLE
    {
        MIN_TITLE + 12.0
    } else {
        0.0
    };
    let (mut left, workspace) = marks(ui, palette, after, workspaces, room - reserve);
    if left > after {
        left += 12.0;
    }
    let mut clicked = workspace.map(Click::Workspace);
    if apps {
        clicked = Some(Click::Apps);
    }
    let ink = color(palette.text_primary);
    let remaining = (right - left - if menus.is_empty() { 0. } else { MORE + GAP }).max(0.);
    if !application.is_empty() && remaining >= MIN_TITLE {
        let name = painter.layout_no_wrap(
            application.chars().take(48).collect(),
            FontId::proportional(14.),
            ink,
        );
        let width = (name.size().x + 16.).min(150.).min(remaining);
        let area = Rect::from_min_size(pos2(left, whole.top() + 4.), vec2(width, 24.));
        painter.with_clip_rect(area.shrink2(vec2(6., 0.))).galley(
            pos2(left + 8., area.center().y - name.size().y / 2.),
            name,
            ink,
        );
        left += width + GAP;
    }
    let labels: Vec<_> = menus
        .iter()
        .map(|(label, _)| painter.layout_no_wrap(label.clone(), font.clone(), ink))
        .collect();
    let widths: Vec<_> = labels.iter().map(|label| label.size().x + 18.).collect();
    let fits = menu_fits(right - left, &widths);
    let can_overflow = right - left >= MORE;
    let mut draw_menu = |index: Option<usize>, label: std::sync::Arc<egui::Galley>, width: f32| {
        let area = Rect::from_min_size(pos2(left, whole.top() + 4.), vec2(width, 24.));
        let response = ui.interact(area, ui.scope_id().with(("appmenu", index)), Sense::click());
        highlight(ui, &response, palette);
        painter.galley(area.center() - label.size() / 2., label, ink);
        if response.clicked() {
            clicked = Some(Click::Menu(index, left.round() as i32));
        }
        left += width + GAP;
    };
    if fits {
        for (i, (label, width)) in labels.into_iter().zip(widths).enumerate() {
            draw_menu(Some(i), label, width);
        }
    } else if !menus.is_empty() && can_overflow {
        draw_menu(
            None,
            painter.layout_no_wrap("…".into(), font.clone(), ink),
            MORE,
        );
    }
    if date_pressed.clicked() {
        clicked = Some(Click::Clock);
    }
    let mut start = date.right() + 4.;
    if has_bell {
        let bell = Rect::from_min_size(pos2(start, date.top()), vec2(28., 24.));
        let hit = ui.interact(bell, ui.scope_id().with("notifications"), Sense::click());
        highlight(ui, &hit, palette);
        let symbol = if status.quiet {
            signs::QUIET
        } else {
            signs::BELL
        };
        symbol.paint(
            ui,
            Rect::from_center_size(bell.center(), vec2(16., 16.)),
            palette.text_primary,
        );
        if unread {
            let at = bell.right_top() + vec2(-7., 6.);
            painter.circle_filled(at, 3.5, color(palette.surface_panel));
            painter.circle_filled(at, 2.4, color(mark));
        }
        if hit.secondary_clicked() {
            clicked = Some(Click::ToggleQuiet);
        } else if hit.clicked() {
            clicked = Some(Click::Clock);
        }
        start = bell.right() + 8.;
    }
    let room = whole.right() - start - 12.;
    let player_width = crate::now::width(ui, sources);
    let reserve = if sources.is_empty() || room < 68. {
        0.
    } else {
        (room - 40.).clamp(28., player_width.min(144.))
    };
    let mut health = *status;
    if has_bell {
        health.quiet = false;
    }
    let (quick, tray_left) = tray(ui, palette, &health, room - reserve);
    clicked = quick.or(clicked);
    let end = tray_left - 4.;
    let bounds = Rect::from_min_max(
        pos2(start.max(end - player_width), date.top()),
        pos2(end, date.bottom()),
    );
    if let Some(action) = crate::now::show(ui, palette, bounds, sources) {
        clicked = Some(action);
    }
    clicked
}

/// What has a sign at the right end, from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Quiet,
    Network(Link),
    Bluetooth,
    Sound(Option<(u8, bool)>),
    Battery(u8, bool),
}

fn signs(status: &Status) -> Vec<Sign> {
    let network = (status.link != Link::Unknown).then_some(Sign::Network(status.link));
    [
        status.quiet.then_some(Sign::Quiet),
        network,
        status.bluetooth.then_some(Sign::Bluetooth),
        // The speaker is always there: it is what the button was before anything was known.
        Some(Sign::Sound(status.volume)),
        status
            .battery
            .map(|(percent, charging)| Sign::Battery(percent, charging)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The button of quick settings, which shows how the computer stands.
fn tray(ui: &Ui, palette: &Palette, status: &Status, room: f32) -> (Option<Click>, f32) {
    let whole = ui.max_rect();
    let mut shown = signs(status);
    let capacity = ((room - 14.0) / SIGN).floor() as usize;
    // Hide the percentage first, then secondary signs. Sound keeps the menu reachable.
    for hide in [Sign::Quiet, Sign::Bluetooth] {
        if shown.len() > capacity {
            shown.retain(|sign| *sign != hide);
        }
    }
    if shown.len() > capacity {
        shown.retain(|sign| !matches!(sign, Sign::Battery(..)));
    }
    if shown.len() > capacity {
        shown.retain(|sign| matches!(sign, Sign::Sound(..)));
    }
    let icons = SIGN * shown.len() as f32 + 14.0;
    let percentage = icons + PERCENT <= room && matches!(shown.last(), Some(Sign::Battery(..)));
    let width = icons + if percentage { PERCENT } else { 0.0 };
    let area = Rect::from_min_size(
        pos2(whole.right() - 8.0 - width, whole.top() + 4.0),
        vec2(width, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("status"), Sense::click());
    highlight(ui, &response, palette);
    let mut action = response.clicked().then_some(Click::Quick);
    for (place, sign) in shown.iter().enumerate() {
        let at = Rect::from_min_size(
            pos2(area.left() + 7.0 + SIGN * place as f32, area.top()),
            vec2(SIGN, area.height()),
        );
        match *sign {
            Sign::Quiet => signs::QUIET.paint(ui, at, palette.text_primary),
            Sign::Network(Link::Wifi(strength)) => {
                signs::wifi(strength).paint(ui, at, palette.text_primary)
            }
            Sign::Network(Link::Wired) => signs::WIRED.paint(ui, at, palette.text_primary),
            Sign::Network(_) => signs::OFFLINE.paint(ui, at, palette.text_secondary),
            Sign::Bluetooth => signs::BLUETOOTH.paint(ui, at, palette.text_primary),
            Sign::Sound(Some((percent, muted))) => {
                if (response.middle_clicked() || response.secondary_clicked())
                    && response
                        .interact_pointer_pos()
                        .is_some_and(|p| at.contains(p))
                {
                    action = Some(if response.middle_clicked() {
                        Click::ToggleMute
                    } else {
                        Click::Mixer
                    });
                } else if action.is_none()
                    && ui.rect_contains_pointer(at)
                    && !ui.input(|i| i.pointer.any_down())
                {
                    // The middle position lets one wheel step go either way.
                    let step = Scroll::read(ui, response.id.with("volume"), 1, 3);
                    if step != 1 {
                        action = Some(Click::Volume(step == 0));
                    }
                }
                signs::speaker(percent, muted).paint(ui, at, palette.text_primary);
            }
            Sign::Sound(None) => signs::SOUND.paint(ui, at, palette.text_secondary),
            Sign::Battery(percent, charging) => {
                signs::battery(ui, palette, at, percent, charging);
                if !percentage {
                    continue;
                }
                ui.painter().text(
                    pos2(area.right() - 8.0, area.center().y),
                    Align2::RIGHT_CENTER,
                    format!("{percent} %"),
                    FontId::proportional(13.0),
                    color(palette.text_primary),
                );
            }
        }
    }
    (action, area.left())
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use nodalix_shell::theme::install;

    #[test]
    fn repaints_share_the_mesh_until_the_bounds_or_wallpaper_change() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32));
        let mut day = Backdrop::new(Samples::decode(&[200; 160]).unwrap());
        let original = day.fit(area).mesh.clone();
        let shares = std::sync::Arc::ptr_eq;
        for _ in 0..120 {
            assert!(shares(&original, &day.fit(area).mesh));
        }
        let wider = Rect::from_min_size(Pos2::ZERO, vec2(1920.0, HEIGHT as f32));
        let resized = day.fit(wider);
        assert!(!shares(&original, &resized.mesh));
        assert_eq!(resized.mesh.vertices.last().unwrap().pos, wider.max);
        let mut night = Backdrop::new(Samples::decode(&[32; 160]).unwrap());
        let changed = night.fit(wider);
        assert!(!shares(&resized.mesh, &changed.mesh));
        assert_ne!(
            resized.mesh.vertices[0].color,
            changed.mesh.vertices[0].color
        );
        assert_ne!(
            color(resized.ink.text_primary),
            color(changed.ink.text_primary)
        );
    }

    #[test]
    fn wallpaper_packets_keep_legacy_bounds_and_interpolate_neighbouring_colours() {
        let mut bytes = [90; 160];
        bytes[64..67].copy_from_slice(&[10, 30, 60]);
        bytes[157..].copy_from_slice(&[15, 5, 0]);
        for size in [0, 1, 63, 65, 159] {
            assert!(Samples::decode(&bytes[..size]).is_none());
        }
        assert!(Samples::decode(&[0; 161]).is_none());
        let old = Samples::decode(&bytes[..64]).unwrap();
        let new = Samples::decode(&bytes).unwrap();
        assert_eq!(new.range, old.range);
        assert!(old.color_at(0).is_none());
        assert_eq!(new.color_at(0), Some(Color32::from_rgb(10, 30, 60)));
        assert_eq!(new.color_at(1), Some(Color32::from_rgb(50, 60, 75)));
        assert_eq!(new.color_at(32), Some(Color32::from_rgb(15, 5, 0)));
    }

    #[test]
    fn edge_blends_into_both_wallpapers_without_a_highlight_or_shadow_ridge() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32));
        for background in [60u8, 200] {
            let samples = Samples::decode(&[background; 160]).unwrap();
            let (ink, mesh) = adaptive_fade(area, samples);
            let surface = color(ink.surface_panel).r();
            for vertices in mesh.vertices.as_chunks::<6>().0 {
                // Composite the premultiplied stops against the same flat wallpaper.
                let values = vertices.map(|v| {
                    let c = v.color;
                    u16::from(c.r()) + (u16::from(background) * u16::from(255 - c.a()) + 127) / 255
                });
                assert_eq!(values[5], u16::from(background));
                let distance = values.map(|v| v.abs_diff(u16::from(background)));
                assert!(
                    distance[0] > 0 && distance[0] < u16::from(surface.abs_diff(background)) / 2
                );
                assert!(distance.windows(2).all(|pair| pair[0] >= pair[1]));
                assert_eq!(vertices[0].color.a(), 255);
                assert_eq!(vertices[5].color, Color32::TRANSPARENT);
            }
        }
    }

    #[test]
    fn adaptive_ink_reverses_on_white_and_only_shades_bright_columns_at_night() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32));
        let (day, white) = adaptive_fade(area, &[255; 64]);
        let (night, black) = adaptive_fade(area, &[0; 64]);
        assert!(color(day.text_primary).r() < color(night.text_primary).r());
        assert!(white.vertices[2].color.a() < 40);
        assert!(black.vertices[2].color.a() < 40);
        let mut mixed = [0; 64];
        mixed[1] = 255;
        let (_, mesh) = adaptive_fade(area, &mixed);
        assert!(mesh.vertices[2].color.a() >= 180);
        assert!(mesh.vertices[14].color.a() < 40);
        assert_eq!(mesh.vertices.len(), 33 * 6);
        for column in mesh.vertices.as_chunks::<6>().0 {
            assert_eq!(column[0].color.a(), 255);
            assert_eq!(column[5].color, Color32::TRANSPARENT);
            for [upper, lower] in column.array_windows() {
                assert!(upper.color.a() >= lower.color.a());
            }
        }
    }

    #[test]
    fn shade_covers_the_text_but_clears_the_bottom_row() {
        let area = Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32));
        let mesh = bar_fade(area, Color32::BLACK, Color32::TRANSPARENT);
        assert_eq!(mesh.vertices[0].color, Color32::BLACK);
        assert!(mesh.vertices[2].pos.y >= 23.0);
        assert!(mesh.vertices[2].color.a() >= 170);
        assert_eq!(mesh.vertices[5].color, Color32::TRANSPARENT);
        let (pairs, remainder) = mesh.vertices.as_chunks::<2>();
        assert!(remainder.is_empty());
        for pair in pairs {
            assert_eq!(pair[0].color, pair[1].color);
        }
        let solid = bar_fade(area, Color32::WHITE, Color32::WHITE);
        assert!(solid.vertices.iter().all(|v| v.color == Color32::WHITE));
    }

    #[test]
    fn glass_fades_to_the_wallpaper_without_a_white_band() {
        let night = Mode::Dark.palette_with(Accent::Nodalix);
        for mode in [Mode::Light, Mode::Dark] {
            let theme = mode.palette_with(Accent::Nodalix);
            let (ink, top, bottom) = bar_style(&theme, true);
            assert_eq!(color(ink.text_primary), color(night.text_primary));
            assert_eq!(top, color(night.surface_panel));
            assert_eq!(bottom, Color32::TRANSPARENT);
            let (ink, top, bottom) = bar_style(&theme, false);
            assert_eq!(color(ink.text_primary), color(theme.text_primary));
            assert_eq!(top, color(theme.surface_panel));
            assert_eq!(bottom, top);
        }
    }

    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Option<Click> {
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let menus = vec![("Archivo".into(), vec![]), ("Editar".into(), vec![])];
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1280.0, HEIGHT as f32))),
            events,
            ..RawInput::default()
        };
        let mut clicked = None;
        let mut frame = ctx.run_ui(input, |ui| {
            clicked = draw(
                ui,
                &palette,
                &Contents {
                    strip: None,
                    workspaces: &[true, false],
                    application: "Archivador",
                    menus: &menus,
                    time: "jue 24 dic  07:05",
                    status: &Status {
                        battery: Some((80, false)),
                        volume: Some((50, false)),
                        ..Status::default()
                    },
                    unread: true,
                    sources: &[],
                },
            );
        });
        // Nothing uploads the textures here.
        frame.textures_delta.clear();
        clicked
    }

    fn click(at: Pos2) -> Option<Click> {
        send(at, PointerButton::Primary)
    }
    fn send(at: Pos2, key: PointerButton) -> Option<Click> {
        let ctx = egui::Context::default();
        install(&ctx, Mode::Dark, None);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: key,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(at)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        frame(&ctx, vec![button(false)])
    }

    /// Where the app label starts, after two workspace marks.
    const FIRST_MARK: f32 = 8.0 + APPS_WIDTH + 12.0;
    const FIRST_APP: f32 = FIRST_MARK + ACTIVE_MARK + MARK_GAP + MARK + MARK_GAP + 12.0;

    #[test]
    fn wheel_actions_are_local_and_one_swipe_does_not_repeat() {
        let ctx = egui::Context::default();
        install(&ctx, Mode::Dark, None);
        let turn = |x, dx, dy, modifiers| {
            frame(
                &ctx,
                vec![
                    Event::PointerMoved(pos2(x, 16.)),
                    Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Point,
                        delta: vec2(dx, dy),
                        modifiers,
                        phase: egui::TouchPhase::Move,
                        source: egui::MouseWheelSource::Unknown,
                    },
                ],
            )
        };
        let wheel = |x, dy| turn(x, 0., dy, Modifiers::NONE);
        assert_eq!(frame(&ctx, vec![]), None);
        assert_eq!(wheel(1240., 12.), None);
        assert_eq!(wheel(620., -12.), None);
        assert_eq!(turn(1186., 0., -12., Modifiers::CTRL), None);
        assert_eq!(turn(1186., 18., 11., Modifiers::NONE), None);
        assert_eq!(wheel(1186., 4.), None);
        assert_eq!(wheel(1186., -6.), None);
        assert_eq!(wheel(1186., -5.), Some(Click::Volume(false)));
        assert_eq!(wheel(1186., -22.), None);
        assert_eq!(wheel(FIRST_MARK + 6., -10.), Some(Click::Workspace(1)));
        assert_eq!(wheel(FIRST_MARK + 6., -20.), None);
        for _ in 0..18 {
            assert_eq!(frame(&ctx, vec![]), None);
        }
        assert_eq!(wheel(FIRST_MARK + 6., 10.), None);
        assert_eq!(wheel(1186., 10.), Some(Click::Volume(true)));
    }

    #[test]
    fn the_bell_opens_notification_history() {
        assert_eq!(click(pos2(722.0, 16.0)), Some(Click::Clock));
        assert_eq!(click(pos2(746., 16.)), Some(Click::Clock));
        assert_eq!(
            send(pos2(746., 16.), PointerButton::Secondary),
            Some(Click::ToggleQuiet)
        );
        assert_eq!(
            send(pos2(1186., 16.), PointerButton::Middle),
            Some(Click::ToggleMute)
        );
        assert_eq!(send(pos2(1240., 16.), PointerButton::Middle), None);
    }

    #[test]
    fn only_secondary_clicks_on_the_speaker_open_the_mixer() {
        let right = |x| send(pos2(x, 16.), PointerButton::Secondary);
        assert_eq!(right(1186.), Some(Click::Mixer));
        assert_eq!(right(1240.), None);
        assert_eq!(click(pos2(1186., 16.)), Some(Click::Quick));
    }

    #[test]
    fn a_click_on_the_status_opens_quick_settings() {
        assert_eq!(click(pos2(1280.0 - 30.0, 16.0)), Some(Click::Quick));
    }

    #[test]
    fn a_sign_is_shown_only_for_what_there_is_to_tell() {
        let quiet = Status::default();
        assert_eq!(signs(&quiet), [Sign::Sound(None)]);
        let all = Status {
            battery: Some((50, true)),
            link: Link::Wifi(70),
            volume: Some((30, true)),
            bluetooth: true,
            quiet: true,
            newest: 0,
        };
        assert_eq!(
            signs(&all),
            [
                Sign::Quiet,
                Sign::Network(Link::Wifi(70)),
                Sign::Bluetooth,
                Sign::Sound(Some((30, true))),
                Sign::Battery(50, true),
            ]
        );
    }

    #[test]
    fn a_click_opens_the_corresponding_application_menu() {
        let at = pos2(FIRST_APP + 130., 16.);
        assert!(matches!(click(at), Some(Click::Menu(Some(0), _))));
        assert_eq!(click(pos2(FIRST_APP + 16., 16.)), None);
    }

    #[test]
    fn a_click_on_a_mark_picks_its_workspace() {
        // The second mark, clicked above its dot: the whole height of the bar answers.
        let at = pos2(FIRST_MARK + ACTIVE_MARK + MARK_GAP + 4.0, 4.0);
        assert_eq!(click(at), Some(Click::Workspace(1)));
    }

    #[test]
    fn the_first_button_opens_the_applications() {
        assert_eq!(click(pos2(30.0, 16.0)), Some(Click::Apps));
    }

    #[test]
    fn a_crowded_panel_always_keeps_the_active_item_in_view() {
        for count in [1, 2, 8, 32, 256] {
            for capacity in 0..=32 {
                for at in 0..count {
                    let range = visible(count, Some(at), capacity);
                    assert!(range.end <= count);
                    assert_eq!(range.len(), count.min(capacity));
                    assert_eq!(range.contains(&at), capacity != 0);
                }
            }
        }
        assert_eq!(visible(0, None, 4), 0..0);
        assert_eq!(visible(32, None, 4), 0..4);
    }

    #[test]
    fn crowded_panels_preserve_clock_search_and_status_hits() {
        let menus: Vec<_> = (0..120).map(|id| (format!("Menú {id}"), vec![])).collect();
        let mut workspaces = [false; 96];
        workspaces[85] = true;
        let status = Status {
            battery: Some((100, true)),
            quiet: true,
            link: Link::Wifi(90),
            bluetooth: true,
            ..Status::default()
        };
        for width in [192.0, 320.0, 480.0, 640.0, 1280.0, 3840.0] {
            let ctx = egui::Context::default();
            let palette = install(&ctx, Mode::Dark, None);
            let frame = |events| {
                let mut clicked = None;
                let input = RawInput {
                    screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(width, HEIGHT as f32))),
                    events,
                    ..RawInput::default()
                };
                let mut frame = ctx.run_ui(input, |ui| {
                    clicked = draw(
                        ui,
                        &palette,
                        &Contents {
                            strip: None,
                            workspaces: &workspaces,
                            application: "Archivador",
                            menus: &menus,
                            status: &status,
                            time: "mié 30 sept  23:59",
                            unread: true,
                            sources: &[],
                        },
                    );
                });
                frame.textures_delta.clear();
                clicked
            };
            for (x, expected) in [
                (24.0, Click::Apps),
                (width / 2.0, Click::Clock),
                (width - 24.0, Click::Quick),
            ] {
                let pos = pos2(x, 16.0);
                let button = |pressed| Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                };
                assert_eq!(frame(vec![Event::PointerMoved(pos)]), None);
                assert_eq!(frame(vec![button(true)]), None);
                assert_eq!(frame(vec![button(false)]), Some(expected), "width {width}");
            }
        }
    }

    #[test]
    fn menu_width_reserves_all_gaps_and_keeps_actions_whole() {
        assert!(menu_fits(0., &[]));
        assert!(menu_fits(104., &[50., 50.]));
        assert!(!menu_fits(103., &[50., 50.]));
        assert!(!menu_fits(400., &[60.; 8]));
    }
}
