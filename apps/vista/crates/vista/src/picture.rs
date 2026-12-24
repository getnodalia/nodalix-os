//! A picture in the window: fit to it or zoomed, moved by dragging. It says where the picture is
//! drawn, so that the tools can work on it.

use nodalix_nui::ui::{self, pos2, vec2, Color32, Pos2, Rect, Response, Sense, Ui, Vec2};

/// Zoom limits, as a multiple of the picture's own size.
const MIN: f32 = 0.05;
const MAX: f32 = 32.0;

#[derive(Debug, Clone, Copy, Default)]
pub struct Zoom {
    /// `None` fits the window; otherwise the multiple of the picture's own size.
    pub level: Option<f32>,
    /// How far the middle of a zoomed picture is from the middle of the window.
    offset: Vec2,
    /// The scale drawn last, for zooming on from a fitted picture.
    drawn: f32,
}

/// Where the picture was drawn.
pub struct Placed {
    pub response: Response,
    /// The picture's rectangle on screen.
    pub rect: Rect,
    /// Points on screen to a picture pixel.
    pub scale: f32,
}

impl Placed {
    /// A point of the screen as a point of the picture.
    pub fn to_picture(&self, at: Pos2) -> (f64, f64) {
        let p = (at - self.rect.min) / self.scale;
        (f64::from(p.x), f64::from(p.y))
    }

    /// A point of the picture as a point of the screen.
    pub fn to_screen(&self, at: (f64, f64)) -> Pos2 {
        self.rect.min + vec2(at.0 as f32, at.1 as f32) * self.scale
    }
}

impl Zoom {
    pub fn fit(&mut self) {
        self.level = None;
        self.offset = Vec2::ZERO;
    }

    pub fn set(&mut self, level: f32) {
        self.level = Some(level.clamp(MIN, MAX));
    }

    pub fn by(&mut self, factor: f32) {
        let now = self.level.unwrap_or(self.drawn.max(MIN));
        self.set(now * factor);
    }

    /// Draws `texture` as a picture of `size` pixels in what is left of `ui`. With `pans` a drag
    /// moves a zoomed picture and a double click goes between fitting and the real size.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        texture: &ui::TextureHandle,
        size: (usize, usize),
        pans: bool,
    ) -> Placed {
        let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        let pixels = vec2(size.0.max(1) as f32, size.1.max(1) as f32);
        let fitting = (area.width() / pixels.x).min(area.height() / pixels.y);
        if response.hovered() {
            // Ctrl and the wheel, or a pinch; the wheel alone moves the picture.
            let pinched = ui.input(|i| i.zoom_delta());
            if (pinched - 1.0).abs() > 0.001 {
                self.by(pinched);
            } else if self.level.is_some() {
                self.offset += ui.input(|i| i.smooth_scroll_delta());
            }
        }
        if pans && response.double_clicked() {
            if self.level.is_some() {
                self.fit();
            } else {
                self.set(1.0);
            }
        }
        if pans && response.dragged() && self.level.is_some() {
            self.offset += response.drag_delta();
        }
        // Fitting fills the window, small pictures too.
        let scale = self.level.unwrap_or(fitting).max(f32::EPSILON);
        self.drawn = scale;
        let shown = pixels * scale;
        // A zoomed picture can be moved until its edge meets the window's.
        let room = ((shown - area.size()) / 2.0).max(Vec2::ZERO);
        self.offset = self.offset.clamp(-room, room);
        let rect = Rect::from_center_size(area.center() + self.offset, shown);
        ui.painter_at(area).image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
        Placed {
            response,
            rect,
            scale,
        }
    }
}

/// The pixels of a picture as a texture no larger than the graphics card takes.
pub fn texture(
    ctx: &ui::Context,
    name: &str,
    raster: &vista_core::raster::Raster,
) -> ui::TextureHandle {
    let most = ctx.input(|i| i.max_texture_side).max(256);
    let shown;
    let raster = if raster.width() > most || raster.height() > most {
        let factor = most as f64 / raster.width().max(raster.height()) as f64;
        shown = crate::pixels::resized(
            raster,
            ((raster.width() as f64 * factor) as i32).max(1),
            ((raster.height() as f64 * factor) as i32).max(1),
        );
        shown.as_ref().unwrap_or(raster)
    } else {
        raster
    };
    let image =
        ui::ColorImage::from_rgba_unmultiplied([raster.width(), raster.height()], raster.rgba());
    let options = ui::TextureOptions {
        mipmap_mode: Some(ui::TextureFilter::Linear),
        ..ui::TextureOptions::LINEAR
    };
    ctx.load_texture(name, image, options)
}
