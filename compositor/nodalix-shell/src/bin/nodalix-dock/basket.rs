// SPDX-License-Identifier: GPL-3.0-or-later
//! Dock-only artwork. Rasterise once per size, appearance and fill state.
//! The launcher's theme and the file manager's trash symbol stay independent.
use egui::{Color32, ColorImage};

fn sample(x: f32, y: f32, night: bool, full: bool) -> Color32 {
    let rgb = Color32::from_rgb;
    let white = rgb(252, 254, 255);
    let metal = if night {
        rgb(139, 164, 196)
    } else {
        rgb(164, 181, 203)
    };
    let shade = if night {
        rgb(45, 59, 83)
    } else {
        rgb(68, 87, 115)
    };
    let rim = (x / 0.39).powi(2) + ((y - 0.235) / 0.116).powi(2);
    let base = (x / 0.293).powi(2) + ((y - 0.855) / 0.078).powi(2);
    let mut ink = if (x / 0.32).powi(2) + ((y - 0.91) / 0.073).powi(2) <= 1. {
        Color32::from_black_alpha(47)
    } else {
        Color32::TRANSPARENT
    };

    // The inside and the far edge of the rolled lip.
    if rim <= 1. {
        ink = if rim > 0.80 {
            white.lerp_to_gamma(metal, (x + 0.38).clamp(0., 1.))
        } else {
            shade.lerp_to_gamma(metal, ((y - 0.14) * 5.).clamp(0., 1.))
        };
    }
    if full {
        // Papers lean in opposite directions and disappear behind the near edge.
        for (dx, dy, slope, colour) in [
            (-0.125, 0.055, -0.31, rgb(111, 199, 255)),
            (0.117, 0.075, 0.34, rgb(255, 195, 91)),
            (0.012, 0.123, -0.13, white),
        ] {
            let u = (x - dx) + (y - dy) * slope;
            let v = (y - dy) - (x - dx) * slope;
            if u.abs() < 0.139 && (0.0..0.30).contains(&v) {
                ink = if colour == white
                    && u.abs() < 0.093
                    && ((v - 0.06).abs() < 0.01 || (v - 0.105).abs() < 0.01)
                {
                    metal
                } else {
                    colour
                };
            }
        }
    }

    let depth = ((y - 0.235) / 0.62).clamp(0., 1.);
    let u = x / (0.375 - 0.082 * depth);
    let front = 0.235 + 0.10 * (1. - (x / 0.382).powi(2)).max(0.).sqrt();
    if y >= front && ((u.abs() <= 1. && y <= 0.855) || base <= 1.) {
        let light = (0.91 - 0.57 * u.powi(2) - 0.2 * u - 0.30 * depth).clamp(0., 1.);
        ink = metal.lerp_to_gamma(white, light);
        if u.abs() > 0.95 || (y > 0.855 && base > 0.68) {
            ink = metal.lerp_to_gamma(shade, 0.42);
        } else if (u + 0.78).abs() < 0.043 || (u - 0.86).abs() < 0.024 {
            ink = ink.lerp_to_gamma(white, 0.72);
        } else if (u * 2.).round().abs() <= 1.
            && (u * 2.).fract().abs().min(1. - (u * 2.).fract().abs()) < 0.121
            && (0.435..0.786).contains(&y)
        {
            ink = ink.lerp_to_gamma(shade, if full { 0.36 } else { 0.21 });
        }
    }
    if y >= 0.235 && (0.78..=1.14).contains(&rim) {
        ink = if rim < 1. { white } else { metal };
    }
    ink
}

pub(super) fn image(side: u32, night: bool, full: bool) -> ColorImage {
    let mut bytes = Vec::with_capacity((side * side * 4) as usize);
    for row in 0..side {
        for col in 0..side {
            let mut sum = [0_u16; 4];
            for dy in [0.25, 0.75] {
                for dx in [0.25, 0.75] {
                    let x = (col as f32 + dx) / side as f32 - 0.5;
                    let y = (row as f32 + dy) / side as f32;
                    let pixel = sample(x, y, night, full);
                    for (dst, channel) in sum.iter_mut().zip(pixel.to_array()) {
                        *dst += u16::from(channel);
                    }
                }
            }
            bytes.extend(sum.map(|v| ((v + 2) / 4) as u8));
        }
    }
    ColorImage::from_rgba_premultiplied([side as usize; 2], &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn both_appearances_have_a_clear_silhouette_and_a_visible_fill_state() {
        for side in [28, 44, 64, 105] {
            for night in [false, true] {
                let empty = image(side, night, false);
                let full = image(side, night, true);
                assert_eq!(empty.pixels[0], Color32::TRANSPARENT);
                assert_ne!(empty.pixels, image(side, !night, false).pixels);
                assert!(
                    empty.pixels.iter().filter(|c| c.a() > 220).count() > empty.pixels.len() / 3
                );
                let changed = full
                    .pixels
                    .iter()
                    .zip(&empty.pixels)
                    .filter(|(a, b)| a != b)
                    .count();
                assert!(changed > empty.pixels.len() / 12);
            }
        }
    }
}
