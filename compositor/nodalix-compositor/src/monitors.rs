// SPDX-License-Identifier: GPL-3.0-or-later
//! How the screens are wanted: what GNOME's settings kept in `monitors.xml`, so that they
//! look as they did; and else each at its own resolution and fastest refresh.

use std::{collections::BTreeSet, path::PathBuf};

use roxmltree::{Document, Node};

/// What was kept about one screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Chosen {
    /// The socket, as `socket` writes it.
    pub connector: String,
    pub x: i32,
    pub y: i32,
    pub scale: f64,
    /// The resolution, in its own dots.
    pub size: (i32, i32),
    /// Refreshes a second.
    pub rate: f64,
}

/// The name of a socket the way GNOME writes it: it calls HDMI-A plain HDMI.
fn socket(name: &str) -> String {
    name.replacen("HDMI-A-", "HDMI-", 1)
}

fn child<'a, 'input>(node: Node<'a, 'input>, name: &str) -> Option<Node<'a, 'input>> {
    node.children().find(|child| child.has_tag_name(name))
}

fn value<T: std::str::FromStr>(node: Node<'_, '_>, name: &str) -> Option<T> {
    child(node, name)?.text()?.trim().parse().ok()
}

fn connector(monitor: Node<'_, '_>) -> Option<String> {
    Some(socket(&value::<String>(
        child(monitor, "monitorspec")?,
        "connector",
    )?))
}

fn screens(logical: Node<'_, '_>) -> Vec<Chosen> {
    let (Some(x), Some(y), Some(scale)) = (
        value::<i32>(logical, "x"),
        value::<i32>(logical, "y"),
        value::<f64>(logical, "scale"),
    ) else {
        return Vec::new();
    };
    if !(0.5..=4.0).contains(&scale) {
        return Vec::new();
    }
    logical
        .children()
        .filter(|child| child.has_tag_name("monitor"))
        .filter_map(|monitor| {
            let mode = child(monitor, "mode")?;
            Some(Chosen {
                connector: connector(monitor)?,
                x,
                y,
                scale,
                size: (value(mode, "width")?, value(mode, "height")?),
                rate: value(mode, "rate")?,
            })
        })
        .collect()
}

/// The screens of the arrangement kept for exactly the `connected` sockets, or nothing.
pub fn parse(xml: &str, connected: &[&str]) -> Vec<Chosen> {
    let connected: BTreeSet<String> = connected.iter().map(|name| socket(name)).collect();
    let Ok(document) = Document::parse(xml) else {
        return Vec::new();
    };
    document
        .root_element()
        .children()
        .filter(|node| node.has_tag_name("configuration"))
        .find_map(|configuration| {
            // Those turned off are part of which arrangement it is.
            let named: BTreeSet<String> = configuration
                .descendants()
                .filter(|node| node.has_tag_name("monitorspec"))
                .filter_map(|spec| value::<String>(spec, "connector"))
                .map(|name| socket(&name))
                .collect();
            (named == connected).then(|| {
                configuration
                    .children()
                    .filter(|node| node.has_tag_name("logicalmonitor"))
                    .flat_map(screens)
                    .collect()
            })
        })
        .unwrap_or_default()
}

/// What was kept about the screen on this socket.
pub fn chosen<'a>(kept: &'a [Chosen], name: &str) -> Option<&'a Chosen> {
    let name = socket(name);
    kept.iter().find(|chosen| chosen.connector == name)
}

/// Which of a screen's ways to show a picture to use: each is width, height, millihertz and
/// whether the screen prefers it.
pub fn pick(modes: &[(i32, i32, i32, bool)], kept: Option<&Chosen>) -> Option<usize> {
    let of_size = |size: (i32, i32)| {
        modes
            .iter()
            .enumerate()
            .filter(move |(_, mode)| (mode.0, mode.1) == size)
    };
    if let Some(kept) = kept {
        let away = |millihertz: i32| (f64::from(millihertz) / 1000.0 - kept.rate).abs();
        let near = of_size(kept.size).min_by(|a, b| away(a.1.2).total_cmp(&away(b.1.2)));
        if let Some((index, _)) = near {
            return Some(index);
        }
    }
    let preferred = modes.iter().find(|mode| mode.3).or_else(|| modes.first())?;
    of_size((preferred.0, preferred.1))
        .max_by_key(|(_, mode)| mode.2)
        .map(|(index, _)| index)
}

