//! The sky as a small drawing, in colour.

use nodalix_nui::theme::Look as Theme;
use nodalix_nui::ui::{pos2, vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke};
use tiempo_core::{Look, Sky};

use crate::i18n::tr;

pub fn sky_name(sky: Sky) -> &'static str {
    match sky {
        Sky::Clear => tr("Clear"),
        Sky::Fair => tr("Mostly clear"),
        Sky::PartlyCloudy => tr("Partly cloudy"),
        Sky::Cloudy => tr("Cloudy"),
        Sky::Fog => tr("Fog"),
        Sky::LightRain => tr("Light rain"),
        Sky::Rain => tr("Rain"),
        Sky::HeavyRain => tr("Heavy rain"),
        Sky::Sleet => tr("Sleet"),
        Sky::Snow => tr("Snow"),
        Sky::Thunder => tr("Thunderstorm"),
        Sky::Unknown => "",
    }
}

const SUN: Color32 = Color32::from_rgb(0xf6, 0xae, 0x2d);
const MOON: Color32 = Color32::from_rgb(0x8f, 0x9f, 0xd0);
const WATER: Color32 = Color32::from_rgb(0x3b, 0x93, 0xe8);
const BOLT: Color32 = Color32::from_rgb(0xf2, 0xc0, 0x19);

struct Pen<'a> {
    painter: &'a Painter,
    rect: Rect,
}

impl Pen<'_> {
    /// A point of the drawing, on a square of side one.
    fn at(&self, x: f32, y: f32) -> Pos2 {
        self.rect.min + vec2(x, y) * self.rect.width()
    }

    fn size(&self, length: f32) -> f32 {
        length * self.rect.width()
    }

    fn disc(&self, x: f32, y: f32, radius: f32, fill: Color32) {
        self.painter
            .circle_filled(self.at(x, y), self.size(radius), fill);
    }

    fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, ink: Color32) {
        let ends = [self.at(from.0, from.1), self.at(to.0, to.1)];
        let width = self.size(width).max(1.0);
        self.painter.line_segment(ends, Stroke::new(width, ink));
        // Round ends.
        for end in ends {
            self.painter.circle_filled(end, width / 2.0, ink);
        }
    }

    fn sun(&self, x: f32, y: f32, radius: f32) {
        self.disc(x, y, radius, SUN);
        for ray in 0..8 {
            let angle = ray as f32 * std::f32::consts::FRAC_PI_4;
            let (sin, cos) = angle.sin_cos();
            let point = |far: f32| (x + cos * radius * far, y + sin * radius * far);
            self.line(point(1.4), point(1.8), radius * 0.26, SUN);
        }
    }

    /// A crescent: the strip between a circle's left side and a flatter arc inside it.
    fn moon(&self, x: f32, y: f32, radius: f32) {
        const STEPS: u32 = 24;
        let mut mesh = Mesh::default();
        let (mut outer, mut inner) = (Vec::new(), Vec::new());
        for step in 0..=STEPS {
            // From the top tip, round the left, to the bottom tip.
            let t = step as f32 / STEPS as f32;
            let (sin, cos) = (t * std::f32::consts::PI).sin_cos();
            let across = x + 0.25 * radius;
            outer.push(self.at(across - sin * radius * 1.05, y - cos * radius));
            inner.push(self.at(across - sin * radius * 0.35, y - cos * radius));
        }
        for (a, b) in outer.iter().zip(&inner) {
            mesh.colored_vertex(*a, MOON);
            mesh.colored_vertex(*b, MOON);
        }
        for step in 0..STEPS {
            let at = step * 2;
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at + 1, at + 3, at + 2);
        }
        self.painter.add(Shape::mesh(mesh));
        // The edges again as lines, which are smoothed. Open ones: a closed outline would
        // sprout spikes at the sharp tips.
        for edge in [outer, inner] {
            self.painter.add(Shape::line(edge, Stroke::new(1.0, MOON)));
        }
    }

    fn cloud(&self, x: f32, y: f32, scale: f32, fill: Color32) {
        let disc = |dx: f32, dy: f32, r: f32| {
            self.disc(x + dx * scale, y + dy * scale, r * scale, fill);
        };
        disc(-0.22, 0.04, 0.17);
        disc(-0.02, -0.07, 0.24);
        disc(0.23, 0.02, 0.19);
        let base = Rect::from_min_max(
            self.at(x - 0.22 * scale, y + 0.02 * scale),
            self.at(x + 0.23 * scale, y + 0.21 * scale),
        );
        self.painter.rect_filled(base, 0.0, fill);
    }

    fn drops(&self, count: u8) {
        let gap = 0.17;
        let first = 0.5 - gap * f32::from(count - 1) / 2.0;
        for drop in 0..count {
            let x = first + gap * f32::from(drop);
            self.line((x + 0.03, 0.73), (x - 0.03, 0.9), 0.065, WATER);
        }
    }

    fn flakes(&self, at: &[(f32, f32)]) {
        for (x, y) in at {
            self.disc(*x, *y, 0.05, WATER.lerp_to_gamma(Color32::WHITE, 0.35));
        }
    }

    fn bolt(&self) {
        // Two triangles that share the step in the middle.
        for corners in [
            [(0.56, 0.6), (0.38, 0.82), (0.52, 0.8)],
            [(0.62, 0.76), (0.48, 0.78), (0.42, 0.99)],
        ] {
            let points = corners.map(|(x, y)| self.at(x, y)).to_vec();
            self.painter
                .add(Shape::convex_polygon(points, BOLT, Stroke::NONE));
        }
    }
}

