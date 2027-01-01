// SPDX-License-Identifier: GPL-3.0-or-later
//! Rehearse an edge transfer without changing either workspace.

use smithay::{desktop::Window, output::Output, utils::Rectangle};

use super::{Group, MOST, id, inside, plan::Space};
use crate::{
    State,
    geometry::{self, Area, GAP},
    screens::{self, Bounds},
    tiling::Id,
    windows::memory,
};

#[derive(Debug)]
pub(crate) struct Landing {
    /// The incoming window, drawn separately from the other windows.
    pub area: Area,
    /// Other windows on this output, bottom to top, in global logical pixels.
    pub windows: Vec<Area>,
    key: u64,
    group: Option<Group>,
    usable: Area,
}

impl Landing {
    /// Only a floating window can track the drag vertically. Keep the
    /// prepared tree and all other rectangles intact during a hold.
    pub(crate) fn follow(&mut self, y: i32) {
        if self.group.is_none() {
            self.area.y = floating_y(self.usable, self.area.height, y);
        }
    }
}

/// Match output_of even when a parked window straddles the seam or its
/// previous output has gone away. Parked windows have no geometry in Space.
fn belongs<T: Copy + Eq>(frame: Bounds, outputs: &[(T, Bounds)], output: T) -> bool {
    screens::owner(frame, outputs.iter().copied())
        .or_else(|| outputs.first().map(|&(first, _)| first))
        == Some(output)
}

/// Reduce the margin before clipping any pixels. Keep the title bar reachable
/// even if the window is taller than the destination.
fn floating_y(usable: Area, height: i32, y: i32) -> i32 {
    let spare = usable.height.saturating_sub(height).max(0);
    let margin = (2 * GAP).min(spare / 2);
    y.clamp(
        usable.y.saturating_add(margin),
        usable.y.saturating_add(spare - margin),
    )
}

/// Enter from the opposite edge at the drag height.
fn floating(usable: Area, frame: Area, right: bool) -> Area {
    let dx = usable.width.saturating_sub(frame.width).max(0);
    let mx = (2 * GAP).min(dx / 2);
    Area {
        x: usable.x.saturating_add(if right { mx } else { dx - mx }),
        y: floating_y(usable, frame.height, frame.y),
        ..frame
    }
}

struct Resident {
    index: usize,
    request: (Id, Space),
}

/// Prepare the same tree retile will consume. Include candidates parked
/// before their first reflow, which may not have a leaf in the old tree yet.
fn reserve(
    group: &Group,
    area: Area,
    residents: &[Resident],
    incoming: (Id, Space),
    windows: &mut [Area],
) -> Option<(Area, Group)> {
    let trial = group.prepare(
        area,
        residents.iter().map(|r| r.request),
        incoming,
        residents.last().map(|r| r.request.0),
    )?;
    let slot = |id| trial.places.iter().find(|(own, _)| *own == id).map(|p| p.1);
    let landing = slot(incoming.0)?;
    for r in residents {
        windows[r.index] = slot(r.request.0)?;
    }
    Some((landing, trial))
}

