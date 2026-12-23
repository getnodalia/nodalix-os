//! Printing: what Ctrl+P does in the Text Editor, Notes and Preview.

use std::cell::RefCell;
use std::ops::Range;
use std::rc::Rc;

use ndl::gtk::{self, pango, prelude::*};
use nodalia_gtk as ndl;

use crate::dialogs::{notice, Tr};

/// Asks how to print, and prints `markup` (Pango markup, one paragraph per line) on as many pages
/// as it takes. `mono` is for code and plain files.
pub fn print_text(window: &impl IsA<gtk::Window>, tr: Tr, job: &str, markup: String, mono: bool) {
    run_print(window, tr, &text_pages(job, markup, mono));
}

/// Shows the print dialog for an operation that knows how to draw its pages.
pub fn run_print(window: &impl IsA<gtk::Window>, tr: Tr, operation: &gtk::PrintOperation) {
    operation.set_embed_page_setup(true);
    let shown = operation.run(gtk::PrintOperationAction::PrintDialog, Some(window));
    if let Err(error) = shown {
        let window: &gtk::Window = window.as_ref();
        notice(window, tr, tr("Can't print"), error.message());
    }
}

/// A line of the layout: where it is drawn from, in points from the top of the whole text.
/// The lines, and which of them go on each page.
#[derive(Default)]
struct Paged {
    lines: Vec<Line>,
    pages: Vec<Range<usize>>,
}

struct Line {
    line: pango::LayoutLine,
    left: f64,
    top: f64,
    baseline: f64,
}

fn text_pages(job: &str, markup: String, mono: bool) -> gtk::PrintOperation {
    let operation = gtk::PrintOperation::new();
    operation.set_job_name(job);
    operation.set_unit(gtk::Unit::Points);
    // Text needs the margins of a letter, not the printer's bare minimum.
    let setup = gtk::PageSetup::new();
    let paper = gtk::PaperSize::new(None);
    setup.set_paper_size_and_default_margins(&paper);
    setup.set_top_margin(18.0, gtk::Unit::Mm);
    setup.set_bottom_margin(18.0, gtk::Unit::Mm);
    setup.set_left_margin(18.0, gtk::Unit::Mm);
    setup.set_right_margin(18.0, gtk::Unit::Mm);
    operation.set_default_page_setup(Some(&setup));
    let drawn: Rc<RefCell<Paged>> = Rc::default();
    operation.connect_begin_print({
        let drawn = drawn.clone();
        move |operation, context| {
            let layout = context.create_pango_layout();
            let font = if mono { "Monospace 10" } else { "Sans 11" };
            layout.set_font_description(Some(&pango::FontDescription::from_string(font)));
            layout.set_width((context.width() * f64::from(pango::SCALE)) as i32);
            layout.set_wrap(pango::WrapMode::WordChar);
            layout.set_markup(&markup);

            let scale = f64::from(pango::SCALE);
            let mut lines = Vec::new();
            let mut heights = Vec::new();
            let mut at = layout.iter();
            loop {
                if let Some(line) = at.line_readonly() {
                    let (top, bottom) = at.line_yrange();
                    heights.push(f64::from(bottom - top) / scale);
                    lines.push(Line {
                        line,
                        left: f64::from(at.line_extents().1.x()) / scale,
                        top: f64::from(top) / scale,
                        baseline: f64::from(at.baseline()) / scale,
                    });
                }
                if !at.next_line() {
                    break;
                }
            }
            let pages = page_breaks(&heights, context.height());
            operation.set_n_pages(i32::try_from(pages.len()).unwrap_or(i32::MAX));
            *drawn.borrow_mut() = Paged { lines, pages };
        }
    });
    operation.connect_draw_page(move |_, context, number| {
        let drawn = drawn.borrow();
        let Paged { lines, pages } = &*drawn;
        let Some(page) = usize::try_from(number).ok().and_then(|n| pages.get(n)) else {
            return;
        };
        let cairo = context.cairo_context();
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        let from = lines.get(page.start).map_or(0.0, |l| l.top);
        for line in lines.get(page.clone()).unwrap_or_default() {
            cairo.move_to(line.left, line.baseline - from);
            pangocairo::functions::show_layout_line(&cairo, &line.line);
        }
    });
    operation
}

/// Which lines go on each page, given how tall each is and how tall the page is. A line taller
/// than the page gets one of its own; no lines make one empty page.
pub fn page_breaks(heights: &[f64], page: f64) -> Vec<Range<usize>> {
    let mut pages = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (at, height) in heights.iter().enumerate() {
        if at > start && used + height > page {
            pages.push(start..at);
            (start, used) = (at, 0.0);
        }
        used += height;
    }
    pages.push(start..heights.len());
    pages
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_fill_a_page_before_the_next_starts() {
        assert_eq!(page_breaks(&[10.0; 5], 25.0), [0..2, 2..4, 4..5]);
        assert_eq!(page_breaks(&[10.0; 4], 40.0).len(), 1);
    }

    #[test]
    fn a_long_text_goes_to_a_file_of_several_pages() {
        // Without a display (CI) there is nothing to print with.
        if gtk::init().is_err() {
            return;
        }
        let file = std::env::temp_dir().join(format!("nodalix-print-{}.pdf", std::process::id()));
        let text = "a line that is printed\n".repeat(200);
        let operation = text_pages("test", text, true);
        operation.set_export_filename(&file);
        operation
            .run(gtk::PrintOperationAction::Export, gtk::Window::NONE)
            .expect("export");
        assert!(operation.n_pages_to_print() > 2);
        assert!(std::fs::metadata(&file).expect("the file").len() > 1000);
        let _ = std::fs::remove_file(file);
    }

    #[test]
    fn a_line_too_tall_has_its_own_page_and_nothing_is_one_page() {
        assert_eq!(page_breaks(&[10.0, 90.0, 10.0], 50.0), [0..1, 1..2, 2..3]);
        assert_eq!(page_breaks(&[], 50.0).len(), 1);
    }
}
