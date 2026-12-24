// SPDX-License-Identifier: GPL-3.0-or-later
//! The line and block characters, drawn to the size of the cell. A font's own leave gaps between
//! rows, and the frames of `htop` or `tmux` fall apart.

/// One piece of a character, in fractions of the cell: (0, 0) is its top left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Block {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    /// How solid: the shades are not.
    pub alpha: f32,
}

/// The thickness of an arm of a line character.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    None,
    Light,
    Heavy,
    Double,
}

/// The arms that meet in the middle of the cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Lines {
    pub left: Weight,
    pub right: Weight,
    pub up: Weight,
    pub down: Weight,
    /// A corner that turns in a curve.
    pub rounded: bool,
}

/// Left, right, up and down of U+2500 to U+257F: 0 none, 1 light, 2 heavy, 3 double. The
/// diagonals are left to the font.
#[rustfmt::skip]
const ARMS: [&str; 128] = [
    "1100", "2200", "0011", "0022", "1100", "2200", "0011", "0022", "1100", "2200", "0011", "0022", "0101", "0201", "0102", "0202",
    "1001", "2001", "1002", "2002", "0110", "0210", "0120", "0220", "1010", "2010", "1020", "2020", "0111", "0211", "0121", "0112",
    "0122", "0221", "0212", "0222", "1011", "2011", "1021", "1012", "1022", "2021", "2012", "2022", "1101", "2101", "1201", "2201",
    "1102", "2102", "1202", "2202", "1110", "2110", "1210", "2210", "1120", "2120", "1220", "2220", "1111", "2111", "1211", "2211",
    "1121", "1112", "1122", "2121", "1221", "2112", "1212", "2221", "2212", "2122", "1222", "2222", "1100", "2200", "0011", "0022",
    "3300", "0033", "0301", "0103", "0303", "3001", "1003", "3003", "0310", "0130", "0330", "3010", "1030", "3030", "0311", "0133",
    "0333", "3011", "1033", "3033", "3301", "1103", "3303", "3310", "1130", "3330", "3311", "1133", "3333", "0101", "1001", "1010",
    "0110", "0000", "0000", "0000", "1000", "0010", "0100", "0001", "2000", "0020", "0200", "0002", "1200", "0012", "2100", "0021",
];

pub fn lines(c: char) -> Option<Lines> {
    let index = (c as u32).checked_sub(0x2500)?;
    let arms = ARMS.get(usize::try_from(index).ok()?)?.as_bytes();
    let weight = |i: usize| match arms[i] {
        b'1' => Weight::Light,
        b'2' => Weight::Heavy,
        b'3' => Weight::Double,
        _ => Weight::None,
    };
    let lines = Lines {
        left: weight(0),
        right: weight(1),
        up: weight(2),
        down: weight(3),
        rounded: (0x6d..=0x70).contains(&index),
    };
    (arms != b"0000").then_some(lines)
}

/// The solid pieces of a block element (U+2580 to U+259F).
pub fn blocks(c: char) -> Option<Vec<Block>> {
    let block = |left, top, right, bottom| Block {
        left,
        top,
        right,
        bottom,
        alpha: 1.0,
    };
    let full = block(0.0, 0.0, 1.0, 1.0);
    let code = c as u32;
    let eighths = |n: u32| n as f32 / 8.0;
    Some(match code {
        0x2580 => vec![block(0.0, 0.0, 1.0, 0.5)],
        0x2581..=0x2587 => vec![block(0.0, 1.0 - eighths(code - 0x2580), 1.0, 1.0)],
        0x2588 => vec![full],
        0x2589..=0x258f => vec![block(0.0, 0.0, eighths(0x2590 - code), 1.0)],
        0x2590 => vec![block(0.5, 0.0, 1.0, 1.0)],
        0x2591..=0x2593 => vec![Block {
            alpha: (code - 0x2590) as f32 / 4.0,
            ..full
        }],
        0x2594 => vec![block(0.0, 0.0, 1.0, 0.125)],
        0x2595 => vec![block(0.875, 0.0, 1.0, 1.0)],
        0x2596..=0x259f => {
            // Upper left 1, upper right 2, lower left 4, lower right 8.
            const QUADRANTS: [u8; 10] = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14];
            let set = QUADRANTS[(code - 0x2596) as usize];
            [
                (1, block(0.0, 0.0, 0.5, 0.5)),
                (2, block(0.5, 0.0, 1.0, 0.5)),
                (4, block(0.0, 0.5, 0.5, 1.0)),
                (8, block(0.5, 0.5, 1.0, 1.0)),
            ]
            .into_iter()
            .filter(|(bit, _)| set & bit != 0)
            .map(|(_, quadrant)| quadrant)
            .collect()
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_join_at_the_right_sides() {
        use Weight::{Double, Heavy, Light, None};
        let arms = |c| lines(c).map(|l| (l.left, l.right, l.up, l.down));
        assert_eq!(arms('─'), Some((Light, Light, None, None)));
        assert_eq!(arms('┏'), Some((None, Heavy, None, Heavy)));
        assert_eq!(arms('┘'), Some((Light, None, Light, None)));
        assert_eq!(arms('├'), Some((None, Light, Light, Light)));
        assert_eq!(arms('┴'), Some((Light, Light, Light, None)));
        assert_eq!(arms('╬'), Some((Double, Double, Double, Double)));
        assert_eq!(arms('╢'), Some((Light, None, Double, Double)));
        assert_eq!(arms('╿'), Some((None, None, Heavy, Light)));
        assert!(lines('╭').is_some_and(|l| l.rounded));
        assert!(!lines('┌').is_some_and(|l| l.rounded));
        assert_eq!(lines('╱'), Option::None);
        assert_eq!(lines('a'), Option::None);
    }

    #[test]
    fn blocks_cover_their_part() {
        let one = |c| blocks(c).map(|b| (b[0].left, b[0].top, b[0].right, b[0].bottom));
        assert_eq!(one('▄'), Some((0.0, 0.5, 1.0, 1.0)));
        assert_eq!(one('▌'), Some((0.0, 0.0, 0.5, 1.0)));
        assert_eq!(one('▝'), Some((0.5, 0.0, 1.0, 0.5)));
        assert_eq!(blocks('▚').map(|b| b.len()), Some(2));
        assert_eq!(blocks('▟').map(|b| b.len()), Some(3));
        assert_eq!(blocks('▒').map(|b| b[0].alpha), Some(0.5));
        assert_eq!(blocks('x'), None);
    }
}
