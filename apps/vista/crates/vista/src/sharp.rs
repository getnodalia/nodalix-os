//! Pictures drawn with the screen's own pixels: a page drawn twice as large for a screen at
//! double scale takes the room of its size, not twice that.

use ndl::gtk::{self, gdk, graphene, prelude::*};
use nodalia_gtk as ndl;

/// `texture`, drawn for a screen at `scale`, as a picture `1 / scale` of its size.
pub fn at_scale(texture: &gdk::Texture, scale: i32) -> gdk::Paintable {
    let scale = scale.max(1) as f32;
    let (w, h) = (
        texture.width() as f32 / scale,
        texture.height() as f32 / scale,
    );
    let snapshot = gtk::Snapshot::new();
    snapshot.append_texture(texture, &graphene::Rect::new(0.0, 0.0, w, h));
    snapshot
        .to_paintable(Some(&graphene::Size::new(w, h)))
        .unwrap_or_else(|| texture.clone().upcast())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_room_of_its_size_on_the_screen_not_of_its_pixels() {
        // Without a display (CI) there is nothing to draw with.
        if gtk::init().is_err() {
            return;
        }
        let pixels = ndl::gtk::glib::Bytes::from_owned(vec![0u8; 200 * 100 * 4]);
        let texture: gdk::Texture = gdk::MemoryTexture::new(
            200,
            100,
            gdk::MemoryFormat::B8g8r8a8Premultiplied,
            &pixels,
            200 * 4,
        )
        .upcast();
        let picture = at_scale(&texture, 2);
        assert_eq!(
            (picture.intrinsic_width(), picture.intrinsic_height()),
            (100, 50)
        );
        assert_eq!(at_scale(&texture, 1).intrinsic_width(), 200);
    }
}