/// The arrangement kept for these sockets, read from the person's settings.
pub fn kept(connected: &[&str]) -> Vec<Chosen> {
    let folder = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    folder
        .and_then(|folder| std::fs::read_to_string(folder.join("monitors.xml")).ok())
        .map(|xml| parse(&xml, connected))
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEPT: &str = r#"<monitors version="2">
  <configuration>
    <logicalmonitor>
      <x>0</x><y>0</y><scale>1.5</scale>
      <monitor>
        <monitorspec><connector>eDP-1</connector><vendor>AAA</vendor></monitorspec>
        <mode><width>2560</width><height>1600</height><rate>165.000</rate></mode>
      </monitor>
    </logicalmonitor>
  </configuration>
  <configuration>
    <logicalmonitor>
      <x>0</x><y>240</y><scale>1.5</scale>
      <monitor>
        <monitorspec><connector>eDP-1</connector></monitorspec>
        <mode><width>2560</width><height>1600</height><rate>60.000</rate></mode>
      </monitor>
    </logicalmonitor>
    <logicalmonitor>
      <x>1707</x><y>0</y><scale>1</scale><primary>yes</primary>
      <monitor>
        <monitorspec><connector>HDMI-1</connector></monitorspec>
        <mode><width>2560</width><height>1440</height><rate>143.998</rate></mode>
      </monitor>
    </logicalmonitor>
  </configuration>
</monitors>"#;

    #[test]
    fn the_arrangement_for_exactly_these_screens_is_taken() {
        let one = parse(KEPT, &["eDP-1"]);
        assert_eq!(one.len(), 1);
        assert_eq!((one[0].x, one[0].y, one[0].scale), (0, 0, 1.5));
        assert_eq!(one[0].size, (2560, 1600));

        // The kernel's name for that socket is not the one GNOME writes.
        let two = parse(KEPT, &["HDMI-A-1", "eDP-1"]);
        assert_eq!(two.len(), 2);
        let desk = chosen(&two, "HDMI-A-1").expect("the monitor");
        assert_eq!((desk.x, desk.y, desk.scale), (1707, 0, 1.0));
        assert!((desk.rate - 143.998).abs() < 1e-6);

        assert!(parse(KEPT, &["DP-3"]).is_empty());
        assert!(parse(KEPT, &["eDP-1", "DP-3"]).is_empty());
    }

    #[test]
    fn what_makes_no_sense_is_left_aside() {
        assert!(parse("<monitors", &["eDP-1"]).is_empty());
        let silly = KEPT.replace("<scale>1.5</scale>", "<scale>90</scale>");
        assert!(parse(&silly, &["eDP-1"]).is_empty());
    }

    #[test]
    fn a_disabled_screen_counts_to_tell_the_arrangement_apart() {
        let lid = KEPT.replace(
            "<logicalmonitor>\n      <x>0</x><y>240</y>",
            "<disabled><monitorspec><connector>DP-2</connector></monitorspec></disabled>\n\
             <logicalmonitor>\n      <x>0</x><y>240</y>",
        );
        assert_eq!(parse(&lid, &["eDP-1", "HDMI-A-1", "DP-2"]).len(), 2);
    }

    /// Width, height, millihertz and whether the screen prefers it.
    const MODES: [(i32, i32, i32, bool); 4] = [
        (2560, 1440, 59_951, true),
        (2560, 1440, 143_998, false),
        (3840, 2160, 30_000, false),
        (1920, 1080, 240_000, false),
    ];

    #[test]
    fn with_nothing_kept_it_is_the_screens_resolution_at_its_fastest() {
        assert_eq!(pick(&MODES, None), Some(1));
        assert_eq!(pick(&[], None), None);
    }

    #[test]
    fn what_was_kept_is_used_if_the_screen_can() {
        let mut kept = parse(KEPT, &["eDP-1", "HDMI-A-1"]);
        let desk = kept.pop().expect("the monitor");
        assert_eq!(pick(&MODES, Some(&desk)), Some(1));
        let slow = Chosen {
            rate: 60.0,
            ..desk.clone()
        };
        assert_eq!(pick(&MODES, Some(&slow)), Some(0));
        let gone = Chosen {
            size: (1280, 720),
            ..desk
        };
        assert_eq!(pick(&MODES, Some(&gone)), Some(1));
    }
}
