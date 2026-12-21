//! The editor: a text view that draws Markdown as it is written, ticks boxes on a click and
//! carries lists on.

use ndl::gtk::{self, gdk, glib, pango, prelude::*};
use nodalia_gtk as ndl;

use notas_core::markdown::{self, Enter, Style};

/// Above this many characters the styling is left off: typing matters more.
const STYLE_LIMIT: i32 = 200_000;

const TAGS: &[(&str, Style)] = &[
    ("h1", Style::Heading(1)),
    ("h2", Style::Heading(2)),
    ("h3", Style::Heading(3)),
    ("bold", Style::Bold),
    ("italic", Style::Italic),
    ("code", Style::Code),
    ("quote", Style::Quote),
    ("done", Style::Done),
    // Last, so that it wins over the styles around the signs.
    ("mark", Style::Mark),
];

pub fn new() -> gtk::TextView {
    let view = gtk::TextView::new();
    view.add_css_class("notes-text");
    view.set_wrap_mode(gtk::WrapMode::WordChar);
    view.set_accepts_tab(true);
    view.set_left_margin(28);
    view.set_right_margin(28);
    view.set_top_margin(18);
    view.set_bottom_margin(48);
    view.set_pixels_below_lines(3);
    let buffer = view.buffer();
    let table = buffer.tag_table();
    for (name, style) in TAGS {
        let tag = gtk::TextTag::new(Some(name));
        match style {
            Style::Heading(level) => {
                tag.set_weight(700);
                tag.set_scale(match level {
                    1 => 1.6,
                    2 => 1.35,
                    _ => 1.15,
                });
            }
            Style::Bold => tag.set_weight(700),
            Style::Italic => tag.set_style(pango::Style::Italic),
            Style::Code => tag.set_family(Some("monospace")),
            Style::Quote => {
                tag.set_style(pango::Style::Italic);
                tag.set_left_margin(44);
            }
            Style::Done => tag.set_strikethrough(true),
            Style::Mark => {}
        }
        table.add(&tag);
    }
    buffer.connect_changed(restyle);
    keys(&view);
    clicks(&view);
    view
}

/// The faint colour of the signs, taken from the text's own so that it follows light and dark.
pub fn recolor(view: &gtk::TextView) {
    let mut faint = view.color();
    faint.set_alpha(0.45);
    let table = view.buffer().tag_table();
    for name in ["mark", "done"] {
        if let Some(tag) = table.lookup(name) {
            tag.set_foreground_rgba(Some(&faint));
        }
    }
}

pub fn text_of(buffer: &gtk::TextBuffer) -> String {
    buffer
        .text(&buffer.start_iter(), &buffer.end_iter(), true)
        .to_string()
}

fn line_text(buffer: &gtk::TextBuffer, line: i32) -> Option<(gtk::TextIter, String)> {
    let start = buffer.iter_at_line(line)?;
    let mut end = start;
    if !end.ends_line() {
        end.forward_to_line_end();
    }
    Some((start, buffer.text(&start, &end, true).to_string()))
}

fn restyle(buffer: &gtk::TextBuffer) {
    buffer.remove_all_tags(&buffer.start_iter(), &buffer.end_iter());
    if buffer.char_count() > STYLE_LIMIT {
        return;
    }
    for number in 0..buffer.line_count() {
        let Some((start, line)) = line_text(buffer, number) else {
            continue;
        };
        for (from, to, style) in markdown::spans(&line) {
            let mut a = start;
            let mut b = start;
            a.forward_chars(i32::try_from(from).unwrap_or(0));
            b.forward_chars(i32::try_from(to).unwrap_or(0));
            if let Some((name, _)) = TAGS.iter().find(|(_, s)| *s == style) {
                buffer.apply_tag_by_name(name, &a, &b);
            }
        }
    }
}

/// Ticks or unticks the box on `line`.
fn toggle_box(buffer: &gtk::TextBuffer, line: i32) -> bool {
    let Some((start, text)) = line_text(buffer, line) else {
        return false;
    };
    let Some((at, done)) = markdown::checkbox(&text) else {
        return false;
    };
    let mut from = start;
    from.forward_chars(i32::try_from(at).unwrap_or(0) + 1);
    let mut to = from;
    to.forward_char();
    buffer.begin_user_action();
    buffer.delete(&mut from, &mut to);
    buffer.insert(&mut from, if done { " " } else { "x" });
    buffer.end_user_action();
    true
}