impl State {
    pub(crate) fn plan_landing(
        &self,
        window: &Window,
        output: &Output,
        target: usize,
        right: bool,
    ) -> Option<Landing> {
        let key = self.workspaces.key_at(target)?;
        if target == self.workspaces.active() {
            return None;
        }
        self.space.output_geometry(output)?;
        let usable = self.usable_area(output);
        let area = inside(usable);
        let incoming = if self.mosaic.on {
            let request = Self::candidate(window, area);
            if request.is_none() && memory(window, |m| m.tiled) {
                return None;
            }
            request
        } else {
            None
        };
        let outputs: Vec<_> = self
            .space
            .outputs()
            .filter_map(|o| Some((o, self.space.output_geometry(o)?)))
            .collect();
        let mut windows = Vec::new();
        let mut residents = Vec::new();
        for (other, at) in self.workspaces.get(target) {
            let size = other.geometry().size;
            if !belongs(Rectangle::new(*at, size), &outputs, output) {
                continue;
            }
            let (fullscreen, snap, tiled) = memory(other, |m| (m.fullscreen, m.snap, m.tiled));
            if fullscreen {
                return None;
            }
            if incoming.is_some() {
                if let Some(request) = Self::candidate(other, area) {
                    residents.push(Resident {
                        index: windows.len(),
                        request,
                    });
                    if residents.len() >= MOST {
                        return None;
                    }
                } else if tiled {
                    return None;
                }
            }
            // show_workspace refits manual snaps to the current work area.
            windows.push(match snap {
                Some(snap) => geometry::snapped(usable, snap),
                None => Area {
                    x: at.x,
                    y: at.y,
                    width: size.w,
                    height: size.h,
                },
            });
        }
        let (area, group) = if let Some(request) = incoming {
            let group = self.mosaic.groups.get(&(key, output.name()));
            let (place, trial) = reserve(
                group.unwrap_or(&Group::default()),
                area,
                &residents,
                request,
                &mut windows,
            )?;
            (place, Some(trial))
        } else {
            let frame = self.space.element_geometry(window)?;
            let carried = Area {
                x: frame.loc.x,
                y: frame.loc.y,
                width: frame.size.w,
                height: frame.size.h,
            };
            (floating(usable, carried, right), None)
        };
        Some(Landing {
            area,
            windows,
            key,
            group,
            usable,
        })
    }

