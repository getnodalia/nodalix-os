// SPDX-License-Identifier: GPL-3.0-or-later
//! Logical coordinates and physical timings for one row or column of displays.

#[path = "screens/live.rs"]
pub mod live;
#[path = "screens/modes.rs"]
pub mod modes;

use crate::geometry;
use smithay::utils::{Logical, Point, Rectangle, Size};
#[path = "../../../apps/ajustes/crates/ajustes-core/src/screen_profile.rs"]
mod profile;
#[cfg(test)]
use profile::LIMIT;
pub use profile::{Profile, Timing, valid_scale};
pub type Bounds = Rectangle<i32, Logical>;

impl Profile {
    pub fn load() -> Self {
        let Some(path) = profile::path() else {
            return Self::default();
        };
        match profile::read(&path) {
            Ok(None) => return Self::default(),
            Ok(Some(input)) => {
                if let Some(layout) = Self::parse(&input) {
                    return layout;
                }
            }
            Err(error) => tracing::warn!(%error, "cannot read screen profile"),
        }
        tracing::warn!(?path, "cannot use screen layout, using automatic placement");
        Self::default()
    }

    pub fn origins(&self, sizes: &[Size<i32, Logical>]) -> Vec<Point<i32, Logical>> {
        let sizes: Vec<_> = sizes.iter().map(|s| (s.w, s.h)).collect();
        self.offsets(&sizes).into_iter().map(Point::from).collect()
    }
}

/// A screen before a topology change and its destination. A removed
/// display has no successor and uses the first remaining work area.
pub struct Route {
    pub before: Bounds,
    pub after: Option<Bounds>,
}

pub struct Desktop {
    pub routes: Vec<Route>,
    pub screens: Vec<Bounds>,
    pub fallback: Bounds,
}

fn overlap(rect: Bounds, screen: Bounds) -> i64 {
    let length = |a: i32, w: i32, b: i32, h: i32| {
        let end = (i64::from(a) + i64::from(w.max(1))).min(i64::from(b) + i64::from(h));
        (end - i64::from(a.max(b))).max(0)
    };
    length(rect.loc.x, rect.size.w, screen.loc.x, screen.size.w)
        * length(rect.loc.y, rect.size.h, screen.loc.y, screen.size.h)
}

/// Choose the screen containing the most window pixels. A tie keeps
/// the first match, independent of the order of Wayland enter events.
pub fn owner<T>(window: Bounds, screens: impl Iterator<Item = (T, Bounds)>) -> Option<T> {
    screens
        .map(|(entry, area)| (overlap(window, area), entry))
        .filter(|(area, _)| *area > 0)
        .min_by_key(|(area, _)| std::cmp::Reverse(*area))
        .map(|(_, entry)| entry)
}

impl Desktop {
    pub fn window(&self, window: Bounds) -> Point<i32, Logical> {
        let route = owner(window, self.routes.iter().map(|r| (r, r.before)));
        if let Some(route) = route
            && let Some(to) = route.after
            && to.size == route.before.size
        {
            // Preserve deliberately overlapping or partly off-screen positions.
            return window.loc + (to.loc - route.before.loc);
        }
        if route.is_none() && self.screens.iter().any(|&s| overlap(window, s) > 0) {
            return window.loc;
        }
        let dest = route.and_then(|r| r.after).unwrap_or(self.fallback);
        let origin = route.map_or(dest.loc, |r| r.before.loc);
        let fit = |v: i32, from: i32, length: i32, size: i32| {
            v.saturating_sub(from)
                .clamp(0, (length - size.max(1)).max(0))
        };
        dest.loc
            + Point::from((
                fit(window.loc.x, origin.x, dest.size.w, window.size.w),
                fit(window.loc.y, origin.y, dest.size.h, window.size.h),
            ))
    }

