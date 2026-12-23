//! A PDF as it is being worked on, with no window: its pages and their sizes, drawing one,
//! searching and selecting text, putting marks and notes on it, changing its pages, and saving.
//!
//! Positions given to and returned by these functions are in points from a page's top left
//! corner; poppler's annotations, which count from the bottom left, are turned here.

use std::fs;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};

use gio::prelude::FileExt;
use vista_core::pdfgeom::{join_lines, Rect};
use vista_core::pdfpages::{self, Op};

use crate::markup::{self, Markup};

/// A page taller than this many widths is not a page worth drawing (a corrupt or hostile file).
const MAX_ASPECT: f64 = 20.0;
/// Pixels drawn for one page, at most: 64 MiB of memory.
const MAX_PIXELS: i64 = 16 * 1024 * 1024;
/// Steps of page changes kept for undo, in bytes of PDF, as a whole.
const KEPT_BYTES: usize = 400 * 1024 * 1024;
/// The selection is asked of poppler at this many pixels to the point, so that the lines it
/// gives back are not rounded to whole points.
const REGION_SCALE: f64 = 4.0;

#[derive(Debug)]
pub enum Refused {
    /// The document needs a password.
    Locked,
    Broken,
}

/// The text selected on one page.
#[derive(Debug, Clone)]
pub struct Selection {
    pub page: i32,
    /// One rectangle per line.
    pub lines: Vec<Rect>,
    pub text: String,
}

/// What an undo changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Undone {
    Nothing,
    /// A mark was taken off a page.
    Page(i32),
    /// The pages are others.
    Pages,
}

/// How much of the text a selection takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grain {
    Letters,
    Word,
    Line,
}

/// A picture of a page: RGBA, opaque.
pub struct Bitmap {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

pub struct Document {
    pdf: poppler::Document,
    sizes: Vec<(f64, f64)>,
    /// What was added since the last save, newest last: the page and the annotation.
    log: Vec<(i32, poppler::Annot)>,
    /// The file as it was before each change of pages, newest last.
    snapshots: Vec<Vec<u8>>,
}

fn sizes(pdf: &poppler::Document) -> Vec<(f64, f64)> {
    (0..pdf.n_pages())
        .map(|i| pdf.page(i).map_or((0.0, 0.0), |p| p.size()))
        .collect()
}

fn from_bytes(bytes: Vec<u8>) -> Result<poppler::Document, String> {
    poppler::Document::from_bytes(&glib::Bytes::from_owned(bytes), None)
        .map_err(|e| e.message().to_string())
}

fn rectangle(r: &Rect) -> poppler::Rectangle {
    let mut out = poppler::Rectangle::new();
    out.set_x1(r.x1);
    out.set_y1(r.y1);
    out.set_x2(r.x2);
    out.set_y2(r.y2);
    out
}

impl Document {
    pub fn open(path: &Path) -> Result<Self, Refused> {
        let uri = gio::File::for_path(path).uri();
        match poppler::Document::from_file(&uri, None) {
            Ok(pdf) if pdf.n_pages() > 0 => Ok(Self::with(pdf)),
            Ok(_) => Err(Refused::Broken),
            Err(error) if error.matches(poppler::Error::Encrypted) => Err(Refused::Locked),
            Err(_) => Err(Refused::Broken),
        }
    }

    fn with(pdf: poppler::Document) -> Self {
        let sizes = sizes(&pdf);
        Self {
            pdf,
            sizes,
            log: Vec::new(),
            snapshots: Vec::new(),
        }
    }

    pub fn pages(&self) -> i32 {
        self.sizes.len() as i32
    }

    /// The size of page `index` (from 0) in points.
    pub fn size(&self, index: i32) -> (f64, f64) {
        usize::try_from(index)
            .ok()
            .and_then(|i| self.sizes.get(i).copied())
            .unwrap_or((0.0, 0.0))
    }