/// Draws the sky in the square at the middle of `rect`.
pub fn paint(painter: &Painter, theme: &Theme, rect: Rect, look: Look) {
    let side = rect.width().min(rect.height());
    let pen = Pen {
        painter,
        rect: Rect::from_center_size(rect.center(), vec2(side, side)),
    };
    let dark = theme.ink().r() > 128;
    let cloud = if dark {
        Color32::from_rgb(0x8d, 0x99, 0xab)
    } else {
        Color32::from_rgb(0xb4, 0xbf, 0xce)
    };
    let heavy = cloud.lerp_to_gamma(Color32::BLACK, 0.2);
    let body = |x: f32, y: f32, radius: f32| {
        if look.night {
            pen.moon(x, y, radius * 1.3);
        } else {
            pen.sun(x, y, radius);
        }
    };
    match look.sky {
        Sky::Clear => body(0.5, 0.5, 0.24),
        Sky::Fair => {
            body(0.44, 0.42, 0.22);
            pen.cloud(0.66, 0.68, 0.62, cloud);
        }
        Sky::PartlyCloudy => {
            body(0.36, 0.34, 0.18);
            pen.cloud(0.57, 0.6, 0.95, cloud);
        }
        Sky::Cloudy | Sky::Unknown => {
            pen.cloud(0.64, 0.4, 0.7, heavy);
            pen.cloud(0.44, 0.58, 1.0, cloud);
        }
        Sky::Fog => {
            pen.cloud(0.5, 0.38, 0.95, cloud);
            pen.line((0.2, 0.69), (0.74, 0.69), 0.065, heavy);
            pen.line((0.3, 0.84), (0.84, 0.84), 0.065, heavy);
        }
        Sky::LightRain => {
            pen.cloud(0.5, 0.42, 1.0, cloud);
            pen.drops(2);
        }
        Sky::Rain => {
            pen.cloud(0.5, 0.42, 1.0, cloud);
            pen.drops(3);
        }
        Sky::HeavyRain => {
            pen.cloud(0.5, 0.42, 1.0, heavy);
            pen.drops(4);
        }
        Sky::Sleet => {
            pen.cloud(0.5, 0.42, 1.0, cloud);
            pen.line((0.37, 0.73), (0.31, 0.9), 0.065, WATER);
            pen.flakes(&[(0.52, 0.82), (0.68, 0.76)]);
        }
        Sky::Snow => {
            pen.cloud(0.5, 0.42, 1.0, cloud);
            pen.flakes(&[(0.32, 0.77), (0.5, 0.89), (0.68, 0.77)]);
        }
        Sky::Thunder => {
            pen.cloud(0.5, 0.4, 1.0, heavy);
            pen.bolt();
        }
    }
}

/// An arrow that points where the wind goes, `from` degrees from north.
pub fn wind_arrow(painter: &Painter, centre: Pos2, radius: f32, from: f32, ink: Color32) {
    let (sin, cos) = from.to_radians().sin_cos();
    // Towards where it comes from, on a screen whose y grows downwards.
    let towards = vec2(sin, -cos);
    let tail = centre + towards * radius;
    let head = centre - towards * radius;
    painter.line_segment([tail, head], Stroke::new(2.0, ink));
    let back = towards * (radius * 0.7);
    let side = pos2(-towards.y, towards.x).to_vec2() * (radius * 0.5);
    painter.add(Shape::line(
        vec![head + back + side, head, head + back - side],
        Stroke::new(2.0, ink),
    ));
}
