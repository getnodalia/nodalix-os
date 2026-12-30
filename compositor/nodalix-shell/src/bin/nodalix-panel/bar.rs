// SPDX-License-Identifier: GPL-3.0-or-later
//! What the bar looks like: the menus of the window in use on the left, the date and time in the
//! middle.

use egui::{Align2, Color32, FontId, Rect, Sense, Stroke, Ui, pos2, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::{
    menu::{self, TITLE_PAD},
    signs,
    status::{Link, Status},
};

/// The height of the bar, in logical pixels.
pub const HEIGHT: u32 = menu::BAR_HEIGHT as u32;

const MARK: f32 = 8.0;
const MARK_GAP: f32 = 8.0;
const ACTIVE_MARK: f32 = 24.0;
const APPS_WIDTH: f32 = 100.0;
/// The room of each sign at the right end, and of the battery's number.
const SIGN: f32 = 26.0;
const PERCENT: f32 = 40.0;

/// What the person clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// The button of the application view.
    Apps,
    /// The menu of a title; `left` is where the first title stands, from the edge.
    Menu {
        index: usize,
        left: u32,
    },
    Workspace(usize),
    /// The sound, the battery and the rest, at the right end.
    Quick,
    /// The date and time.
    Clock,
}

/// The button that opens the application view, at the start of the bar.
fn apps_button(ui: &Ui, palette: &Palette, font: FontId) -> bool {
    let whole = ui.max_rect();
    let area = Rect::from_min_size(
        pos2(whole.left() + 8.0, whole.top() + 4.0),
        vec2(APPS_WIDTH, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("apps"), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(area, 6.0, color(palette.control_bg_hover));
    }
    ui.painter().text(
        area.center(),
        Align2::CENTER_CENTER,
        "Aplicaciones",
        font,
        color(palette.text_primary),
    );
    response.clicked()
}

/// The marks of the workspaces: a dot each, longer for the one on screen. Returns where they
/// end and the one clicked.
fn marks(ui: &Ui, palette: &Palette, left: f32, active: &[bool]) -> (f32, Option<usize>) {
    let whole = ui.max_rect();
    let mut left = left;
    let mut clicked = None;
    for (position, &on) in active.iter().enumerate() {
        let width = if on { ACTIVE_MARK } else { MARK };
        // The whole height answers, so a small dot is not hard to hit.
        let area = Rect::from_min_size(
            pos2(left, whole.top()),
            vec2(width + MARK_GAP, whole.height()),
        );
        let response = ui.interact(
            area,
            ui.scope_id().with(("workspace", position)),
            Sense::click(),
        );
        let ink = if on {
            palette.text_primary
        } else if response.hovered() {
            palette.text_secondary
        } else {
            palette.text_tertiary
        };
        let mark = Rect::from_center_size(area.center(), vec2(width, MARK));
        ui.painter().rect_filled(mark, MARK / 2.0, color(ink));
        if response.clicked() {
            clicked = Some(position);
        }
        left += width + MARK_GAP;
    }
    (left, clicked)
}

/// Where the titles that end before `limit` go; the rest have no room.
fn fitting(start: f32, words: &[f32], limit: f32) -> Vec<(f32, f32)> {
    let mut titles = menu::titles(start, words);
    titles.retain(|(left, width)| left + width <= limit);
    titles
}

/// What the bar has to show.
pub struct Contents<'a> {
    /// For each workspace in order, whether it is the one on screen.
    pub workspaces: &'a [bool],
    /// The titles of the menus of the window in use, the application's name first.
    pub menus: &'a [String],
    pub time: &'a str,
    pub status: &'a Status,
    pub battery: Option<(u8, bool)>,
    /// A notification has come that has not been looked at.
    pub unread: bool,
}

