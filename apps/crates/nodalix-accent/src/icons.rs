// SPDX-License-Identifier: GPL-3.0-or-later
//! Choose the light or dark artwork and optional accent before rasterising our SVGs.
//! No changes to the installed theme or user files.

mod preferences;
pub use preferences::{Style, COLOR, MODE, SCHEMA};
use std::path::Path;

fn layer(path: &Path) -> Option<(&str, bool)> {
    if path.extension()?.to_str()? != "svg" {
        return None;
    }
    let folder = path.parent()?;
    let group = folder.parent()?;
    let flat = match group.parent()?.file_name()?.to_str()? {
        "Nodalix-Icons" => false,
        "Nodalix-Icons-Flat" => true,
        _ => return None,
    };
    let name = path.file_stem()?.to_str()?;
    let part = match (group.file_name()?.to_str()?, folder.file_name()?.to_str()?) {
        ("scalable", "places" | "devices" | "status" | "mimetypes") => "system",
        ("apps", "scalable") | ("scalable", "apps") => match name {
            "dev.danielmiguelt.Brujula" => "Brujula",
            "dev.danielmiguelt.Buzon" => "Buzon",
            "dev.danielmiguelt.Vinilo" | "vinilo" => "Vinilo",
            "nodalix-logo" | "nodalix-phone-link" => name,
            "os.nodalix.Store.Devel" => "Store",
            _ => match name.strip_prefix("os.nodalix.")? {
                id @ ("Archivador" | "Calculator" | "Calendar" | "Editor" | "Maps" | "Monitor"
                | "Notes" | "Reminders" | "Screenshot" | "Settings" | "Store"
                | "Terminal" | "Vista" | "Weather") => id,
                _ => return None,
            },
        },
        _ => return None,
    };
    Some((part, flat))
}

pub fn themed(path: &Path) -> bool {
    layer(path).is_some()
}

// Each paint has a signed lightness offset. Preserve the glass highlights,
// depth and separate semantic colours such as the capture LED and the sun.
// The two shipped themes use different colours for the same layer.
fn shade(layer: &str, paint: &[u8]) -> Option<i16> {
    Some(match (layer, paint) {
        ("system", b"2FC3D6") => 18,
        ("system", b"1590A8") => -11,
        ("Brujula", b"FFB44A" | b"F48B2C") => 27,
        ("Brujula", b"EE6410" | b"F07A22") => 0,
        ("Brujula", b"C9500A" | b"B9450A") => -27,
        ("Buzon", b"E0403F" | b"F2463A" | b"E52E26") => 0,
        ("Buzon", b"FF7A66" | b"FFC4CB") => 40,
        ("Buzon", b"C81C1C" | b"941010" | b"A31212" | b"5C0505") => -36,
        ("nodalix-logo", b"0B57E3" | b"1C86E8" | b"0B72D8" | b"0B5CEB") => 0,
        ("nodalix-logo", b"0A4FD6" | b"0B4BC0" | b"08368F") => -32,
        ("nodalix-logo", b"3BA4FF" | b"14B9D6" | b"1AC8D6" | b"35D3E4" | b"9CC4FF") => 46,
        ("nodalix-phone-link", b"0F9C86" | b"10B48C") => 0,
        ("nodalix-phone-link", b"35D6A8" | b"54C6B4") => 42,
        ("nodalix-phone-link", b"067A66" | b"057A66") => -28,
        ("Archivador", b"06306B") => -60,
        ("Archivador", b"0E4C9C") => -42,
        ("Archivador", b"1667C9") => -21,
        ("Archivador", b"2E8FEA" | b"17A3BA") => 0,
        ("Archivador", b"2F93F0") => 8,
        ("Archivador", b"6CC4FF") => 39,
        ("Archivador", b"A9E7F0") => 64,
        ("Settings", b"5A6784") => -40,
        ("Settings", b"484F62") => -46,
        ("Settings", b"565E72") => -26,
        ("Settings", b"6E778C" | b"35D3E4") => 6,
        ("Settings", b"8D96AA") => 32,
        ("Calculator", b"A95600") => -38,
        ("Calculator", b"F08208" | b"FFB72E") => 0,
        ("Calculator", b"FFB845") => 28,
        ("Calendar", b"3B7BEB") => -25,
        ("Calendar", b"A01810") => -36,
        ("Calendar", b"D92D25" | b"E0342C" | b"F2564D") => 0,
        ("Calendar", b"FF6257") => 24,
        ("Editor", b"C2338B" | b"A43BB5") => 0,
        ("Editor", b"EBB6F3") => 66,
        ("Maps", b"D92018" | b"F2564D") => -9,
        ("Maps", b"FF6A55") => 22,
        ("Monitor", b"2EE6A0" | b"17B981") => 32,
        ("Monitor", b"45F0B0") => 44,
        ("Monitor", b"7CFFD0") => 61,
        ("Notes", b"D99300" | b"F3A51E") => -26,
        ("Notes", b"FFB200" | b"FFB72E") => 0,
        ("Notes", b"FFD23F") => 28,
        ("Notes", b"6A3F05") => -63,
        ("Reminders", b"1754B8" | b"5C8A1C") => -30,
        ("Reminders", b"2674F0" | b"6C9F26") => 0,
        ("Reminders", b"6FB0FF" | b"C9E39A") => 49,
        ("Screenshot", b"2A2F9E" | b"28337F") => -43,
        ("Screenshot", b"4B5EE4") => 0,
        ("Screenshot", b"7FA2FF" | b"35D3E4") => 36,
        ("Screenshot", b"B7C1FF") => 63,
        ("Store", b"3D1EA8" | b"4A24C4" | b"4A2BBA") => -32,
        ("Store", b"6A3DF0" | b"7450E6") => 0,
        ("Store", b"A483FF") => 33,
        ("Store", b"D6C8FF" | b"CDBEFF") => 68,
        ("Terminal", b"1AA8FF") => 9,
        ("Terminal", b"6CF7E0" | b"35D3E4") => 48,
        ("Vinilo", b"FFB6C7") => 64,
        ("Vinilo", b"FF7586") => 33,
        ("Vinilo", b"F73963" | b"F03560") => 0,
        ("Vinilo", b"D91350") => -13,
        ("Vinilo", b"A90B40" | b"A5083B" | b"BC003F" | b"980331") => -32,
        ("Vista", b"4DB2FF" | b"E2508F") => 3,
        ("Vista", b"BFE4FF" | b"CBEBFF" | b"FFC4CB") => 68,
        ("Weather", b"2169BE") => -27,
        ("Weather", b"3D93EC" | b"3A9DF0") => 2,
        ("Weather", b"8FD0FF") => 56,
        _ => return None,
    })
}

