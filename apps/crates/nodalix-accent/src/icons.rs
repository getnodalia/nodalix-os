// SPDX-License-Identifier: GPL-3.0-or-later
//! Tint the accent layers in our installed SVGs before rasterising them.
//! No changes to the installed theme or user files.

use super::Tone;
use std::path::Path;

fn layer(path: &Path) -> Option<&str> {
    if path.extension()?.to_str()? != "svg" {
        return None;
    }
    let folder = path.parent()?;
    let group = folder.parent()?;
    if !matches!(
        group.parent()?.file_name()?.to_str()?,
        "Nodalix-Icons" | "Nodalix-Icons-Flat"
    ) {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    match (group.file_name()?.to_str()?, folder.file_name()?.to_str()?) {
        ("scalable", "places" | "devices" | "status" | "mimetypes") => Some("system"),
        ("apps", "scalable") | ("scalable", "apps") => name.strip_prefix("os.nodalix."),
        _ => None,
    }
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
        ("Vista", b"4DB2FF" | b"E2508F") => 3,
        ("Vista", b"BFE4FF" | b"CBEBFF" | b"FFC4CB") => 68,
        ("Weather", b"2169BE") => -27,
        ("Weather", b"3D93EC" | b"3A9DF0") => 2,
        ("Weather", b"8FD0FF") => 56,
        _ => return None,
    })
}

/// Only literal six-digit paints, never references, IDs, paths or alpha.
pub fn apply(path: &Path, data: &mut [u8], tone: Tone) {
    let Some(layer) = layer(path) else { return };
    let rgb = tone.rgb();
    const HEX: &[u8] = b"0123456789ABCDEF";
    let mut start = 0;
    while let Some(next) = data[start..].iter().position(|&b| b == b'#') {
        start += next + 1;
        let before = &data[..start];
        if ![b" fill=\"#" as &[u8], b" stroke=\"#", b" stop-color=\"#"]
            .iter()
            .any(|a| before.ends_with(a))
            || data.get(start + 6) != Some(&b'"')
        {
            continue;
        }
        let paint = &mut data[start..start + 6];
        let Some(delta) = shade(layer, paint) else {
            continue;
        };
        for (pair, channel) in paint.as_chunks_mut::<2>().0.iter_mut().zip(rgb) {
            let from = u32::from(channel);
            let to = if delta < 0 { 0 } else { 255 };
            let weight = u32::from(delta.unsigned_abs());
            let c = ((from * (100 - weight) + to * weight + 50) / 100) as usize;
            *pair = [HEX[c >> 4], HEX[c & 15]];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_paints_in_our_theme_change() {
        let icon = br##"<path fill="#2FC3D6" stroke="#E5484D" id="#2FC3D6" opacity=".8"/>"##;
        let tone = Tone::from_key("purple").unwrap();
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
            apply(&path, &mut data, Tone::from_key("red").unwrap());
            assert_eq!(
                data,
                br##"<stop stop-color="#E62D42"/><path fill="#FFFFFF"/>"##
            );
        }
    }
}
