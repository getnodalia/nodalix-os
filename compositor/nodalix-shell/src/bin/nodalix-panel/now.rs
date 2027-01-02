// SPDX-License-Identifier: GPL-3.0-or-later
//! Inline controls stay on the display where the user opened them.
use crate::{
    bar::Click,
    media::{Source, Transport},
};
use egui::{Align2, FontId, Rect, Sense, Ui, vec2};
use nodalia_theme::{Palette, for_egui::color};
use nodalix_shell::signs;

const BUTTON: f32 = 28.;

// A playback indicator, never a microphone or audio monitor.
fn wave(playing: bool, motion: bool, time: f64) -> [f32; 5] {
    if !playing {
        return [3.; 5];
    }
    if !motion {
        return [5., 11., 7., 14., 6.];
    }
    std::array::from_fn(|i| {
        let phase = i as f64;
        let beat = (time * (5.2 + phase * 0.68) + phase * 1.63).sin() as f32;
        let peak = [6., 9., 11., 9., 6.][i];
        3. + peak * (0.5 + 0.5 * beat)
    })
}

#[derive(Clone, Default)]
struct Selection {
    owner: Option<String>,
    expanded: bool,
}

fn index(list: &[Source], selection: &Selection) -> usize {
    list.iter()
        .position(|p| Some(&p.owner) == selection.owner.as_ref())
        .unwrap_or_default()
}

/// Keep the right edge anchored so the transport controls never jump between tracks.
pub fn width(ui: &Ui, sources: &[Source]) -> f32 {
    let key = ui.scope_id().with("now-playing");
    let state = ui
        .ctx()
        .data(|d| d.get_temp::<Selection>(key))
        .unwrap_or_default();
    if state.expanded {
        return 232.;
    }
    let Some(source) = sources.get(index(sources, &state)) else {
        return 0.;
    };
    let label = ui.painter().layout_no_wrap(
        source.name.clone(),
        FontId::proportional(12.),
        egui::Color32::WHITE,
    );
    (label.size().x + 40.).clamp(70., 122.) + if sources.len() > 1 { BUTTON } else { 0. }
}

