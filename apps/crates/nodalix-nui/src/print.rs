//! A text as a PDF, ready for the print portal: the same pages the GTK apps print.

use std::path::PathBuf;

use nodalix_base::page_breaks;

/// Millimetres in points.
const MARGIN: f64 = 18.0 * 72.0 / 25.4;

/// The paper the person's locale uses, in points.
pub fn paper() -> (f64, f64) {
    let locale = ["LC_ALL", "LC_PAPER", "LANG"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty()))
        .unwrap_or_default();
    let letter = ["_US", "_CA", "_MX", "_PH", "_CL", "_CO", "_VE"]
        .iter()
        .any(|c| locale.contains(c));
    if letter {
        (612.0, 792.0)
    } else {
        (595.0, 842.0)
    }
}

/// Writes `markup` (Pango markup, one paragraph per line) to a PDF in the user's runtime folder.
pub fn text_to_pdf(markup: &str) -> Result<PathBuf, String> {
    let path = glib::user_runtime_dir().join(format!(
        "nodalix-print-{}-{}.pdf",
        std::process::id(),
        glib::monotonic_time()
    ));
    write(markup, &path).map_err(|e| e.to_string())?;
    Ok(path)
}

fn write(markup: &str, path: &std::path::Path) -> Result<usize, cairo::Error> {
    let (width, height) = paper();
    let surface = cairo::PdfSurface::new(width, height, path)?;
    let cairo = cairo::Context::new(&surface)?;
    let layout = pangocairo::functions::create_layout(&cairo);
    // A PDF's unit is the point: at 72 dpi a font's size is what it says.
    pangocairo::functions::context_set_resolution(&layout.context(), 72.0);
    layout.set_font_description(Some(&pango::FontDescription::from_string("Sans 11")));
    layout.set_width(((width - 2.0 * MARGIN) * f64::from(pango::SCALE)) as i32);
    layout.set_wrap(pango::WrapMode::WordChar);
    layout.set_markup(markup);

    let scale = f64::from(pango::SCALE);
    let mut lines = Vec::new();
    let mut heights = Vec::new();
    let mut at = layout.iter();
    loop {
        if let Some(line) = at.line_readonly() {
            let (top, bottom) = at.line_yrange();
            heights.push(f64::from(bottom - top) / scale);
            lines.push((
                line,
                f64::from(at.line_extents().1.x()) / scale,
                f64::from(top) / scale,
                f64::from(at.baseline()) / scale,
            ));
        }
        if !at.next_line() {
            break;
        }
    }
    let pages = page_breaks(&heights, height - 2.0 * MARGIN);
    for page in &pages {
        cairo.set_source_rgb(0.0, 0.0, 0.0);
        let from = lines.get(page.start).map_or(0.0, |l| l.2);
        for (line, left, _, baseline) in lines.get(page.clone()).unwrap_or_default() {
            cairo.move_to(MARGIN + left, MARGIN + baseline - from);
            pangocairo::functions::show_layout_line(&cairo, line);
        }
        cairo.show_page()?;
    }
    surface.finish();
    Ok(pages.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_text_takes_several_pages() {
        let path = std::env::temp_dir().join(format!("nodalix-nui-{}.pdf", std::process::id()));
        let pages = write(&"a <b>line</b> that is printed\n".repeat(200), &path).expect("a PDF");
        assert!(pages > 2);
        assert!(std::fs::metadata(&path).expect("the file").len() > 1000);
        let _ = std::fs::remove_file(path);
    }
}
