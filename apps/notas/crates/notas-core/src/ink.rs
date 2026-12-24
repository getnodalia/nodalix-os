//! Drawings in notes: strokes kept as an SVG file, so that any other program shows them as a
//! picture and nothing is lost on the way back.

use std::fmt::Write as _;
use std::fs;
use std::io::{self, Write as _};
use std::path::Path;

/// The width every drawing has, in its own units; it is scaled to the column it is shown in.
pub const WIDTH: f32 = 640.0;
/// A drawing grows as it is drawn on, up to this.
pub const TALLEST: f32 = 4000.0;
/// A file larger than this is not read.
const BYTES: u64 = 8 * 1024 * 1024;
/// What marks the files made here. Others are left as they are.
const MARK: &str = "data-nodalix=\"drawing\"";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pen {
    /// The colour of the text: dark on a light page, light on a dark one.
    Ink,
    Red,
    Green,
    Blue,
    /// Wide and see-through.
    Marker,
}

impl Pen {
    pub const ALL: [Pen; 5] = [Pen::Ink, Pen::Red, Pen::Green, Pen::Blue, Pen::Marker];

    fn name(self) -> &'static str {
        match self {
            Pen::Ink => "ink",
            Pen::Red => "red",
            Pen::Green => "green",
            Pen::Blue => "blue",
            Pen::Marker => "marker",
        }
    }

    /// Its colour; the ink has the one of the page it is on.
    pub fn rgb(self) -> Option<[u8; 3]> {
        match self {
            Pen::Ink => None,
            Pen::Red => Some([0xe5, 0x48, 0x4d]),
            Pen::Green => Some([0x30, 0xa4, 0x6c]),
            Pen::Blue => Some([0x0a, 0x84, 0xff]),
            Pen::Marker => Some([0xff, 0xcc, 0x00]),
        }
    }

    pub fn width(self) -> f32 {
        match self {
            Pen::Marker => 18.0,
            _ => 2.5,
        }
    }

    pub fn opacity(self) -> f32 {
        match self {
            Pen::Marker => 0.4,
            _ => 1.0,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Stroke {
    pub pen: Pen,
    pub points: Vec<[f32; 2]>,
}

impl Stroke {
    /// Whether it passes within `radius` of `at`.
    fn near(&self, at: [f32; 2], radius: f32) -> bool {
        let reach = radius + self.pen.width() / 2.0;
        let apart = |a: [f32; 2], b: [f32; 2]| {
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let length = dx * dx + dy * dy;
            let along = if length > 0.0 {
                (((at[0] - a[0]) * dx + (at[1] - a[1]) * dy) / length).clamp(0.0, 1.0)
            } else {
                0.0
            };
            (at[0] - a[0] - along * dx).hypot(at[1] - a[1] - along * dy)
        };
        match self.points.as_slice() {
            [one] => apart(*one, *one) <= reach,
            points => points.windows(2).any(|p| apart(p[0], p[1]) <= reach),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub height: f32,
    pub strokes: Vec<Stroke>,
}

impl Default for Drawing {
    fn default() -> Self {
        Self {
            height: 240.0,
            strokes: Vec::new(),
        }
    }
}

impl Drawing {
    /// Makes room under `y`, so that there is always somewhere to go on.
    pub fn grow(&mut self, y: f32) {
        if y > self.height - 40.0 {
            self.height = (y + 120.0).min(TALLEST).max(self.height).round();
        }
    }

    /// Takes away the strokes passing within `radius` of `at`.
    pub fn erase(&mut self, at: [f32; 2], radius: f32) -> bool {
        let before = self.strokes.len();
        self.strokes.retain(|s| !s.near(at, radius));
        self.strokes.len() != before
    }

    pub fn to_svg(&self) -> String {
        let height = self.height;
        let mut out = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" {MARK} width=\"{WIDTH}\" \
             height=\"{height}\" viewBox=\"0 0 {WIDTH} {height}\" fill=\"none\" \
             stroke-linecap=\"round\" stroke-linejoin=\"round\">\n"
        );
        for stroke in &self.strokes {
            let colour = stroke.pen.rgb().map_or_else(
                || "currentColor".to_string(),
                |[r, g, b]| format!("#{r:02x}{g:02x}{b:02x}"),
            );
            let _ = write!(
                out,
                "<polyline data-pen=\"{}\" stroke=\"{colour}\" stroke-width=\"{}\" \
                 stroke-opacity=\"{}\" points=\"",
                stroke.pen.name(),
                stroke.pen.width(),
                stroke.pen.opacity(),
            );
            // A lone point is written twice, so that it shows as a dot.
            let again = (stroke.points.len() == 1).then(|| stroke.points[0]);
            for (number, [x, y]) in stroke.points.iter().copied().chain(again).enumerate() {
                let space = if number > 0 { " " } else { "" };
                let _ = write!(out, "{space}{x:.1},{y:.1}");
            }
            out.push_str("\"/>\n");
        }
        out.push_str("</svg>\n");
        out
    }

    /// The drawing in a file made here; `None` for any other.
    pub fn from_svg(svg: &str) -> Option<Self> {
        let root = svg.lines().next()?;
        if !root.starts_with("<svg ") || !root.contains(MARK) {
            return None;
        }
        let value = |line: &str, name: &str| {
            let from = line.find(&format!(" {name}=\""))? + name.len() + 3;
            let rest = &line[from..];
            Some(rest[..rest.find('"')?].to_string())
        };
        let height: f32 = value(root, "height")?.parse().ok()?;
        if !(1.0..=TALLEST).contains(&height) {
            return None;
        }
        let strokes = svg
            .lines()
            .filter(|l| l.starts_with("<polyline "))
            .filter_map(|line| {
                let name = value(line, "data-pen")?;
                let pen = Pen::ALL.into_iter().find(|p| p.name() == name)?;
                let points: Vec<[f32; 2]> = value(line, "points")?
                    .split_whitespace()
                    .filter_map(|pair| {
                        let (x, y) = pair.split_once(',')?;
                        let (x, y): (f32, f32) = (x.parse().ok()?, y.parse().ok()?);
                        (x.is_finite() && y.is_finite()).then_some([x, y])
                    })
                    .collect();
                (!points.is_empty()).then_some(Stroke { pen, points })
            })
            .collect();
        Some(Self { height, strokes })
    }

    pub fn read(path: &Path) -> Option<Self> {
        if fs::metadata(path).ok()?.len() > BYTES {
            return None;
        }
        Self::from_svg(&fs::read_to_string(path).ok()?)
    }

    /// Writes it over `path` in one step: a crash leaves the drawing as it was.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut beside = path.as_os_str().to_owned();
        beside.push(".part");
        let beside = Path::new(&beside);
        let mut file = fs::File::create(beside)?;
        file.write_all(self.to_svg().as_bytes())?;
        file.sync_all()?;
        fs::rename(beside, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(pen: Pen, points: &[[f32; 2]]) -> Stroke {
        Stroke {
            pen,
            points: points.to_vec(),
        }
    }

    #[test]
    fn a_drawing_comes_back_as_it_was_written() {
        let drawing = Drawing {
            height: 300.0,
            strokes: vec![
                line(Pen::Ink, &[[1.0, 2.0], [3.5, 4.0]]),
                line(Pen::Marker, &[[10.0, 10.0], [90.0, 10.0]]),
            ],
        };
        let svg = drawing.to_svg();
        assert!(svg.contains("stroke=\"currentColor\""));
        assert_eq!(Drawing::from_svg(&svg), Some(drawing));
        assert_eq!(
            Drawing::from_svg("<svg width=\"9\" height=\"9\">\n</svg>"),
            None
        );
        assert_eq!(Drawing::from_svg(""), None);
    }

    #[test]
    fn the_eraser_takes_the_strokes_it_touches() {
        let mut drawing = Drawing {
            strokes: vec![
                line(Pen::Ink, &[[0.0, 0.0], [100.0, 0.0]]),
                line(Pen::Red, &[[50.0, 80.0]]),
            ],
            ..Drawing::default()
        };
        assert!(!drawing.erase([50.0, 40.0], 8.0));
        assert!(drawing.erase([50.0, 5.0], 8.0));
        assert_eq!(drawing.strokes.len(), 1);
        assert!(drawing.erase([52.0, 82.0], 8.0));
        assert!(drawing.strokes.is_empty());
    }

    #[test]
    fn it_grows_as_it_is_drawn_on() {
        let mut drawing = Drawing::default();
        drawing.grow(100.0);
        assert_eq!(drawing.height, 240.0);
        drawing.grow(230.0);
        assert_eq!(drawing.height, 350.0);
        drawing.grow(9000.0);
        assert_eq!(drawing.height, TALLEST);
    }
}
