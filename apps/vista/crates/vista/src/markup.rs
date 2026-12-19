//! What is written into a PDF: highlights, underlines, strike-throughs and notes, and saving the
//! document. poppler-rs has no safe calls for text markup and notes, so those go through its
//! `ffi` re-export in two small `unsafe` blocks; everything else is safe.

use std::fs;
use std::path::{Path, PathBuf};

use ndl::gtk::{gio, glib, prelude::FileExt};
use nodalia_gtk as ndl;
use poppler::ffi;
use poppler::prelude::*;
use vista_core::pdfgeom::{quad_points, Rect};

use glib::translate::*;

/// The kinds of text markup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Markup {
    Highlight,
    Underline,
    Strikeout,
}

impl Markup {
    /// The colour, as the 16-bit channels poppler takes.
    fn color(self) -> (u16, u16, u16) {
        match self {
            Markup::Highlight => (0xffff, 0xe0e0, 0x4040),
            Markup::Underline => (0x2020, 0x6060, 0xe0e0),
            Markup::Strikeout => (0xe0e0, 0x3030, 0x3030),
        }
    }
}

fn color(rgb: (u16, u16, u16)) -> poppler::Color {
    let mut c = poppler::Color::new();
    c.set_red(rgb.0);
    c.set_green(rgb.1);
    c.set_blue(rgb.2);
    c
}

fn rectangle(r: &Rect) -> poppler::Rectangle {
    let mut out = poppler::Rectangle::new();
    out.set_x1(r.x1);
    out.set_y1(r.y1);
    out.set_x2(r.x2);
    out.set_y2(r.y2);
    out
}

/// Puts `kind` over `lines`, given in the page's own coordinates (the y axis runs up), and
/// returns the annotation so that it can be taken back.
pub fn add_markup(
    document: &poppler::Document,
    page: &poppler::Page,
    kind: Markup,
    lines: &[Rect],
) -> Option<poppler::Annot> {
    let bounds = lines.iter().copied().reduce(|a, b| a.union(&b))?;
    let mut area = rectangle(&bounds);
    let quads: Vec<ffi::PopplerQuadrilateral> = lines
        .iter()
        .map(|line| {
            let [p1, p2, p3, p4] = quad_points(line).map(|(x, y)| ffi::PopplerPoint { x, y });
            ffi::PopplerQuadrilateral { p1, p2, p3, p4 }
        })
        .collect();
    let count = u32::try_from(quads.len()).ok()?;
    let make = match kind {
        Markup::Highlight => ffi::poppler_annot_text_markup_new_highlight,
        Markup::Underline => ffi::poppler_annot_text_markup_new_underline,
        Markup::Strikeout => ffi::poppler_annot_text_markup_new_strikeout,
    };
    // SAFETY: `quads` holds `count` initialised quadrilaterals and outlives the call; the GArray
    // is built from copies of them and freed (with its data) right after poppler has made its
    // own copy. `document` and `area` are valid for the call. The annotation that comes back is
    // owned (transfer full) and is null only when poppler refused.
    let annot = unsafe {
        let array = glib::ffi::g_array_sized_new(
            glib::ffi::GFALSE,
            glib::ffi::GFALSE,
            std::mem::size_of::<ffi::PopplerQuadrilateral>() as u32,
            count,
        );
        glib::ffi::g_array_append_vals(array, quads.as_ptr().cast(), count);
        let raw = make(document.to_glib_none().0, area.to_glib_none_mut().0, array);
        glib::ffi::g_array_free(array, glib::ffi::GTRUE);
        if raw.is_null() {
            return None;
        }
        poppler::Annot::from_glib_full(raw)
    };
    annot.set_color(Some(&color(kind.color())));
    page.add_annot(&annot);
    Some(annot)
}

