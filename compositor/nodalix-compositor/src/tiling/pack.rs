// SPDX-License-Identifier: GPL-3.0-or-later
//! Rebuild five to eight tiles only when the current splits no longer work.
//! Each bit represents a leaf in the existing visual order. A set of leaves
//! needs only its Pareto frontier: neither join can shrink when a child grows.

use std::cmp::Reverse;

use super::{Area, Id, MAX_TILES, Minimum, Node, SMALL_TILES, Sizes};

#[derive(Clone, Copy)]
struct Cut {
    left: usize,
    row: bool,
    ratio: f64,
}

/// Keep the user's ratio wherever the same two groups still share a cut.
fn remember(node: &Node, ids: &[Id], cuts: &mut [Option<Cut>]) -> usize {
    match node {
        Node::Leaf(id) => ids.iter().position(|v| v == id).map_or(0, |i| 1 << i),
        Node::Split {
            row,
            ratio,
            first,
            second,
        } => {
            let left = remember(first, ids, cuts);
            let right = remember(second, ids, cuts);
            if left != 0 && right != 0 {
                cuts[left | right] = Some(Cut {
                    left,
                    row: *row,
                    ratio: *ratio,
                });
            }
            left | right
        }
    }
}

/// Back references to finalised, smaller sets. Only the winner builds nodes.
#[derive(Clone, Copy)]
struct Plan {
    size: Minimum,
    split: Option<(Cut, usize, usize)>,
    inversions: u32,
    retained: u32,
}

impl Plan {
    fn cost(self) -> (u32, Reverse<u32>) {
        (self.inversions, Reverse(self.retained))
    }

    fn offer(self, frontier: &mut Vec<Self>) {
        let Minimum(w, h) = self.size;
        if frontier.iter().any(|other| {
            let Minimum(x, y) = other.size;
            x <= w && y <= h && (x < w || y < h || other.cost() <= self.cost())
        }) {
            return;
        }
        frontier.retain(|other| other.size.0 < w || other.size.1 < h);
        frontier.push(self);
    }

    fn build(self, mask: usize, ids: &[Id], table: &[Vec<Self>]) -> Node {
        let Some((cut, a, b)) = self.split else {
            return Node::Leaf(ids[mask.trailing_zeros() as usize]);
        };
        let right = mask ^ cut.left;
        Node::Split {
            row: cut.row,
            ratio: cut.ratio,
            first: Box::new(table[cut.left][a].build(cut.left, ids, table)),
            second: Box::new(table[right][b].build(right, ids, table)),
        }
    }
}

/// Number of pairs that pass each other by putting these groups in this order.
fn crossings(mut left: usize, right: usize) -> u32 {
    let mut count = 0;
    while left != 0 {
        let earlier = (1 << left.trailing_zeros()) - 1;
        count += (right & earlier).count_ones();
        left &= left - 1;
    }
    count
}

fn solve(
    ids: &[Id],
    minima: &[Minimum],
    cuts: &[Option<Cut>],
    area: Area,
    gap: i32,
    ordered: bool,
) -> Option<Node> {
    let all = (1 << ids.len()) - 1;
    let mut table = vec![Vec::<Plan>::new(); all + 1];
    for mask in 1..=all {
        // An ordered subtree is a contiguous run of leaves.
        if ordered && !((mask >> mask.trailing_zeros()) + 1).is_power_of_two() {
            continue;
        }
        if mask.is_power_of_two() {
            table[mask].push(Plan {
                size: minima[mask.trailing_zeros() as usize],
                split: None,
                inversions: 0,
                retained: 0,
            });
            continue;
        }
        let mut frontier = Vec::new();
        // Pin the earliest leaf to the left: swapping children cannot
        // change minimum sizes. At most 3,025 partitions for all eight.
        let rest = mask & (mask - 1);
        let mut right = rest;
        while right != 0 {
            let left = mask ^ right;
            let moved = crossings(left, right);
            for row in [true, false] {
                let old = cuts[mask].filter(|cut| cut.left == left && cut.row == row);
                let cut = old.unwrap_or(Cut {
                    left,
                    row,
                    ratio: f64::from(left.count_ones()) / f64::from(mask.count_ones()),
                });
                for (i, a) in table[left].iter().enumerate() {
                    for (j, b) in table[right].iter().enumerate() {
                        let size = a.size.join(b.size, row, gap);
                        if size.fits(area) {
                            Plan {
                                size,
                                split: Some((cut, i, j)),
                                inversions: moved + a.inversions + b.inversions,
                                retained: u32::from(old.is_some()) + a.retained + b.retained,
                            }
                            .offer(&mut frontier);
                        }
                    }
                }
            }
            // First try only contiguous suffixes, then all subsets.
            right = if ordered {
                right & (right - 1)
            } else {
                (right - 1) & rest
            };
        }
        table[mask] = frontier;
    }
    table[all]
        .iter()
        .min_by_key(|p| (p.cost(), p.size.score(area)))
        .map(|p| p.build(all, ids, &table))
}

pub(super) fn arrange(
    ids: &[Id],
    area: Area,
    gap: i32,
    sizes: &Sizes,
    previous: Option<&Node>,
) -> Option<Node> {
    debug_assert!((SMALL_TILES + 1..=MAX_TILES).contains(&ids.len()));
    // Pad each rectangle to the right and below by one gap. The padded
    // tiles cannot overlap and must fit inside the equally padded output.
    // Even the product of two padded i32 dimensions can overflow i64.
    let pad = i128::from(gap.max(0));
    let mut free = (i128::from(area.width) + pad) * (i128::from(area.height) + pad);
    let mut minima = [Minimum(0, 0); MAX_TILES];
    for (i, &id) in ids.iter().enumerate() {
        let size = Minimum::leaf(id, sizes);
        free -= (i128::from(size.0) + pad) * (i128::from(size.1) + pad);
        if free < 0 || !size.fits(area) {
            return None;
        }
        minima[i] = size;
    }
    let mut cuts = vec![None; 1 << ids.len()];
    if let Some(node) = previous {
        remember(node, ids, &mut cuts);
    }
    solve(ids, &minima, &cuts, area, gap, true)
        .or_else(|| solve(ids, &minima, &cuts, area, gap, false))
}