    /// The window is still on its original workspace. Only update the trees.
    /// The caller performs the actual move after the grab has ended.
    pub(crate) fn install_landing(&mut self, landing: Landing, window: &Window, output: &Output) {
        let origin = self.workspaces.key();
        let own = id(window);
        for ((key, _), group) in &mut self.mosaic.groups {
            if *key == origin && group.tree.ids().contains(&own) {
                group.tree.remove(own);
                group.places.retain(|(id, _)| *id != own);
                group.area = None;
            }
        }
        if let Some(group) = landing.group {
            self.mosaic
                .groups
                .insert((landing.key, output.name()), group);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        mosaic::{Limits, plan},
        tiling::{Pulled, Sizes},
    };

    const DESK: Area = Area {
        x: -1760,
        y: 120,
        width: 1608,
        height: 904,
    };

    #[test]
    fn a_floating_window_enters_opposite_the_exit_and_keeps_its_size_and_height() {
        let frame = Area {
            x: 800,
            y: 300,
            width: 610,
            height: 400,
        };
        let left = floating(DESK, frame, true);
        let right = floating(DESK, frame, false);
        assert_eq!(
            left,
            Area {
                x: DESK.x + 2 * GAP,
                ..frame
            }
        );
        assert_eq!(
            right,
            Area {
                x: DESK.x + DESK.width - frame.width - 2 * GAP,
                ..frame
            }
        );
        let high = floating(
            DESK,
            Area {
                y: i32::MIN,
                ..frame
            },
            true,
        );
        let low = floating(
            DESK,
            Area {
                y: i32::MAX,
                ..frame
            },
            true,
        );
        assert_eq!(high.y, DESK.y + 2 * GAP);
        assert_eq!(low.y + low.height, DESK.y + DESK.height - 2 * GAP);
    }

    #[test]
    fn small_screens_give_up_the_margin_before_clipping_the_window() {
        let near = Area {
            width: DESK.width - 6,
            height: DESK.height - 2,
            ..DESK
        };
        for right in [true, false] {
            assert_eq!(
                floating(DESK, near, right),
                Area {
                    x: DESK.x + 3,
                    y: DESK.y + 1,
                    ..near
                }
            );
            let large = Area {
                width: 2500,
                height: 1400,
                ..DESK
            };
            assert_eq!(floating(DESK, large, right), large);
        }
    }

    #[test]
    fn following_the_edge_matches_a_fresh_drop_and_leaves_tiles_alone() {
        let frame = Area {
            x: 80,
            y: 170,
            width: 410,
            height: 360,
        };
        let mut landing = Landing {
            area: floating(DESK, frame, false),
            windows: vec![DESK],
            key: 7,
            group: None,
            usable: DESK,
        };
        for y in [i32::MIN, 460, i32::MAX, 190] {
            landing.follow(y);
            assert_eq!(landing.area, floating(DESK, Area { y, ..frame }, false));
        }
        landing.group = Some(Group::default());
        let tiled = landing.area;
        landing.follow(540);
        assert_eq!(landing.area, tiled);
        assert_eq!(landing.windows, [DESK]);
    }

    #[test]
    fn parked_frames_belong_to_only_one_monitor_even_when_straddling_a_seam() {
        let outputs = [
            ("left", Bounds::new((-1280, 0).into(), (1280, 800).into())),
            ("main", Bounds::new((0, 80).into(), (1920, 1080).into())),
        ];
        let crossing = |x| Bounds::new((x, 200).into(), (400, 400).into());
        assert!(belongs(crossing(-200), &outputs, "left"));
        assert!(!belongs(crossing(-200), &outputs, "main"));
        assert!(belongs(crossing(-199), &outputs, "main"));
        assert!(!belongs(outputs[1].1, &outputs, "left"));
        assert!(belongs(crossing(3000), &outputs, "left"));
    }

    #[test]
    fn the_preview_preserves_a_manual_split_and_is_the_next_reflow() {
        let editor = plan::space(Limits::default(), (500, 460), DESK).unwrap();
        let incoming = plan::space(
            Limits {
                min: (460, 360),
                ..Limits::default()
            },
            (500, 460),
            DESK,
        )
        .unwrap();
        let mut group = Group::default();
        group.fit(DESK, [(3, editor), (4, editor)].into_iter(), None);
        group.tree.resize(
            3,
            Pulled {
                right: true,
                ..Pulled::default()
            },
            Area { width: 952, ..DESK },
            DESK,
            GAP,
            &Sizes::new(),
        );
        let before = group.tree.clone();
        // A floating utility remains between the two tile entries in stacking order.
        let utility = Area {
            x: -600,
            y: 400,
            width: 170,
            height: 240,
        };
        let mut windows = [DESK, utility, DESK];
        let residents = [
            Resident {
                index: 0,
                request: (4, editor),
            },
            Resident {
                index: 2,
                request: (3, editor),
            },
        ];
        let (place, mut prepared) =
            reserve(&group, DESK, &residents, (1, incoming), &mut windows).unwrap();
        assert_eq!(before, group.tree);
        assert_eq!(windows[1], utility);
        assert_eq!(windows[0].x, DESK.x + 952 + GAP);
        assert!(place.width >= 460 && place.height >= 360);
        let candidates = [(1, incoming), (3, editor), (4, editor)];
        assert!(prepared.fit(DESK, candidates.into_iter(), Some(1)));
        assert!(!prepared.fit(DESK, candidates.into_iter(), Some(1)));
        assert_eq!(prepared.places.len(), 3);
        for tile in [(1, place), (3, windows[2]), (4, windows[0])] {
            assert!(prepared.places.contains(&tile));
        }
    }

    #[test]
    fn an_older_incoming_id_cannot_displace_a_newly_parked_client() {
        let client = plan::space(
            Limits {
                min: (900, 600),
                ..Limits::default()
            },
            (900, 600),
            DESK,
        )
        .unwrap();
        let resident = Resident {
            index: 0,
            request: (9, client),
        };
        let empty = Group::default();
        assert!(reserve(&empty, DESK, &[resident], (1, client), &mut [DESK]).is_none());
        let (place, trial) = reserve(&empty, DESK, &[], (1, client), &mut []).unwrap();
        assert_eq!(place, DESK);
        assert_eq!(trial.places, [(1, DESK)]);
    }
}