    /// The title and the author the file says it has.
    pub fn about(&self) -> (Option<String>, Option<String>) {
        let text =
            |v: Option<glib::GString>| v.map(|s| s.to_string()).filter(|s| !s.trim().is_empty());
        (text(self.pdf.title()), text(self.pdf.author()))
    }

    /// Page `index` drawn on white, `width` pixels wide.
    pub fn render(&self, index: i32, width: i32) -> Option<Bitmap> {
        let page = self.pdf.page(index)?;
        let (pw, ph) = page.size();
        let (w, h) = page_shape(pw, ph, width)?;
        let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h).ok()?;
        {
            let cr = cairo::Context::new(&surface).ok()?;
            cr.set_source_rgb(1.0, 1.0, 1.0);
            cr.paint().ok()?;
            cr.scale(f64::from(w) / pw, f64::from(h) / ph);
            page.render(&cr);
        }
        surface.flush();
        let stride = surface.stride() as usize;
        let data = surface.data().ok()?;
        let (w, h) = (w as usize, h as usize);
        let mut rgba = Vec::with_capacity(w * h * 4);
        for row in 0..h {
            for px in data
                .get(row * stride..row * stride + w * 4)?
                .chunks_exact(4)
            {
                // Cairo keeps a pixel as blue, green, red and alpha.
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        Some(Bitmap {
            width: w,
            height: h,
            rgba,
        })
    }

    /// Where `query` is on page `index`.
    pub fn find(&self, index: i32, query: &str) -> Vec<Rect> {
        let Some(page) = self.pdf.page(index) else {
            return Vec::new();
        };
        let height = page.size().1;
        page.find_text(query)
            .iter()
            .map(|r| Rect::from_corners((r.x1(), r.y1()), (r.x2(), r.y2())).flipped(height))
            .collect()
    }

    /// The text between two points of page `index`, or `None` when there is none.
    pub fn select(
        &self,
        index: i32,
        a: (f64, f64),
        b: (f64, f64),
        grain: Grain,
    ) -> Option<Selection> {
        let page = self.pdf.page(index)?;
        let style = match grain {
            Grain::Letters => poppler::SelectionStyle::Glyph,
            Grain::Word => poppler::SelectionStyle::Word,
            Grain::Line => poppler::SelectionStyle::Line,
        };
        let mut area = rectangle(&Rect::from_corners(a, b));
        let text = page
            .selected_text(style, &mut area)
            .map(|t| t.to_string())
            .unwrap_or_default();
        let region = page.selected_region(REGION_SCALE, style, &mut area)?;
        let rects: Vec<Rect> = (0..region.num_rectangles())
            .map(|i| {
                let r = region.rectangle(i);
                Rect {
                    x1: f64::from(r.x()) / REGION_SCALE,
                    y1: f64::from(r.y()) / REGION_SCALE,
                    x2: f64::from(r.x() + r.width()) / REGION_SCALE,
                    y2: f64::from(r.y() + r.height()) / REGION_SCALE,
                }
            })
            .collect();
        let lines = join_lines(&rects);
        (!text.trim().is_empty() && !lines.is_empty()).then_some(Selection {
            page: index,
            lines,
            text,
        })
    }

    /// The words of a note or comment under a point of page `index`.
    pub fn note_at(&self, index: i32, at: (f64, f64)) -> Option<String> {
        let page = self.pdf.page(index)?;
        let (_, height) = page.size();
        markup::existing(&page)
            .into_iter()
            .find(|e| e.area.contains(at.0, height - at.1))
            .map(|e| e.contents)
    }

    /// Marks the lines of a selection. `false` when poppler refused.
    pub fn mark(&mut self, selection: &Selection, kind: Markup) -> bool {
        let Some(page) = self.pdf.page(selection.page) else {
            return false;
        };
        let height = page.size().1;
        // The page's own coordinates run up from the bottom edge.
        let lines: Vec<Rect> = selection.lines.iter().map(|l| l.flipped(height)).collect();
        match markup::add_markup(&self.pdf, &page, kind, &lines) {
            Some(annot) => {
                self.log.push((selection.page, annot));
                true
            }
            None => false,
        }
    }

    /// Puts a note with `words` at a point of page `index`.
    pub fn note(&mut self, index: i32, at: (f64, f64), words: &str) -> bool {
        let Some(page) = self.pdf.page(index) else {
            return false;
        };
        let height = page.size().1;
        match markup::add_note(&self.pdf, &page, (at.0, height - at.1), words) {
            Some(annot) => {
                self.log.push((index, annot));
                true
            }
            None => false,
        }
    }

    pub fn is_modified(&self) -> bool {
        !self.log.is_empty() || !self.snapshots.is_empty()
    }

    /// The changes are written somewhere else, or thrown away: nothing is left to save here.
    pub fn forget_changes(&mut self) {
        self.log.clear();
        self.snapshots.clear();
    }

    /// Takes back the last mark or note, or else the last change of pages.
    pub fn undo(&mut self) -> Undone {
        if let Some((index, annot)) = self.log.pop() {
            if let Some(page) = self.pdf.page(index) {
                page.remove_annot(&annot);
            }
            return Undone::Page(index);
        }
        let Some(bytes) = self.snapshots.pop() else {
            return Undone::Nothing;
        };
        match from_bytes(bytes) {
            Ok(pdf) => {
                self.replace(pdf);
                Undone::Pages
            }
            Err(_) => Undone::Nothing,
        }
    }

    fn replace(&mut self, pdf: poppler::Document) {
        self.sizes = sizes(&pdf);
        self.pdf = pdf;
        self.log.clear();
    }

    /// The document as a file's bytes, with the marks put on it.
    fn bytes(&self) -> Result<Vec<u8>, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        let temp = std::env::temp_dir().join(format!(
            "vista-{}-{}.pdf",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::Relaxed)
        ));
        let result = self
            .pdf
            .save(&gio::File::for_path(&temp).uri())
            .map_err(|e| e.message().to_string())
            .and_then(|()| fs::read(&temp).map_err(|e| e.to_string()));
        let _ = fs::remove_file(&temp);
        result
    }