fn mix(rgb: [u8; 3], target: [u8; 3], percent: u16) -> [u8; 3] {
    std::array::from_fn(|i| {
        ((u16::from(rgb[i]) * (100 - percent) + u16::from(target[i]) * percent + 50) / 100) as u8
    })
}

fn tint(name: &str, paint: &[u8], rgb: [u8; 3]) -> Option<[u8; 3]> {
    let delta = shade(name, paint)?;
    Some(mix(
        rgb,
        if delta < 0 { [0; 3] } else { [255; 3] },
        delta.unsigned_abs(),
    ))
}

// Glass has a dedicated three-stop plate. Keep the white highlights and
// metallic details of the object above it independent from this gradient.
fn glass(name: &str, paint: &[u8], plate: bool) -> Option<[u8; 3]> {
    Some(match (name, paint) {
        (_, b"FFFFFF") if plate => [69, 75, 88],
        (_, b"F4F5F8") if plate => [41, 46, 58],
        (_, b"E3E6ED") if plate => [24, 28, 38],
        ("Notes" | "Reminders" | "Calendar" | "Editor", b"FFFFFF") => [93, 102, 122],
        ("Notes" | "Reminders" | "Calendar" | "Editor", b"F6F7FA" | b"F3F4F8") => [52, 59, 76],
        ("Calendar", b"C9CEDA") => [137, 150, 172],
        ("Calendar", b"E3E6ED") => [102, 113, 136],
        ("Editor", b"3F8CFF") => [106, 177, 255],
        ("Notes" | "Reminders" | "Editor", b"C9CEDA") => [29, 34, 46],
        ("Notes" | "Reminders" | "Calendar" | "Editor", b"C3C9D6" | b"D3D8E3") => [163, 175, 198],
        ("Notes", b"8A92A6") => [202, 211, 227],
        ("Notes", b"4A5164") => [143, 156, 179],
        ("Terminal" | "Calculator", b"3A4053" | b"4A5164") => [108, 120, 146],
        _ => return None,
    })
}

