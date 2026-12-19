//! Pictures as plain pixels, and what is done to them without drawing anything: turning,
//! flipping, cutting out a piece and adjusting the light and colour. The window draws on them and
//! saves them; this part only does arithmetic, so it can be tested.

/// The most pixels a picture may have: a 200 megapixel panorama is 800 MB of RGBA, so more than
/// that is refused rather than risked.
pub const MAX_PIXELS: usize = 200 * 1024 * 1024;

/// A picture: `width` by `height` pixels of red, green, blue and alpha, one byte each, not
/// multiplied by the alpha, rows from the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Raster {
    width: usize,
    height: usize,
    rgba: Vec<u8>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    Right,
    Left,
    Half,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flip {
    Horizontal,
    Vertical,
}

/// How to change the light and colour. Each runs from -1 to 1; 0 changes nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Adjust {
    pub brightness: f64,
    pub contrast: f64,
    /// -1 is grey, 1 is twice as vivid.
    pub saturation: f64,
}

impl Adjust {
    pub fn is_neutral(&self) -> bool {
        self.brightness == 0.0 && self.contrast == 0.0 && self.saturation == 0.0
    }
}

impl Raster {
    /// A picture from its pixels, or `None` if there are none, too many, or the wrong number.
    pub fn new(width: usize, height: usize, rgba: Vec<u8>) -> Option<Self> {
        let pixels = width.checked_mul(height)?;
        if pixels == 0 || pixels > MAX_PIXELS || rgba.len() != pixels.checked_mul(4)? {
            return None;
        }
        Some(Self {
            width,
            height,
            rgba,
        })
    }

    pub fn width(&self) -> usize {
        self.width
    }

    pub fn height(&self) -> usize {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        &self.rgba
    }

    pub fn into_rgba(self) -> Vec<u8> {
        self.rgba
    }

    /// Bytes the pixels take.
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }

    fn pixel(&self, x: usize, y: usize) -> &[u8] {
        let at = (y * self.width + x) * 4;
        &self.rgba[at..at + 4]
    }

    pub fn turned(&self, turn: Turn) -> Self {
        let (w, h) = (self.width, self.height);
        let (nw, nh) = match turn {
            Turn::Half => (w, h),
            _ => (h, w),
        };
        let mut out = Vec::with_capacity(self.rgba.len());
        for y in 0..nh {
            for x in 0..nw {
                // Where in the old picture the new pixel (x, y) came from.
                let (sx, sy) = match turn {
                    Turn::Right => (y, h - 1 - x),
                    Turn::Left => (w - 1 - y, x),
                    Turn::Half => (w - 1 - x, h - 1 - y),
                };
                out.extend_from_slice(self.pixel(sx, sy));
            }
        }
        Self {
            width: nw,
            height: nh,
            rgba: out,
        }
    }

    pub fn flipped(&self, flip: Flip) -> Self {
        let (w, h) = (self.width, self.height);
        let mut out = Vec::with_capacity(self.rgba.len());
        for y in 0..h {
            for x in 0..w {
                let (sx, sy) = match flip {
                    Flip::Horizontal => (w - 1 - x, y),
                    Flip::Vertical => (x, h - 1 - y),
                };
                out.extend_from_slice(self.pixel(sx, sy));
            }
        }
        Self {
            width: w,
            height: h,
            rgba: out,
        }
    }

    /// The piece at `x`, `y` that is `width` by `height`; `None` when it is empty or sticks out.
    pub fn cropped(&self, x: usize, y: usize, width: usize, height: usize) -> Option<Self> {
        if width == 0
            || height == 0
            || x.checked_add(width)? > self.width
            || y.checked_add(height)? > self.height
        {
            return None;
        }
        let mut out = Vec::with_capacity(width * height * 4);
        for row in y..y + height {
            let from = (row * self.width + x) * 4;
            out.extend_from_slice(&self.rgba[from..from + width * 4]);
        }
        Some(Self {
            width,
            height,
            rgba: out,
        })
    }

    pub fn adjusted(&self, by: &Adjust) -> Self {
        if by.is_neutral() {
            return self.clone();
        }
        let b = by.brightness.clamp(-1.0, 1.0);
        let c = by.contrast.clamp(-1.0, 1.0) + 1.0;
        let s = by.saturation.clamp(-1.0, 1.0) + 1.0;
        let mut out = self.rgba.clone();
        for px in out.chunks_exact_mut(4) {
            let (r, g, bl) = (
                f64::from(px[0]) / 255.0,
                f64::from(px[1]) / 255.0,
                f64::from(px[2]) / 255.0,
            );
            let grey = 0.299 * r + 0.587 * g + 0.114 * bl;
            for (value, channel) in [r, g, bl].into_iter().zip(px.iter_mut()) {
                let v = grey + (value - grey) * s;
                let v = (v - 0.5) * c + 0.5 + b;
                *channel = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        }
        Self {
            width: self.width,
            height: self.height,
            rgba: out,
        }
    }
}