pub fn show(ui: &Ui, palette: &Palette, area: Rect, sources: &[Source]) -> Option<Click> {
    let id = ui.scope_id().with("now-playing");
    if sources.is_empty() || area.width() < BUTTON {
        ui.ctx().data_mut(|data| data.remove::<Selection>(id));
        return None;
    }
    let mut state = ui
        .ctx()
        .data_mut(|data| data.get_temp::<Selection>(id))
        .unwrap_or_default();
    let at = index(sources, &state);
    let source = &sources[at];
    if state.owner.as_ref().is_some_and(|s| *s != source.owner) {
        state = Selection::default();
    }
    let key = id.with(&source.owner);
    let painter = ui.painter();
    painter.rect_filled(
        area,
        12.0,
        color(palette.control_bg_pressed)
            .lerp_to_gamma(
                color(palette.accent_default),
                if source.playing { 0.12 } else { 0. },
            )
            .gamma_multiply(0.76),
    );
    let mut button = area;
    let mut clicked = None;
    // Keep the most useful actions if the display cannot fit all of them.
    if state.expanded {
        for (command, symbol) in [
            (Transport::Next, signs::NEXT),
            (
                Transport::Toggle,
                if source.playing {
                    signs::PAUSE
                } else {
                    signs::PLAY
                },
            ),
            (Transport::Previous, signs::PREVIOUS),
        ] {
            let reserve = if command == Transport::Next && source.toggle {
                3.
            } else {
                2.
            };
            if !source.allows(command) || button.width() < reserve * BUTTON {
                continue;
            }
            let mut slot = button;
            slot.min.x = slot.right() - BUTTON;
            button.max.x = slot.left();
            let response = ui.interact(slot, key.with(command as u8), Sense::click());
            let primary = command == Transport::Toggle;
            if primary || response.hovered() {
                let fill = if primary {
                    color(palette.accent_default)
                } else {
                    color(palette.control_bg_hover)
                };
                painter.circle_filled(slot.center(), slot.height().min(24.) * 0.46, fill);
            }
            symbol.paint(
                ui,
                Rect::from_center_size(slot.center(), vec2(16., 16.)),
                if primary {
                    palette.text_on_accent
                } else {
                    palette.text_primary
                },
            );
            if response.clicked() {
                clicked = Some(Click::Playback(at, command));
            }
        }
    }
    if sources.len() > 1 && button.width() >= BUTTON * 2. {
        let mut next = button;
        next.min.x = next.right() - BUTTON;
        button.max.x = next.left();
        let change = ui.interact(next, key.with("source"), Sense::click());
        if change.hovered() {
            painter.rect_filled(next, 10., color(palette.control_bg_hover));
        }
        painter.text(
            next.center(),
            Align2::CENTER_CENTER,
            format!("{}/{}", at + 1, sources.len()),
            FontId::proportional(11.),
            color(palette.text_primary),
        );
        if change.clicked() {
            state.owner = Some(sources[(at + 1) % sources.len()].owner.clone());
            ui.ctx().request_repaint();
        }
    }
    let hit = ui.interact(button, key.with("expand"), Sense::click());
    if hit.hovered() {
        painter.rect_filled(button, 12., color(palette.control_bg_hover));
    }
    let center = button.left_center() + vec2(14., 0.);
    let ink = if source.playing {
        palette.accent_text
    } else {
        palette.text_secondary
    };
    let motion = ui.ctx().global_style().animation_time > 0.;
    if source.playing && motion && ui.is_rect_visible(area) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    for (i, height) in wave(source.playing, motion, ui.input(|i| i.time))
        .into_iter()
        .enumerate()
    {
        let bar =
            Rect::from_center_size(center + vec2((i as f32 - 2.) * 3.4, 0.), vec2(2.1, height));
        painter.rect_filled(bar, 1., color(ink));
    }
    if button.width() > 52. {
        let text = if state.expanded && !source.title.is_empty() && button.width() > 114. {
            format!("{} · {}", source.name, source.title)
        } else {
            source.name.clone()
        };
        let mut job = egui::text::LayoutJob::simple_singleline(
            text,
            FontId::proportional(12.),
            color(palette.text_primary),
        );
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        job.wrap.max_width = button.width() - 36.;
        let label = painter.layout_job(job);
        painter.with_clip_rect(button).galley(
            button.left_center() + vec2(28., -label.size().y / 2.),
            label,
            color(palette.text_primary),
        );
    }
    if hit.middle_clicked() && source.toggle {
        clicked = Some(Click::Playback(at, Transport::Toggle));
    } else if hit.secondary_clicked() && sources.len() > 1 {
        state.owner = Some(sources[(at + 1) % sources.len()].owner.clone());
    } else if hit.clicked() {
        if source.controllable() && area.width() >= 2. * BUTTON {
            state.expanded = !state.expanded;
            state.owner = Some(source.owner.clone());
        } else if source.toggle {
            clicked = Some(Click::Playback(at, Transport::Toggle));
        } else {
            clicked = Some(Click::Mixer);
        }
    }
    if hit.clicked() || hit.secondary_clicked() {
        ui.ctx().request_repaint();
    }
    ui.ctx().data_mut(|data| data.insert_temp(id, state));
    clicked
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, pos2};
    use nodalia_theme::Mode;

    #[test]
    fn wave_is_bounded_and_only_moves_during_playback() {
        assert_ne!(wave(true, true, 0.), wave(true, true, 0.3));
        assert_eq!(wave(false, true, 1.), wave(false, true, 9.));
        assert_eq!(wave(true, false, 0.), wave(true, false, 1.));
        for n in 0..600 {
            assert!(
                wave(true, true, n as f64 / 60.)
                    .iter()
                    .all(|h| (3.0..=14.0).contains(h))
            );
        }
    }

    #[test]
    fn click_to_reveal_then_pause_or_open_the_mixer_for_a_game() {
        let ctx = egui::Context::default();
        let palette = nodalix_shell::theme::install(&ctx, Mode::Dark, None);
        let source = Source {
            owner: ":1.42".into(),
            playing: true,
            previous: true,
            toggle: true,
            next: true,
            ..Default::default()
        };
        let area = Rect::from_min_size(Pos2::ZERO, vec2(256., 24.));
        let send = |x, source: &Source, button| {
            let pos = pos2(x, 12.);
            let mut result = None;
            for pressed in [None, Some(true), Some(false), None] {
                let mut events = vec![Event::PointerMoved(pos)];
                if let Some(pressed) = pressed {
                    events.push(Event::PointerButton {
                        pos,
                        button,
                        pressed,
                        modifiers: Modifiers::NONE,
                    });
                }
                let mut frame = ctx.run_ui(
                    RawInput {
                        events,
                        screen_rect: Some(area),
                        ..Default::default()
                    },
                    |ui| {
                        result = show(ui, &palette, area, std::slice::from_ref(source)).or(result);
                    },
                );
                frame.textures_delta.clear();
            }
            result
        };
        let click = |x, source: &Source| send(x, source, PointerButton::Primary);
        assert_eq!(
            send(14., &source, PointerButton::Middle),
            Some(Click::Playback(0, Transport::Toggle))
        );
        assert_eq!(click(14., &source), None);
        assert_eq!(
            click(214., &source),
            Some(Click::Playback(0, Transport::Toggle))
        );
        assert_eq!(
            click(242., &source),
            Some(Click::Playback(0, Transport::Next))
        );
        assert_eq!(
            click(186., &source),
            Some(Click::Playback(0, Transport::Previous))
        );
        let game = Source {
            owner: "stream:Game".into(),
            ..Default::default()
        };
        assert_eq!(click(14., &game), Some(Click::Mixer));
    }
}