fn cursor_line(buffer: &gtk::TextBuffer) -> i32 {
    buffer.iter_at_mark(&buffer.get_insert()).line()
}

/// Turns the cursor's line into a checklist item, or back.
pub fn checklist(view: &gtk::TextView) {
    let buffer = view.buffer();
    let line = cursor_line(&buffer);
    let Some((mut start, text)) = line_text(&buffer, line) else {
        return;
    };
    buffer.begin_user_action();
    if let Some((at, _)) = markdown::checkbox(&text) {
        let mut from = start;
        from.forward_chars(i32::try_from(at).unwrap_or(0) - 2);
        let mut to = start;
        let end = text.chars().count().min(at + 4);
        to.forward_chars(i32::try_from(end).unwrap_or(0));
        buffer.delete(&mut from, &mut to);
    } else if text.starts_with("- ") {
        start.forward_chars(2);
        buffer.insert(&mut start, "[ ] ");
    } else {
        buffer.insert(&mut start, "- [ ] ");
    }
    buffer.end_user_action();
}

/// Puts `sign` around the selection, or places the cursor between two of them.
pub fn wrap(view: &gtk::TextView, sign: &str) {
    let buffer = view.buffer();
    buffer.begin_user_action();
    if let Some((mut start, mut end)) = buffer.selection_bounds() {
        let text = buffer.text(&start, &end, true);
        buffer.delete(&mut start, &mut end);
        buffer.insert(&mut start, &format!("{sign}{text}{sign}"));
    } else {
        buffer.insert_at_cursor(&format!("{sign}{sign}"));
        let mut at = buffer.iter_at_mark(&buffer.get_insert());
        at.backward_chars(i32::try_from(sign.len()).unwrap_or(0));
        buffer.place_cursor(&at);
    }
    buffer.end_user_action();
}

fn keys(view: &gtk::TextView) {
    let keys = gtk::EventControllerKey::new();
    keys.set_propagation_phase(gtk::PropagationPhase::Capture);
    let weak = view.downgrade();
    keys.connect_key_pressed(move |_, key, _, state| {
        let Some(view) = weak.upgrade() else {
            return glib::Propagation::Proceed;
        };
        let plain = !state.intersects(
            gdk::ModifierType::CONTROL_MASK
                | gdk::ModifierType::SHIFT_MASK
                | gdk::ModifierType::ALT_MASK,
        );
        let buffer = view.buffer();
        if !plain || !matches!(key, gdk::Key::Return | gdk::Key::KP_Enter) || buffer.has_selection()
        {
            return glib::Propagation::Proceed;
        }
        let cursor = buffer.iter_at_mark(&buffer.get_insert());
        if !cursor.ends_line() {
            return glib::Propagation::Proceed;
        }
        let Some((mut start, line)) = line_text(&buffer, cursor.line()) else {
            return glib::Propagation::Proceed;
        };
        match markdown::enter(&line) {
            Some(Enter::Continue(sign)) => {
                buffer.begin_user_action();
                buffer.insert_at_cursor(&format!("\n{sign}"));
                buffer.end_user_action();
                view.scroll_mark_onscreen(&buffer.get_insert());
                glib::Propagation::Stop
            }
            Some(Enter::End) => {
                let mut end = cursor;
                buffer.begin_user_action();
                buffer.delete(&mut start, &mut end);
                buffer.end_user_action();
                glib::Propagation::Stop
            }
            None => glib::Propagation::Proceed,
        }
    });
    view.add_controller(keys);
}

fn clicks(view: &gtk::TextView) {
    let click = gtk::GestureClick::new();
    let weak = view.downgrade();
    click.connect_released(move |_, presses, x, y| {
        let Some(view) = weak.upgrade() else { return };
        if presses != 1 || !view.is_editable() {
            return;
        }
        let (x, y) = view.window_to_buffer_coords(gtk::TextWindowType::Widget, x as i32, y as i32);
        let Some(at) = view.iter_at_location(x, y) else {
            return;
        };
        let buffer = view.buffer();
        let Some((_, line)) = line_text(&buffer, at.line()) else {
            return;
        };
        let offset = usize::try_from(at.line_offset()).unwrap_or(usize::MAX);
        if markdown::checkbox(&line).is_some_and(|(at, _)| (at..at + 3).contains(&offset)) {
            toggle_box(&buffer, at.line());
        }
    });
    view.add_controller(click);
}