/// Draws the bar and returns what the person clicked, if anything.
pub fn draw(ui: &mut Ui, palette: &Palette, contents: &Contents<'_>) -> Option<Click> {
    let &Contents {
        workspaces,
        menus,
        time,
        status,
        battery,
        unread,
    } = contents;
    let whole = ui.max_rect();
    let painter = ui.painter().clone();
    // Lets the blurred wallpaper through, which the engine draws behind the bar.
    painter.rect_filled(
        whole,
        0.0,
        color(palette.surface_panel).gamma_multiply(0.78),
    );
    painter.hline(
        whole.x_range(),
        whole.bottom() - 0.5,
        Stroke::new(1.0, color(palette.border_subtle)),
    );

    let font = FontId::proportional(13.0);
    let clock = painter.layout_no_wrap(time.to_owned(), font.clone(), color(palette.text_primary));
    let clock_left = whole.center().x - clock.size().x / 2.0;
    let date = Rect::from_center_size(whole.center(), vec2(clock.size().x + 24.0, 24.0));
    let date_pressed = ui.interact(date, ui.scope_id().with("clock"), Sense::click());
    if date_pressed.hovered() {
        painter.rect_filled(date, 6.0, color(palette.control_bg_hover));
    }
    let clock_right = clock_left + clock.size().x;
    painter.galley(
        pos2(clock_left, whole.center().y - clock.size().y / 2.0),
        clock,
        color(palette.text_primary),
    );
    // Something has come that has not been looked at.
    if unread {
        painter.circle_filled(
            pos2(clock_right + 7.0, whole.center().y),
            3.0,
            color(palette.accent_default),
        );
    }

    let apps = apps_button(ui, palette, font.clone());
    let after = whole.left() + 8.0 + APPS_WIDTH + 12.0;
    let (mut left, workspace) = marks(ui, palette, after, workspaces);
    if !workspaces.is_empty() {
        left += 12.0;
    }
    let mut clicked = workspace.map(Click::Workspace);
    if apps {
        clicked = Some(Click::Apps);
    }
    let words: Vec<_> = menus
        .iter()
        .enumerate()
        .map(|(index, title)| {
            // The application's name stands out from its menus.
            let ink = if index == 0 {
                palette.text_primary
            } else {
                palette.text_secondary
            };
            painter.layout_no_wrap(title.clone(), font.clone(), color(ink))
        })
        .collect();
    let widths: Vec<f32> = words.iter().map(|words| words.size().x).collect();
    let first = left;
    let titles = fitting(first, &widths, clock_left - 16.0);
    for (index, ((start, width), words)) in titles.into_iter().zip(words).enumerate() {
        let area = Rect::from_min_size(pos2(start, whole.top() + 4.0), vec2(width, 24.0));
        let response = ui.interact(area, ui.scope_id().with(("menu", index)), Sense::click());
        if response.hovered() {
            painter.rect_filled(area, 6.0, color(palette.control_bg_hover));
        }
        painter.galley(
            pos2(start + TITLE_PAD, area.center().y - words.size().y / 2.0),
            words,
            Color32::PLACEHOLDER,
        );
        if response.clicked() {
            clicked = Some(Click::Menu {
                index,
                left: first as u32,
            });
        }
    }
    if date_pressed.clicked() {
        clicked = Some(Click::Clock);
    }
    if tray(ui, palette, status, battery) {
        clicked = Some(Click::Quick);
    }
    clicked
}

/// What has a sign at the right end, from left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Sign {
    Quiet,
    Network(Link),
    Bluetooth,
    Sound(bool),
    Battery(u8, bool),
}

