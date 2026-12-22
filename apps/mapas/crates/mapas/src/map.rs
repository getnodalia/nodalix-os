//! The map itself: libshumate with OpenStreetMap's tiles, a layer of pins and a line for routes.

use libshumate::prelude::*;
use libshumate::{Coordinate, Marker, MarkerLayer, PathLayer, RasterRenderer, SimpleMap};
use ndl::gtk::{self, gdk};
use nodalia_gtk as ndl;
use nodalix_online::{services, user_agent};

pub struct Map {
    pub widget: SimpleMap,
    pins: MarkerLayer,
    line: PathLayer,
    /// Whether there are tiles to draw.
    pub on: bool,
}

/// What a pin marks.
#[derive(Clone, Copy)]
pub enum Pin {
    /// A chosen place or a route's end.
    Place,
    /// Where the computer is, or where a route starts.
    Spot,
}

impl Map {
    pub fn new() -> Self {
        // OpenStreetMap asks each app to say which it is.
        libshumate::functions::set_user_agent(Some(&user_agent("Maps")));
        let widget = SimpleMap::new();
        let tiles = services::address(services::TILES);
        let on = tiles.is_some();
        if let Some(url) = tiles {
            let source = RasterRenderer::new_full_from_url(
                "osm",
                "OpenStreetMap",
                "© OpenStreetMap contributors",
                "https://www.openstreetmap.org/copyright",
                0,
                19,
                256,
                libshumate::MapProjection::Mercator,
                &url,
            );
            widget.set_map_source(Some(&source));
        }
        let viewport = widget.viewport().expect("a simple map has a viewport");
        let line = PathLayer::new(&viewport);
        // The outline is drawn inside the width: 5 pixels of route between two of white.
        line.set_stroke_width(9.0);
        line.set_outline_width(2.0);
        line.set_outline_color(Some(&gdk::RGBA::WHITE));
        line.set_stroke_color(Some(&gdk::RGBA::new(0.05, 0.45, 0.55, 1.0)));
        let pins = MarkerLayer::new(&viewport);
        widget.add_overlay_layer(&line);
        widget.add_overlay_layer(&pins);
        widget.set_hexpand(true);
        widget.set_vexpand(true);
        Self {
            widget,
            pins,
            line,
            on,
        }
    }

    pub fn centre(&self) -> Option<(f64, f64, f64)> {
        let viewport = self.widget.viewport()?;
        Some((
            viewport.latitude(),
            viewport.longitude(),
            viewport.zoom_level(),
        ))
    }

    /// Jumps there, without the journey.
    pub fn place(&self, latitude: f64, longitude: f64, zoom: f64) {
        if let Some(viewport) = self.widget.viewport() {
            viewport.set_zoom_level(zoom);
            viewport.set_location(latitude, longitude);
        }
    }

    pub fn go(&self, latitude: f64, longitude: f64, zoom: f64) {
        if let Some(map) = self.widget.map() {
            map.go_to_full(latitude, longitude, zoom);
        }
    }

    pub fn zoom(&self, by: f64) {
        if let Some((latitude, longitude, zoom)) = self.centre() {
            self.go(latitude, longitude, (zoom + by).clamp(2.0, 19.0));
        }
    }

    /// The point under `(x, y)` of the widget.
    pub fn point_at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let viewport = self.widget.viewport()?;
        Some(viewport.widget_coords_to_location(&self.widget, x, y))
    }

    pub fn show_pins(&self, pins: &[(Pin, f64, f64)]) {
        self.pins.remove_all();
        for (pin, latitude, longitude) in pins {
            let marker = Marker::new();
            match pin {
                Pin::Place => {
                    let image = gtk::Image::from_icon_name("mark-location-symbolic");
                    image.set_pixel_size(32);
                    image.add_css_class("maps-pin");
                    // The marker is centred on its point; the pin's tip is what points.
                    image.set_margin_bottom(32);
                    marker.set_child(Some(&image));
                }
                Pin::Spot => {
                    let dot = gtk::Box::new(gtk::Orientation::Horizontal, 0);
                    dot.add_css_class("maps-dot");
                    marker.set_child(Some(&dot));
                }
            }
            marker.set_location(*latitude, *longitude);
            self.pins.add_marker(&marker);
        }
    }

    pub fn show_line(&self, points: &[(f64, f64)]) {
        self.line.remove_all();
        for (latitude, longitude) in points {
            self.line
                .add_node(&Coordinate::new_full(*latitude, *longitude));
        }
    }
}