// In Flat the coloured tile becomes a dark surface. Move its hue to the
// glyph, keeping the sun, camera LED, map pin and other small details distinct.
fn flat_paint(name: &str, paint: &[u8], plate: bool, hue: [u8; 3]) -> Option<[u8; 3]> {
    if plate {
        return Some(mix([22, 25, 34], hue, 14));
    }
    Some(match (name, paint) {
        ("Terminal" | "Monitor", b"FFFFFF") => [230, 235, 248],
        ("Terminal", b"414D73") | ("Monitor", b"46567E") => [75, 85, 109],
        ("Calendar" | "Notes" | "Editor" | "Reminders", b"BCC6D8" | b"C9E39A") => [116, 128, 154],
        ("Vinilo", b"F03560") => mix(hue, [0; 3], 65),
        ("Vinilo", b"FFB6C7") => mix(hue, [255; 3], 64),
        ("Notes", b"6A3F05") => mix(hue, [255; 3], 16),
        ("nodalix-phone-link", b"0F9C86") => [24, 35, 44],
        ("Calendar", b"F2564D") | ("Notes", b"FFB72E") | ("Editor", b"A43BB5") => hue,
        ("Notes" | "Editor" | "Calendar" | "Calculator", b"FFFFFF") => [203, 213, 233],
        ("Weather" | "Maps", b"FFFFFF") => mix(hue, [255; 3], 65),
        (_, b"FFFFFF") => mix(hue, [255; 3], 33),
        _ => return None,
    })
}