fn signs(status: &Status, battery: Option<(u8, bool)>) -> Vec<Sign> {
    let network = (status.link != Link::Unknown).then_some(Sign::Network(status.link));
    [
        status.quiet.then_some(Sign::Quiet),
        network,
        status.bluetooth.then_some(Sign::Bluetooth),
        // The speaker is always there: it is what the button was before anything was known.
        Some(Sign::Sound(
            status
                .volume
                .is_some_and(|(level, muted)| muted || level == 0),
        )),
        battery.map(|(percent, charging)| Sign::Battery(percent, charging)),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// The button of quick settings, which shows how the computer stands.
fn tray(ui: &Ui, palette: &Palette, status: &Status, battery: Option<(u8, bool)>) -> bool {
    let whole = ui.max_rect();
    let shown = signs(status, battery);
    let number = if battery.is_some() { PERCENT } else { 0.0 };
    let width = SIGN * shown.len() as f32 + number + 14.0;
    let area = Rect::from_min_size(
        pos2(whole.right() - 8.0 - width, whole.top() + 4.0),
        vec2(width, 24.0),
    );
    let response = ui.interact(area, ui.scope_id().with("status"), Sense::click());
    if response.hovered() {
        ui.painter()
            .rect_filled(area, 6.0, color(palette.control_bg_hover));
    }
    for (place, sign) in shown.iter().enumerate() {
        let at = Rect::from_min_size(
            pos2(area.left() + 7.0 + SIGN * place as f32, area.top()),
            vec2(SIGN, area.height()),
        );
        match *sign {
            Sign::Quiet => signs::moon(ui, palette, at),
            Sign::Network(Link::Wifi(strength)) => signs::wifi(ui, palette, at, strength),
            Sign::Network(Link::Wired) => signs::wired(ui, palette, at),
            Sign::Network(_) => signs::offline(ui, palette, at),
            Sign::Bluetooth => signs::bluetooth(ui, palette, at),
            Sign::Sound(silent) => signs::speaker(ui, palette, at, silent),
            Sign::Battery(percent, charging) => {
                signs::battery(ui, palette, at, percent, charging);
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
    response.clicked()
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput};
    use nodalia_theme::{Accent, Mode};
    use nodalix_shell::theme::install;

    fn frame(ctx: &egui::Context, events: Vec<Event>) -> Option<Click> {
        let palette = Mode::Dark.palette_with(Accent::Nodalix);
        let menus = ["Archivador".to_owned(), "Archivo".to_owned()];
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
                    workspaces: &[true, false],
                    menus: &menus,
                    time: "jue 24 dic  07:05",
                    status: &Status::default(),
                    battery: Some((80, false)),
                    unread: true,
                },
            );
        });
        // Nothing uploads the textures here.
        frame.textures_delta.clear();
        clicked
    }

    fn click(at: Pos2) -> Option<Click> {
        let ctx = egui::Context::default();
        install(&ctx, Mode::Dark, None);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        assert_eq!(frame(&ctx, vec![Event::PointerMoved(at)]), None);
        assert_eq!(frame(&ctx, vec![button(true)]), None);
        frame(&ctx, vec![button(false)])
    }

    /// Where the windows start, after two workspace marks.
    const FIRST_MARK: f32 = 8.0 + APPS_WIDTH + 12.0;
    const FIRST_TITLE: f32 = FIRST_MARK + ACTIVE_MARK + MARK_GAP + MARK + MARK_GAP + 12.0;

    #[test]
    fn a_click_on_the_status_opens_quick_settings() {
        assert_eq!(click(pos2(1280.0 - 30.0, 16.0)), Some(Click::Quick));
    }

    #[test]
    fn a_sign_is_shown_only_for_what_there_is_to_tell() {
        let quiet = Status::default();
        assert_eq!(signs(&quiet, None), [Sign::Sound(false)]);
        let all = Status {
            link: Link::Wifi(70),
            volume: Some((30, true)),
            bluetooth: true,
            quiet: true,
            newest: 0,
        };
        assert_eq!(
            signs(&all, Some((50, true))),
            [
                Sign::Quiet,
                Sign::Network(Link::Wifi(70)),
                Sign::Bluetooth,
                Sign::Sound(true),
                Sign::Battery(50, true),
            ]
        );
    }

    #[test]
    fn a_click_on_a_title_says_which_and_where_the_titles_start() {
        let first = click(pos2(FIRST_TITLE + 4.0, 16.0));
        assert_eq!(
            first,
            Some(Click::Menu {
                index: 0,
                left: FIRST_TITLE as u32
            })
        );
        let second = click(pos2(FIRST_TITLE + 110.0, 16.0));
        assert_eq!(
            second,
            Some(Click::Menu {
                index: 1,
                left: FIRST_TITLE as u32
            })
        );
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
    fn titles_that_would_reach_the_clock_are_left_out() {
        let widths = [100.0; 8];
        assert_eq!(fitting(100.0, &widths, 500.0).len(), 3);
        assert_eq!(fitting(100.0, &widths, 10_000.0).len(), 8);
        assert!(fitting(100.0, &widths, 50.0).is_empty());
    }
}