/// Puts a note with `text` at a point of the page (its own coordinates), and returns it.
pub fn add_note(
    document: &poppler::Document,
    page: &poppler::Page,
    at: (f64, f64),
    text: &str,
) -> Option<poppler::Annot> {
    const SIZE: f64 = 20.0;
    let mut area = rectangle(&Rect {
        x1: at.0,
        y1: at.1 - SIZE,
        x2: at.0 + SIZE,
        y2: at.1,
    });
    // SAFETY: `document` and `area` are valid for the call; the annotation is owned (transfer
    // full) and null only when poppler refused.
    let annot = unsafe {
        let raw = ffi::poppler_annot_text_new(document.to_glib_none().0, area.to_glib_none_mut().0);
        if raw.is_null() {
            return None;
        }
        poppler::Annot::from_glib_full(raw)
    };
    annot.set_contents(text);
    annot.set_color(Some(&color((0xffff, 0xd0d0, 0x2020))));
    page.add_annot(&annot);
    Some(annot)
}

/// An annotation the document already has, as the window needs to know it.
#[derive(Clone, Debug, PartialEq)]
pub struct Existing {
    /// Where it is, in the page's own coordinates.
    pub area: Rect,
    pub contents: String,
}

/// Every annotation of a page with where it is, in the page's own coordinates.
fn annotations(page: &poppler::Page) -> Vec<(Rect, poppler::Annot)> {
    page.annot_mapping()
        .iter()
        .map(|mapping| {
            let raw: *const ffi::PopplerAnnotMapping = mapping.to_glib_none().0;
            // SAFETY: `mapping` is alive for the whole closure, and a mapping's `area` and
            // `annot` are always set by poppler.
            let (area, annot) = unsafe {
                let area = (*raw).area;
                (area, poppler::Annot::from_glib_none((*raw).annot))
            };
            let rect = Rect {
                x1: area.x1.min(area.x2),
                y1: area.y1.min(area.y2),
                x2: area.x1.max(area.x2),
                y2: area.y1.max(area.y2),
            };
            (rect, annot)
        })
        .collect()
}

/// The annotations of a page that carry text (notes and the comments on markup).
pub fn existing(page: &poppler::Page) -> Vec<Existing> {
    annotations(page)
        .into_iter()
        .filter_map(|(area, annot)| {
            let contents = annot.contents()?.to_string();
            (!contents.trim().is_empty()).then_some(Existing { area, contents })
        })
        .collect()
}

/// Where a file is written before it replaces `dest`: next to it, so that the rename stays on
/// one file system and is atomic.
pub fn temp_for(dest: &Path) -> PathBuf {
    let name = dest.file_name().map_or_else(
        || "document".to_string(),
        |n| n.to_string_lossy().into_owned(),
    );
    dest.with_file_name(format!(".{name}.vista-{}.tmp", std::process::id()))
}