/// The corners of a crop drawn from `a` to `b` (in pixels, any order, possibly outside), cut to
/// the picture: `x`, `y`, `width`, `height`. `None` when nothing of it is inside, or it is
/// smaller than `min` pixels either way.
pub fn crop_area(
    a: (f64, f64),
    b: (f64, f64),
    size: (usize, usize),
    min: usize,
) -> Option<(usize, usize, usize, usize)> {
    let (w, h) = (size.0 as f64, size.1 as f64);
    let clamp = |v: f64, max: f64| if v.is_nan() { 0.0 } else { v.clamp(0.0, max) };
    let (x1, x2) = (clamp(a.0.min(b.0), w), clamp(a.0.max(b.0), w));
    let (y1, y2) = (clamp(a.1.min(b.1), h), clamp(a.1.max(b.1), h));
    let (x, y) = (x1.round() as usize, y1.round() as usize);
    let (cw, ch) = (
        (x2.round() as usize).saturating_sub(x),
        (y2.round() as usize).saturating_sub(y),
    );
    (cw >= min && ch >= min).then_some((x, y, cw, ch))
}

/// The two barbs of an arrow that ends at `to`, coming from `from`: the points the barbs end at.
/// `size` is how long they are. A zero-length arrow has none.
pub fn arrow_barbs(from: (f64, f64), to: (f64, f64), size: f64) -> Option<[(f64, f64); 2]> {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let length = dx.hypot(dy);
    if length < 1.0 || !length.is_finite() {
        return None;
    }
    // The angle the line points at, and the two a barb leans away from it (about 28 degrees).
    let back = dy.atan2(dx) + std::f64::consts::PI;
    let spread = 0.5;
    let barb = |angle: f64| (to.0 + size * angle.cos(), to.1 + size * angle.sin());
    Some([barb(back + spread), barb(back - spread)])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A 3 by 2 picture whose pixels are numbered 0..6 in the red channel.
    fn numbered() -> Raster {
        let mut rgba = Vec::new();
        for n in 0..6u8 {
            rgba.extend_from_slice(&[n, 0, 0, 255]);
        }
        Raster::new(3, 2, rgba).expect("a picture")
    }

    fn reds(r: &Raster) -> Vec<u8> {
        r.rgba().chunks(4).map(|p| p[0]).collect()
    }

    #[test]
    fn a_picture_needs_the_right_number_of_pixels() {
        assert!(Raster::new(2, 2, vec![0; 16]).is_some());
        assert!(Raster::new(2, 2, vec![0; 15]).is_none());
        assert!(Raster::new(0, 2, vec![]).is_none());
        assert!(Raster::new(usize::MAX, 2, vec![]).is_none());
        assert!(Raster::new(MAX_PIXELS + 1, 1, vec![]).is_none());
    }

    #[test]
    fn turning_right_puts_the_left_column_on_top() {
        // 0 1 2      3 0
        // 3 4 5  ->  4 1
        //            5 2
        let t = numbered().turned(Turn::Right);
        assert_eq!((t.width(), t.height()), (2, 3));
        assert_eq!(reds(&t), vec![3, 0, 4, 1, 5, 2]);
    }

    #[test]
    fn turning_left_puts_the_right_column_on_top() {
        let t = numbered().turned(Turn::Left);
        assert_eq!((t.width(), t.height()), (2, 3));
        assert_eq!(reds(&t), vec![2, 5, 1, 4, 0, 3]);
    }

    #[test]
    fn four_turns_and_two_halves_come_back() {
        let a = numbered();
        let mut r = a.clone();
        for _ in 0..4 {
            r = r.turned(Turn::Right);
        }
        assert_eq!(r, a);
        assert_eq!(a.turned(Turn::Half).turned(Turn::Half), a);
        assert_eq!(a.turned(Turn::Right).turned(Turn::Left), a);
        assert_eq!(reds(&a.turned(Turn::Half)), vec![5, 4, 3, 2, 1, 0]);
    }

    #[test]
    fn flipping() {
        let a = numbered();
        assert_eq!(reds(&a.flipped(Flip::Horizontal)), vec![2, 1, 0, 5, 4, 3]);
        assert_eq!(reds(&a.flipped(Flip::Vertical)), vec![3, 4, 5, 0, 1, 2]);
        assert_eq!(a.flipped(Flip::Horizontal).flipped(Flip::Horizontal), a);
    }

    #[test]
    fn cropping_takes_the_piece() {
        let c = numbered().cropped(1, 0, 2, 2).expect("a piece");
        assert_eq!((c.width(), c.height()), (2, 2));
        assert_eq!(reds(&c), vec![1, 2, 4, 5]);
    }

    #[test]
    fn a_crop_that_sticks_out_or_is_empty_is_refused() {
        let a = numbered();
        assert!(a.cropped(2, 0, 2, 1).is_none());
        assert!(a.cropped(0, 1, 1, 2).is_none());
        assert!(a.cropped(0, 0, 0, 1).is_none());
        assert!(a.cropped(usize::MAX, 0, 2, 1).is_none());
    }

    #[test]
    fn nothing_adjusted_changes_nothing() {
        let a = numbered();
        assert_eq!(a.adjusted(&Adjust::default()), a);
    }

    #[test]
    fn full_brightness_is_white_and_least_is_black() {
        let a = Raster::new(1, 1, vec![100, 150, 200, 77]).expect("a picture");
        let up = a.adjusted(&Adjust {
            brightness: 1.0,
            ..Adjust::default()
        });
        assert_eq!(up.rgba(), &[255, 255, 255, 77]);
        let down = a.adjusted(&Adjust {
            brightness: -1.0,
            ..Adjust::default()
        });
        assert_eq!(down.rgba(), &[0, 0, 0, 77]);
    }

    #[test]
    fn no_saturation_is_grey_and_alpha_is_kept() {
        let a = Raster::new(1, 1, vec![255, 0, 0, 128]).expect("a picture");
        let grey = a.adjusted(&Adjust {
            saturation: -1.0,
            ..Adjust::default()
        });
        let p = grey.rgba();
        assert_eq!(p[0], p[1]);
        assert_eq!(p[1], p[2]);
        assert_eq!(p[3], 128);
        assert!(p[0] > 40 && p[0] < 100);
    }

    #[test]
    fn contrast_pushes_away_from_the_middle() {
        let a = Raster::new(2, 1, vec![100, 100, 100, 255, 160, 160, 160, 255]).expect("a picture");
        let c = a.adjusted(&Adjust {
            contrast: 0.5,
            ..Adjust::default()
        });
        assert!(c.rgba()[0] < 100);
        assert!(c.rgba()[4] > 160);
    }

    #[test]
    fn a_crop_is_cut_to_the_picture_whichever_way_it_was_drawn() {
        let size = (100, 50);
        assert_eq!(
            crop_area((10.0, 10.0), (60.0, 40.0), size, 4),
            Some((10, 10, 50, 30))
        );
        assert_eq!(
            crop_area((60.0, 40.0), (10.0, 10.0), size, 4),
            Some((10, 10, 50, 30))
        );
        assert_eq!(
            crop_area((-20.0, -5.0), (500.0, 500.0), size, 4),
            Some((0, 0, 100, 50))
        );
    }

    #[test]
    fn a_tiny_or_outside_crop_is_nothing() {
        let size = (100, 50);
        assert_eq!(crop_area((10.0, 10.0), (12.0, 40.0), size, 4), None);
        assert_eq!(crop_area((200.0, 10.0), (300.0, 40.0), size, 4), None);
        // A corner that is not a number gives a crop with no width: nothing.
        assert_eq!(crop_area((f64::NAN, 0.0), (50.0, 40.0), size, 4), None);
    }

    #[test]
    fn an_arrow_has_two_barbs_behind_its_tip() {
        let [a, b] = arrow_barbs((0.0, 0.0), (100.0, 0.0), 10.0).expect("barbs");
        // The line points right, so both barbs are to the left of the tip, one each side.
        assert!(a.0 < 100.0 && b.0 < 100.0);
        assert!(a.1 * b.1 < 0.0);
        assert!((a.0 - b.0).abs() < 1e-9);
        assert!(arrow_barbs((5.0, 5.0), (5.0, 5.0), 10.0).is_none());
    }
}