    /// Changes the pages. Nothing reaches the disk until it is saved.
    pub fn apply(&mut self, op: &Op) -> Result<(), String> {
        let before = self.bytes()?;
        let after = pdfpages::apply(&before, op)?;
        let pdf = from_bytes(after)?;
        self.snapshots.push(before);
        while self.snapshots.len() > 1
            && self.snapshots.iter().map(Vec::len).sum::<usize>() > KEPT_BYTES
        {
            self.snapshots.remove(0);
        }
        // The marks were written into the bytes, so they are part of the document now.
        self.replace(pdf);
        Ok(())
    }

    /// Writes the document, with what was added, to `path`.
    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        markup::save(&self.pdf, path)
    }

    /// Reads the document again from `path` after it was saved there, so that what is on screen
    /// is the file as it is now.
    pub fn reload(&mut self, path: &Path) -> bool {
        let Ok(document) = Self::open(path) else {
            return false;
        };
        *self = document;
        true
    }
}

/// The size of a page of `pw` by `ph` points drawn `width` pixels wide, or `None` when the page
/// is degenerate or would take too much memory.
pub fn page_shape(pw: f64, ph: f64, width: i32) -> Option<(i32, i32)> {
    if !(pw.is_finite() && ph.is_finite()) || pw < 1.0 || ph < 1.0 || width < 1 {
        return None;
    }
    let aspect = ph / pw;
    if !(1.0 / MAX_ASPECT..=MAX_ASPECT).contains(&aspect) {
        return None;
    }
    let height = (f64::from(width) * aspect).ceil();
    if height < 1.0 || i64::from(width) * height as i64 > MAX_PIXELS {
        return None;
    }
    Some((width, height as i32))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    /// `markup`'s one-page sample, written to a file of its own.
    pub(crate) fn sample(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("vista-doc-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("sample.pdf");
        fs::write(&file, crate::markup::tests::PDF).expect("the sample");
        file
    }

    #[test]
    fn a_letter_page() {
        assert_eq!(page_shape(612.0, 792.0, 820), Some((820, 1062)));
    }

    #[test]
    fn degenerate_and_huge_pages_are_refused() {
        assert_eq!(page_shape(0.0, 792.0, 820), None);
        assert_eq!(page_shape(f64::NAN, 792.0, 820), None);
        assert_eq!(page_shape(612.0, f64::INFINITY, 820), None);
        assert_eq!(page_shape(10.0, 5000.0, 820), None);
        assert_eq!(page_shape(5000.0, 10.0, 820), None);
        assert_eq!(page_shape(612.0, 792.0, 0), None);
        assert_eq!(page_shape(612.0, 792.0, 8000), None);
    }

    #[test]
    fn text_is_found_selected_and_marked_from_the_top() {
        let file = sample("marks");
        let mut document = Document::open(&file).expect("opened");
        assert_eq!(document.pages(), 1);
        assert_eq!(document.size(0), (612.0, 792.0));
        let hit = document.find(0, "Nodalix");
        assert_eq!(hit.len(), 1);
        // 700 points up from the bottom is about 90 from the top.
        assert!(hit[0].y1 < 100.0 && hit[0].y2 < 110.0, "{:?}", hit[0]);
        let selection = document
            .select(0, (60.0, 60.0), (400.0, 100.0), Grain::Letters)
            .expect("selected");
        assert_eq!(selection.text.trim(), "Hello Nodalix world");
        assert!(document
            .select(0, (60.0, 500.0), (60.0, 500.0), Grain::Letters)
            .is_none());

        assert!(!document.is_modified());
        assert!(document.mark(&selection, Markup::Highlight));
        assert!(document.note(0, (100.0, 300.0), "Check this"));
        assert!(document.is_modified());
        assert_eq!(
            document.note_at(0, (105.0, 305.0)).as_deref(),
            Some("Check this")
        );
        assert_eq!(document.undo(), Undone::Page(0));
        assert_eq!(document.note_at(0, (105.0, 305.0)), None);
        assert_eq!(document.undo(), Undone::Page(0));
        assert_eq!(document.undo(), Undone::Nothing);
        assert!(!document.is_modified());
    }

    #[test]
    fn pages_are_changed_undone_saved_and_read_again() {
        let file = sample("pages");
        let mut document = Document::open(&file).expect("opened");
        let other = fs::read(&file).expect("the file");
        document
            .apply(&Op::Insert { at: 1, other })
            .expect("inserted");
        assert_eq!(document.pages(), 2);
        assert!(document.is_modified());
        assert_eq!(document.undo(), Undone::Pages);
        assert_eq!(document.pages(), 1);

        document
            .apply(&Op::Rotate {
                page: 0,
                quarter_turns: 1,
            })
            .expect("turned");
        assert_eq!(document.size(0), (792.0, 612.0));
        document.save_to(&file).expect("saved");
        assert!(document.reload(&file));
        assert!(!document.is_modified());
        assert_eq!(document.size(0), (792.0, 612.0));
    }

    #[test]
    fn a_drawn_page_is_white_with_dark_letters() {
        let file = sample("render");
        let document = Document::open(&file).expect("opened");
        let bitmap = document.render(0, 306).expect("drawn");
        assert_eq!((bitmap.width, bitmap.height), (306, 396));
        assert_eq!(&bitmap.rgba[..4], &[255, 255, 255, 255]);
        assert!(bitmap.rgba.chunks_exact(4).any(|p| p[0] < 100));
    }

    #[test]
    fn what_is_not_a_pdf_is_refused() {
        let file = sample("broken").with_file_name("broken.pdf");
        fs::write(&file, b"not a PDF").expect("written");
        assert!(matches!(Document::open(&file), Err(Refused::Broken)));
    }
}