/// Writes the document, with its changes, to `dest`. The file is written beside it and renamed
/// into place, so a failure half way leaves the old one as it was, and the mode of the old one
/// is kept. Poppler reads the original lazily, which is why it is never written over directly.
pub fn save(document: &poppler::Document, dest: &Path) -> Result<(), String> {
    let temp = temp_for(dest);
    let result = write(document, dest, &temp);
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

fn write(document: &poppler::Document, dest: &Path, temp: &Path) -> Result<(), String> {
    let uri = gio::File::for_path(temp).uri();
    document.save(&uri).map_err(|e| e.message().to_string())?;
    if let Ok(meta) = fs::metadata(dest) {
        fs::set_permissions(temp, meta.permissions()).map_err(|e| e.to_string())?;
    }
    fs::rename(temp, dest).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One page, 612 by 792 points, with "Hello Nodalix world" in 24 point Helvetica whose
    /// baseline is 700 points up from the bottom of the page. No cross-reference table: poppler
    /// rebuilds it.
    pub(crate) const PDF: &str = "%PDF-1.4\n\
1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n\
2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n\
3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>endobj\n\
4 0 obj<</Length 52>>stream\n\
BT /F1 24 Tf 72 700 Td (Hello Nodalix world) Tj ET\n\
endstream endobj\n\
5 0 obj<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>endobj\n\
trailer<</Root 1 0 R/Size 6>>\n\
%%EOF\n";

    pub(crate) fn document() -> poppler::Document {
        poppler::Document::from_data(PDF.as_bytes(), None).expect("the sample opens")
    }

    #[test]
    fn find_text_gives_page_coordinates_with_the_y_axis_up() {
        let doc = document();
        let page = doc.page(0).expect("a page");
        let hits = page.find_text("Nodalix");
        assert_eq!(hits.len(), 1);
        let hit = &hits[0];
        // The text sits at 700 points from the bottom: its box is near there, not near 792-700.
        assert!(hit.y1() > 600.0 && hit.y2() < 792.0, "{hit:?}");
        assert!(hit.x1() >= 72.0 && hit.x2() > hit.x1());
    }

    #[test]
    fn a_selection_uses_the_y_axis_down() {
        let doc = document();
        let page = doc.page(0).expect("a page");
        // The same text seen from the top: 792 - 700 = 92 points down.
        let mut area = rectangle(&Rect {
            x1: 60.0,
            y1: 60.0,
            x2: 400.0,
            y2: 100.0,
        });
        let text = page
            .selected_text(poppler::SelectionStyle::Glyph, &mut area)
            .expect("text");
        assert_eq!(text.trim(), "Hello Nodalix world");
    }

    #[test]
    fn a_highlight_is_kept_by_saving_and_reloading() {
        let doc = document();
        let page = doc.page(0).expect("a page");
        let hit = page.find_text("Nodalix")[0];
        let line = Rect {
            x1: hit.x1(),
            y1: hit.y1(),
            x2: hit.x2(),
            y2: hit.y2(),
        };
        let annot = add_markup(&doc, &page, Markup::Highlight, &[line]);
        assert!(annot.is_some());

        let dir = std::env::temp_dir().join(format!("vista-markup-{}", std::process::id()));
        fs::create_dir_all(&dir).expect("a folder");
        let file = dir.join("sample.pdf");
        fs::write(&file, PDF).expect("the original");
        save(&doc, &file).expect("saved");
        assert!(!temp_for(&file).exists(), "the temporary file is gone");

        let uri = gio::File::for_path(&file).uri();
        let again = poppler::Document::from_file(&uri, None).expect("reopened");
        let kinds: Vec<_> = annotations(&again.page(0).expect("a page"))
            .iter()
            .map(|(_, a)| a.annot_type())
            .collect();
        assert_eq!(kinds, vec![poppler::AnnotType::Highlight]);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_note_keeps_its_words_and_can_be_read_back() {
        let doc = document();
        let page = doc.page(0).expect("a page");
        assert!(add_note(&doc, &page, (100.0, 500.0), "Check this figure").is_some());
        let notes = existing(&page);
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].contents, "Check this figure");
        assert!(notes[0].area.contains(105.0, 490.0), "{:?}", notes[0].area);
    }

    #[test]
    fn taking_a_note_back_removes_it() {
        let doc = document();
        let page = doc.page(0).expect("a page");
        let annot = add_note(&doc, &page, (100.0, 500.0), "x").expect("a note");
        page.remove_annot(&annot);
        assert!(existing(&doc.page(0).expect("a page")).is_empty());
    }

    #[test]
    fn a_failed_save_leaves_the_old_file_and_no_leftovers() {
        let doc = document();
        let dir = std::env::temp_dir().join(format!("vista-nosave-{}", std::process::id()));
        // The folder does not exist, so nothing can be written.
        let file = dir.join("sample.pdf");
        assert!(save(&doc, &file).is_err());
        assert!(!temp_for(&file).exists());
    }

    #[test]
    fn the_temporary_file_is_beside_the_destination() {
        let t = temp_for(Path::new("/a/b/report.pdf"));
        assert_eq!(t.parent(), Some(Path::new("/a/b")));
        assert!(t
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(".report.pdf.")));
    }
}