    pub fn pointer(&self, at: Point<f64, Logical>) -> Point<f64, Logical> {
        if let Some(route) = self.routes.iter().find(|r| r.before.to_f64().contains(at))
            && let Some(to) = route.after
        {
            return geometry::clamp(at + (to.loc - route.before.loc).to_f64(), &[to]);
        }
        geometry::clamp(at, &self.screens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(x: i32, y: i32, w: i32, h: i32) -> Bounds {
        Rectangle::new((x, y).into(), (w, h).into())
    }

    #[test]
    fn screen_choices_follow_the_port_across_hotplug() {
        let config =
            Profile::parse("# studio\nrow center\nDP-2 1.25 # external\neDP-1 auto\nHDMI-A-1\n")
                .unwrap();
        let mut names = ["DP-4", "eDP-1", "DP-3", "DP-2"];
        names.sort_by_key(|name| config.rank(name));
        assert_eq!(names, ["DP-2", "eDP-1", "DP-4", "DP-3"]);
        assert_eq!(config.scale("DP-2"), Some(1.25));
        assert_eq!(config.scale("eDP-1"), None);
        assert_eq!(config.scale("DP-4"), None);
        assert_eq!(config.scale("HDMI-A-1"), None);
    }

    #[test]
    fn bad_layouts_never_apply_a_partial_configuration() {
        for value in [
            "",
            "row",
            "row top",
            "mirror start",
            "row end 1",
            "row center\nDP-1 1\nDP-1 2",
            "row end\nDP-1 1\nDP-2 NaN",
            "row end\neDP-1 inf",
            "column center\nDP-1 0.49",
            "row start\nHDMI-A-1 4.01",
            "row start\nDP-1 1 extra",
            "row start\nDP-1 1 800x600@0",
            "row start\nDP-1 auto 0x1200@60000",
            "row start\nDP-1 1 1920x1080@59940 extra",
            "row end\n../bad",
        ] {
            assert!(Profile::parse(value).is_none(), "{value}");
        }
        let large = format!("row start\n#{}", "a".repeat(LIMIT as usize));
        assert!(Profile::parse(&large).is_none());
        let ports = (0..65).map(|i| format!("\nDP-{i}")).collect::<String>();
        assert!(Profile::parse(&format!("row start{ports}")).is_none());
        assert_eq!(valid_scale("0.5"), Some(0.5));
        assert_eq!(valid_scale("4"), Some(4.0));
    }

    #[test]
    fn odd_sizes_and_different_scales_share_an_edge() {
        let sizes = [(1536, 864).into(), (1921, 1081).into(), (1280, 720).into()];
        let place = |config: &str| {
            Profile::parse(config)
                .unwrap()
                .origins(&sizes)
                .into_iter()
                .map(|p| (p.x, p.y))
                .collect::<Vec<_>>()
        };
        assert_eq!(place("row start"), [(0, 0), (1536, 0), (3457, 0)]);
        assert_eq!(place("row center"), [(0, 108), (1536, 0), (3457, 180)]);
        assert_eq!(place("row end"), [(0, 217), (1536, 0), (3457, 361)]);
        assert_eq!(place("column start"), [(0, 0), (0, 864), (0, 1945)]);
        assert_eq!(place("column center"), [(192, 0), (0, 864), (320, 1945)]);
        assert_eq!(place("column end"), [(385, 0), (0, 864), (641, 1945)]);
        assert!(Profile::default().origins(&[]).is_empty());
        assert_eq!(Profile::default().origins(&sizes)[1].x, 1536);
    }

    fn two_to_one() -> Desktop {
        let first = rect(0, 0, 1920, 1080);
        let other = rect(1920, 180, 1280, 720);
        let remaining = rect(0, 0, 1280, 720);
        Desktop {
            routes: vec![
                Route {
                    before: first,
                    after: None,
                },
                Route {
                    before: other,
                    after: Some(remaining),
                },
            ],
            screens: vec![remaining],
            fallback: rect(0, 32, 1280, 646),
        }
    }

    #[test]
    fn positions_are_local_to_the_surviving_monitor() {
        let d = two_to_one();
        assert_eq!(d.window(rect(2020, 275, 640, 400)), (100, 95).into());
        assert_eq!(d.window(rect(1920, 180, 1280, 720)), (0, 0).into());
        assert_eq!(d.pointer((2200.25, 287.75).into()), (280.25, 107.75).into());
        assert_eq!(d.pointer((1750., 890.).into()), (1279., 719.).into());
        assert_eq!(d.window(rect(1760, 200, 600, 300)), (-160, 20).into());
    }

    #[test]
    fn removed_monitor_uses_work_area_and_keeps_distinct_offsets() {
        let d = two_to_one();
        assert_eq!(d.window(rect(24, 18, 500, 250)), (24, 50).into());
        assert_eq!(d.window(rect(380, 240, 500, 250)), (380, 272).into());
        assert_eq!(d.window(rect(1700, 800, 400, 320)), (880, 358).into());
        assert_eq!(d.window(rect(0, 0, 1920, 1080)), (0, 32).into());
        assert_eq!(d.window(rect(-4000, -5000, 300, 120)), (0, 32).into());
    }

    #[test]
    fn the_largest_intersection_wins_even_with_extreme_coordinates() {
        let screens = [rect(0, 0, 900, 700), rect(900, 0, 800, 600)];
        let choose = |w| owner(w, screens.into_iter().enumerate());
        assert_eq!(choose(rect(850, 10, 100, 300)), Some(0));
        assert_eq!(choose(rect(851, 10, 100, 300)), Some(1));
        assert_eq!(choose(rect(i32::MAX - 1, i32::MIN, 200, 300)), None);
        assert_eq!(choose(rect(1000, 220, 0, 0)), Some(1));
    }

    #[test]
    fn connecting_and_disconnecting_ports_keeps_each_surviving_window_local() {
        let sizes: [Size<i32, Logical>; 3] =
            [(1365, 768).into(), (1920, 1080).into(), (800, 1280).into()];
        for header in [
            "row start",
            "row center",
            "row end",
            "column start",
            "column center",
            "column end",
        ] {
            let profile = Profile::parse(header).unwrap();
            let make = |mask: usize| {
                let ports: Vec<_> = (0..3).filter(|i| mask & (1usize << i) != 0).collect();
                let active: Vec<_> = ports.iter().map(|&i| sizes[i]).collect();
                ports
                    .into_iter()
                    .zip(profile.origins(&active))
                    .map(|(id, origin)| (id, Rectangle::new(origin, sizes[id])))
                    .collect::<Vec<_>>()
            };
            for a in 1..8 {
                let old = make(a);
                for b in 1..8 {
                    let new = make(b);
                    let desktop = Desktop {
                        screens: new.iter().map(|(_, bounds)| *bounds).collect(),
                        fallback: new[0].1,
                        routes: old
                            .iter()
                            .map(|&(id, before)| Route {
                                before,
                                after: new.iter().find(|(k, _)| *k == id).map(|p| p.1),
                            })
                            .collect(),
                    };
                    for route in &desktop.routes {
                        let shift = Point::from((123, 79));
                        let window = Rectangle::new(route.before.loc + shift, (450, 380).into());
                        let expected = route.after.unwrap_or(desktop.fallback);
                        assert_eq!(desktop.window(window), expected.loc + shift);
                        let pointer = desktop.pointer(window.loc.to_f64());
                        assert!(desktop.screens.iter().any(|s| s.to_f64().contains(pointer)));
                        if let Some(to) = route.after {
                            assert_eq!(pointer, (to.loc + shift).to_f64());
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_reused_output_can_be_smaller_and_in_another_row() {
        let small = rect(50, 720, 640, 360);
        let d = Desktop {
            screens: vec![small],
            fallback: small,
            routes: vec![Route {
                before: rect(0, 0, 1920, 1080),
                after: Some(small),
            }],
        };
        assert_eq!(d.window(rect(1800, 900, 200, 120)), (490, 960).into());
        assert_eq!(d.pointer((1200., 500.).into()), (689., 1079.).into());
    }
}