/// Only literal six-digit paints, never references, IDs, paths or alpha.
/// The original light version skips even the SVG scan.
pub fn apply(path: &Path, data: &mut [u8], style: Style) {
    let Some((name, flat)) = layer(path) else {
        return;
    };
    let system = name == "system";
    let tinted = system || style.tint_apps;
    let dark = !system && style.dark();
    if !tinted && !dark {
        return;
    }
    let rgb = style.tone.rgb();
    let mut hue = None;
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut start = 0;
    let mut stops = 0;
    while let Some(next) = data[start..].iter().position(|&b| b == b'#') {
        start += next + 1;
        let before = &data[..start];
        let stop = before.ends_with(b" stop-color=\"#");
        let fill = before.ends_with(b" fill=\"#");
        if !(stop || fill || before.ends_with(b" stroke=\"#")) || data.get(start + 6) != Some(&b'"')
        {
            continue;
        }
        let paint = &mut data[start..start + 6];
        let mut replacement = None;
        if dark && flat {
            // The first solid fill after the shadow is the flat tile. Avoid
            // coupling the variant to a particular corner radius or size.
            let plate = hue.is_none() && fill && paint != b"0B1020";
            if plate {
                let Some(tile) = std::str::from_utf8(paint)
                    .ok()
                    .and_then(|s| u32::from_str_radix(s, 16).ok())
                else {
                    continue;
                };
                let [_, r, g, b] = tile.to_be_bytes();
                hue = Some(if tinted { rgb } else { [r, g, b] });
            }
            if let Some(color) = hue {
                replacement = flat_paint(name, paint, plate, color);
            }
        } else if dark {
            if stop {
                stops += 1;
            }
            replacement = glass(name, paint, stop && stops <= 3);
            if name == "Editor" && paint == b"C2338B" {
                let ink = if tinted { rgb } else { [194, 51, 139] };
                replacement = Some(mix(ink, [255; 3], 34));
            }
        }
        if tinted && replacement.is_none() {
            replacement = tint(name, paint, rgb);
        }
        let Some(channels) = replacement else {
            continue;
        };
        for (pair, c) in paint.as_chunks_mut::<2>().0.iter_mut().zip(channels) {
            *pair = [HEX[usize::from(c >> 4)], HEX[usize::from(c & 15)]];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Tone;
    #[test]
    fn vinilo_keeps_the_glass_base_and_both_aliases_follow_the_icon_preferences() {
        for (theme, svg) in [
            (
                "Nodalix-Icons",
                r##"<stop stop-color="#FFFFFF"/><stop stop-color="#F73963"/>"##,
            ),
            (
                "Nodalix-Icons-Flat",
                r##"<rect fill="#F03560"/><circle fill="#FFFFFF"/><path fill="#F03560"/>"##,
            ),
        ] {
            for name in ["dev.danielmiguelt.Vinilo.svg", "vinilo.svg"] {
                let path = Path::new(theme).join("apps/scalable").join(name);
                let paint = |tint_apps, desktop_dark| {
                    let mut data = svg.as_bytes().to_vec();
                    let style = Style {
                        tone: Tone::from_key("blue").unwrap(),
                        tint_apps,
                        desktop_dark,
                        ..Style::default()
                    };
                    apply(&path, &mut data, style);
                    String::from_utf8(data).unwrap()
                };
                assert_eq!(paint(false, false), svg);
                assert!(paint(true, false).contains("#3584E4"));
                assert_ne!(paint(false, true), svg);
                assert_ne!(paint(false, true), paint(true, true));
                if theme == "Nodalix-Icons" {
                    assert!(paint(true, false).contains("#FFFFFF"));
                    assert!(paint(true, true).contains("#454B58"));
                }
            }
        }
    }

    #[test]
    fn original_icons_ignore_accent_in_both_modes_but_folders_still_follow_it() {
        for (theme, svg) in [
            (
                "Nodalix-Icons",
                r##"<stop stop-color="#FFFFFF"/><stop stop-color="#F4F5F8"/><stop stop-color="#E3E6ED"/><path fill="#2E8FEA"/><path fill="#FFFFFF"/>"##,
            ),
            (
                "Nodalix-Icons-Flat",
                r##"<rect fill="#0B1020"/><rect fill="#17A3BA"/><path fill="#FFFFFF"/>"##,
            ),
        ] {
            let path = Path::new(theme).join("apps/scalable/os.nodalix.Archivador.svg");
            let render = |style| {
                let mut data = svg.as_bytes().to_vec();
                apply(&path, &mut data, style);
                data
            };
            let day = Style::default();
            let night = Style {
                desktop_dark: true,
                ..day
            };
            assert_eq!(render(day), svg.as_bytes());
            assert_ne!(render(day), render(night));
            for base in [day, night] {
                for (_, key, _) in crate::ACCENTS {
                    let style = Style {
                        tone: Tone::from_key(key).unwrap(),
                        ..base
                    };
                    assert_eq!(render(style), render(base));
                    let tinted = Style {
                        tint_apps: true,
                        ..style
                    };
                    assert_ne!(render(tinted), render(style));
                    let mut folder = *br##"<path fill="#2FC3D6"/>"##;
                    apply(
                        &Path::new(theme).join("scalable/places/folder.svg"),
                        &mut folder,
                        style,
                    );
                    assert_ne!(folder, *br##"<path fill="#2FC3D6"/>"##);
                }
            }
        }
    }

    #[test]
    fn dark_glass_keeps_highlights_and_capture_led_and_excludes_foreign_art() {
        let path = Path::new("Nodalix-Icons/apps/scalable");
        let svg = br##"<stop stop-color="#FFFFFF"/><stop stop-color="#F4F5F8"/><stop stop-color="#E3E6ED"/><path fill="#FFFFFF" stroke="#FF5A4F"/>"##;
        let style = Style {
            desktop_dark: true,
            tint_apps: true,
            ..Style::default()
        };
        for other in [
            "other.svg",
            "os.nodalix.Unknown.svg",
            "dev.danielmiguelt.Pluma.svg",
        ] {
            let mut data = *svg;
            apply(&path.join(other), &mut data, style);
            assert_eq!(&data, svg);
        }
        let mut data = *svg;
        apply(&path.join("os.nodalix.Screenshot.svg"), &mut data, style);
        assert_ne!(&data, svg);
        assert!(data.ends_with(br##"<path fill="#FFFFFF" stroke="#FF5A4F"/>"##));
    }

    #[test]
    fn only_known_paints_in_our_theme_change() {
        let icon = br##"<path fill="#2FC3D6" stroke="#E5484D" id="#2FC3D6" opacity=".8"/>"##;
        let tone = Style {
            tone: Tone::from_key("purple").unwrap(),
            tint_apps: true,
            ..Style::default()
        };
        for path in [
            "Mine/scalable/places/folder.svg",
            "Nodalix-Icons/apps/scalable/other.svg",
            "Nodalix-Icons/scalable/places/folder.png",
            "Nodalix-Icons/symbolic/places/folder.svg",
        ] {
            let mut data = *icon;
            apply(Path::new(path), &mut data, tone);
            assert_eq!(data, *icon);
        }
        let mut data = *icon;
        apply(
            Path::new("Nodalix-Icons/scalable/places/folder.svg"),
            &mut data,
            tone,
        );
        assert!(data.starts_with(br##"<path fill="#A563BB""##));
        assert_eq!(&data[19..], &icon[19..]);
    }

    #[test]
    fn flat_and_glass_share_the_hue_and_leave_paper_white() {
        for (theme, color) in [
            ("Nodalix-Icons", "2E8FEA"),
            ("Nodalix-Icons-Flat", "17A3BA"),
        ] {
            let path = Path::new(theme).join("apps/scalable/os.nodalix.Archivador.svg");
            let mut data =
                format!(r##"<stop stop-color="#{color}"/><path fill="#FFFFFF"/>"##).into_bytes();
            apply(
                &path,
                &mut data,
                Style {
                    tone: Tone::from_key("red").unwrap(),
                    tint_apps: true,
                    ..Style::default()
                },
            );
            assert_eq!(
                data,
                br##"<stop stop-color="#E62D42"/><path fill="#FFFFFF"/>"##
            );
        }
    }
}
