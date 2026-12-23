//! Printing what is on screen: a PDF's pages as they are shown, or a picture on one page.

use ndl::gtk::{self, cairo, gdk, prelude::*};
use nodalia_gtk as ndl;
use vista_core::print::fit;

use crate::i18n::tr;

/// Prints every page of `document`, each as large as the paper allows, with its marks.
pub fn pdf(window: &impl IsA<gtk::Window>, job: &str, document: poppler::Document) {
    nodalix_ui::run_print(window, tr, &pdf_pages(job, document));
}

/// Prints a picture, on its side if it is wider than tall.
pub fn picture(window: &impl IsA<gtk::Window>, job: &str, texture: &gdk::Texture) {
    match surface_of(texture) {
        Some(surface) => nodalix_ui::run_print(window, tr, &picture_page(job, surface)),
        None => {
            let window: &gtk::Window = window.as_ref();
            nodalix_ui::notice(window, tr, tr("Can't print"), tr("Can't show this file"));
        }
    }
}

fn operation(job: &str) -> gtk::PrintOperation {
    let operation = gtk::PrintOperation::new();
    operation.set_job_name(job);
    operation.set_unit(gtk::Unit::Points);
    operation
}

fn pdf_pages(job: &str, document: poppler::Document) -> gtk::PrintOperation {
    let operation = operation(job);
    operation.set_n_pages(document.n_pages().max(1));
    operation.connect_draw_page(move |_, context, number| {
        let Some(page) = document.page(number) else {
            return;
        };
        let paper = (context.width(), context.height());
        let (scale, x, y) = fit(page.size(), paper, true);
        let cairo = context.cairo_context();
        cairo.translate(x, y);
        cairo.scale(scale, scale);
        page.render(&cairo);
    });
    operation
}

fn picture_page(job: &str, surface: cairo::ImageSurface) -> gtk::PrintOperation {
    let operation = operation(job);
    operation.set_n_pages(1);
    let size = (f64::from(surface.width()), f64::from(surface.height()));
    if size.0 > size.1 {
        let setup = gtk::PageSetup::new();
        setup.set_orientation(gtk::PageOrientation::Landscape);
        operation.set_default_page_setup(Some(&setup));
    }
    operation.connect_draw_page(move |_, context, _| {
        let (scale, x, y) = fit(size, (context.width(), context.height()), false);
        let cairo = context.cairo_context();
        cairo.translate(x, y);
        cairo.scale(scale, scale);
        if cairo.set_source_surface(&surface, 0.0, 0.0).is_ok() {
            // A failure here is reported by the print operation itself.
            let _ = cairo.paint();
        }
    });
    operation
}

/// The pixels of a picture as Cairo draws them.
fn surface_of(texture: &gdk::Texture) -> Option<cairo::ImageSurface> {
    let mut surface =
        cairo::ImageSurface::create(cairo::Format::ARgb32, texture.width(), texture.height())
            .ok()?;
    let stride = usize::try_from(surface.stride()).ok()?;
    texture.download(&mut surface.data().ok()?, stride);
    surface.mark_dirty();
    Some(surface)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_and_a_document_print_to_a_file() {
        // Without a display (CI) there is nothing to print with.
        if gtk::init().is_err() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("vista-print-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let export = |operation: &gtk::PrintOperation, name: &str| {
            let file = dir.join(name);
            operation.set_export_filename(&file);
            operation
                .run(gtk::PrintOperationAction::Export, gtk::Window::NONE)
                .expect("export");
            file
        };
        let mut drawn = cairo::ImageSurface::create(cairo::Format::ARgb32, 40, 20).unwrap();
        drawn.data().unwrap().fill(255);
        let first = export(&picture_page("picture", drawn), "picture.pdf");

        // What was printed is a PDF that opens: print it again, as a document.
        let uri = format!("file://{}", first.display());
        let document = poppler::Document::from_file(&uri, None).expect("a PDF");
        assert_eq!(document.n_pages(), 1);
        let (width, height) = document.page(0).expect("a page").size();
        assert!(width > height, "a wide picture goes on its side");
        let second = export(&pdf_pages("document", document), "document.pdf");
        assert!(std::fs::metadata(second).expect("the file").len() > 500);
        let _ = std::fs::remove_dir_all(dir);
    }
}
