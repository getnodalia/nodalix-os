//! Tables as Markdown writes them: rows of cells between `|`, the second one of dashes saying how
//! each column is aligned. Positions count characters, as a cursor does.

use crate::markdown;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Align {
    #[default]
    Start,
    Centre,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Table {
    /// Its first line in the text, and the one after its last.
    pub from: usize,
    pub to: usize,
    pub aligns: Vec<Align>,
    /// The header and then the rows, all with as many cells as there are columns. The line of
    /// dashes is not one of them.
    pub rows: Vec<Vec<String>>,
}

fn is_row(line: &str) -> bool {
    let line = line.trim();
    line.len() > 1 && line.starts_with('|')
}

/// The cells of a row. `\|` is a bar inside a cell.
pub fn cells(line: &str) -> Vec<String> {
    let line = line.trim();
    let line = line.strip_prefix('|').unwrap_or(line);
    let mut cells = vec![String::new()];
    let mut escaped = false;
    for c in line.chars() {
        if c == '|' && !escaped {
            cells.push(String::new());
            continue;
        }
        escaped = c == '\\' && !escaped;
        if let Some(cell) = cells.last_mut() {
            cell.push(c);
        }
    }
    // What follows the closing bar is not a cell.
    if cells.last().is_some_and(|c| c.trim().is_empty()) && cells.len() > 1 {
        cells.pop();
    }
    cells.iter().map(|c| c.trim().to_string()).collect()
}

fn rule(line: &str) -> Option<Vec<Align>> {
    if !is_row(line) {
        return None;
    }
    cells(line)
        .iter()
        .map(|cell| {
            let dashes = cell.trim_start_matches(':').trim_end_matches(':');
            (!dashes.is_empty() && dashes.chars().all(|c| c == '-')).then(|| {
                match (cell.starts_with(':'), cell.ends_with(':')) {
                    (true, true) => Align::Centre,
                    (false, true) => Align::End,
                    _ => Align::Start,
                }
            })
        })
        .collect()
}

/// The tables of `text`.
pub fn tables(text: &str) -> Vec<Table> {
    let lines: Vec<&str> = text.split('\n').collect();
    let code = markdown::fenced(text);
    let mut found = Vec::new();
    let mut at = 0;
    while at + 1 < lines.len() {
        let aligns = match rule(lines[at + 1]) {
            Some(aligns)
                if !code.contains(&at) && is_row(lines[at]) && rule(lines[at]).is_none() =>
            {
                aligns
            }
            _ => {
                at += 1;
                continue;
            }
        };
        let mut rows = vec![cells(lines[at])];
        let mut to = at + 2;
        while to < lines.len() && is_row(lines[to]) {
            rows.push(cells(lines[to]));
            to += 1;
        }
        let columns = rows
            .iter()
            .map(Vec::len)
            .max()
            .unwrap_or(1)
            .max(aligns.len());
        let mut aligns = aligns;
        aligns.resize(columns, Align::Start);
        for row in &mut rows {
            row.resize(columns, String::new());
        }
        found.push(Table {
            from: at,
            to,
            aligns,
            rows,
        });
        at = to;
    }
    found
}

/// The line a row of the table is on: the header is the table's first, and the dashes follow it.
pub fn line_of_row(table: &Table, row: usize) -> usize {
    table.from + row + usize::from(row > 0)
}

/// Where the words of cell `column` end in `line`, in characters.
pub fn cell_end(line: &str, column: usize) -> usize {
    let mut bars = 0;
    let mut escaped = false;
    let mut end = 0;
    for (at, c) in line.chars().enumerate() {
        if c == '|' && !escaped {
            bars += 1;
            if bars > column + 1 {
                break;
            }
            end = at + 1;
            continue;
        }
        escaped = c == '\\' && !escaped;
        if !c.is_whitespace() {
            end = at + 1;
        } else if end > 0 && line.chars().nth(end - 1) == Some('|') {
            // An empty cell: the cursor goes after the space that opens it.
            end = at + 1;
        }
    }
    end
}

/// The table written with its columns lined up, and for each cell where its words start and end.
fn write(table: &Table) -> (String, Vec<Vec<(usize, usize)>>) {
    let widths: Vec<usize> = (0..table.aligns.len())
        .map(|column| {
            table
                .rows
                .iter()
                .map(|row| row[column].chars().count())
                .max()
                .unwrap_or(0)
                .max(3)
        })
        .collect();
    let mut out = String::new();
    let mut places = Vec::new();
    let mut length = 0;
    for (number, row) in table.rows.iter().enumerate() {
        let mut here = Vec::new();
        let mut line = String::from("|");
        for (cell, width) in row.iter().zip(&widths) {
            let start = length + line.chars().count() + 1;
            let words = cell.chars().count();
            here.push((start, start + words));
            line.push_str(&format!(" {cell}{} |", " ".repeat(width - words)));
        }
        places.push(here);
        if number > 0 {
            out.push('\n');
        }
        length += line.chars().count() + 1;
        out.push_str(&line);
        if number == 0 {
            let mut dashes = String::from("|");
            for (align, width) in table.aligns.iter().zip(&widths) {
                let (left, right) = match align {
                    Align::Start => ("", ""),
                    Align::Centre => (":", ":"),
                    Align::End => ("", ":"),
                };
                let n = width - left.len() - right.len();
                dashes.push_str(&format!(" {left}{}{right} |", "-".repeat(n)));
            }
            length += dashes.chars().count() + 1;
            out.push('\n');
            out.push_str(&dashes);
        }
    }
    (out, places)
}

/// Where line `number` of `text` starts, in characters and in bytes.
fn start_of(text: &str, number: usize) -> (usize, usize) {
    text.split_inclusive('\n')
        .take(number)
        .fold((0, 0), |(c, b), l| (c + l.chars().count(), b + l.len()))
}

/// Puts `table` back in `text` in place of the lines it came from, and returns the selection of
/// the words of cell (`row`, `column`).
fn replace(
    text: &str,
    table: &Table,
    was: (usize, usize),
    row: usize,
    column: usize,
) -> (String, usize, usize) {
    let (chars, from) = start_of(text, was.0);
    let (_, mut to) = start_of(text, was.1);
    // The line break after the table stays.
    if to > from && text[..to].ends_with('\n') {
        to -= 1;
    }
    let (written, places) = write(table);
    let mut out = text.to_string();
    out.replace_range(from..to, &written);
    let (a, b) = places[row][column];
    (out, chars + a, chars + b)
}

/// The table the cursor is in, with the row and column of the cell. The line of dashes counts as
/// the header.
fn at(text: &str, cursor: usize) -> Option<(Table, usize, usize)> {
    let line = crate::edit::line_of(text, cursor);
    let table = tables(text)
        .into_iter()
        .find(|t| (t.from..t.to).contains(&line))?;
    let row = (line - table.from).saturating_sub(1);
    let (start, _) = start_of(text, line);
    let before: String = text
        .chars()
        .skip(start)
        .take(cursor.saturating_sub(start))
        .collect();
    let column = cells(&format!("{before}x"))
        .len()
        .saturating_sub(1)
        .min(table.aligns.len() - 1);
    Some((table, row, column))
}

/// Tab inside a table: the next cell, or the one before, with its words selected. A row is added
/// after the last cell. `None` outside a table.
pub fn step(text: &str, cursor: usize, back: bool) -> Option<(String, usize, usize)> {
    let (mut table, row, column) = at(text, cursor)?;
    let was = (table.from, table.to);
    let columns = table.aligns.len();
    let place = row * columns + column;
    let place = if back {
        place.saturating_sub(1)
    } else {
        place + 1
    };
    let (row, column) = (place / columns, place % columns);
    if row == table.rows.len() {
        table.rows.push(vec![String::new(); columns]);
    }
    Some(replace(text, &table, was, row, column))
}

/// Enter inside a table: a new row under this one. On an empty last row, the table ends there.
pub fn enter(text: &str, cursor: usize) -> Option<(String, usize)> {
    let (mut table, row, column) = at(text, cursor)?;
    let was = (table.from, table.to);
    let empty =
        row > 0 && row == table.rows.len() - 1 && table.rows[row].iter().all(String::is_empty);
    if empty {
        let line = line_of_row(&table, row);
        let (chars, from) = start_of(text, line);
        let (_, to) = start_of(text, line + 1);
        let mut out = text.to_string();
        let end = if text[..to].ends_with('\n') {
            to - 1
        } else {
            to
        };
        out.replace_range(from..end, "");
        return Some((out, chars));
    }
    table
        .rows
        .insert(row + 1, vec![String::new(); table.aligns.len()]);
    let (out, a, _) = replace(
        text,
        &table,
        was,
        row + 1,
        column.min(table.aligns.len() - 1),
    );
    Some((out, a))
}

/// The table as it is printed: columns lined up with spaces and a rule under the header, for a
/// face in which every letter is as wide.
pub fn plain(table: &Table) -> Vec<String> {
    let widths: Vec<usize> = (0..table.aligns.len())
        .map(|column| {
            let words = table
                .rows
                .iter()
                .map(|row| shown(&row[column]).chars().count());
            words.max().unwrap_or(0).max(1)
        })
        .collect();
    let mut lines: Vec<String> = table
        .rows
        .iter()
        .map(|row| {
            let cells: Vec<String> = row
                .iter()
                .zip(&widths)
                .zip(&table.aligns)
                .map(|((cell, width), align)| {
                    let cell = shown(cell);
                    let width = *width;
                    match align {
                        Align::Start => format!("{cell:<width$}"),
                        Align::Centre => format!("{cell:^width$}"),
                        Align::End => format!("{cell:>width$}"),
                    }
                })
                .collect();
            cells.join(" │ ").trim_end().to_string()
        })
        .collect();
    let rule: Vec<String> = widths.iter().map(|w| "─".repeat(*w)).collect();
    lines.insert(1.min(lines.len()), rule.join("─┼─"));
    lines
}

fn shown(cell: &str) -> String {
    cell.replace("\\|", "|")
}

/// A new table with these headings and one empty row.
pub fn new(headings: &[&str]) -> String {
    let table = Table {
        from: 0,
        to: 0,
        aligns: vec![Align::Start; headings.len()],
        rows: vec![
            headings.iter().map(|h| h.to_string()).collect(),
            vec![String::new(); headings.len()],
        ],
    };
    write(&table).0
}

/// A line of a table as the words it shows; `None` when the line is not a row. The line of dashes
/// shows nothing.
pub fn words(line: &str) -> Option<String> {
    if !is_row(line) {
        return None;
    }
    if rule(line).is_some() {
        return Some(String::new());
    }
    let cells: Vec<String> = cells(line).into_iter().filter(|c| !c.is_empty()).collect();
    Some(cells.join(" · "))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "Plan\n| Qué | Días |\n|:---|---:|\n| Ida \\| vuelta | 2 |\nfin";

    #[test]
    fn a_table_is_read_with_its_alignment() {
        let found = tables(TEXT);
        assert_eq!(found.len(), 1);
        let table = &found[0];
        assert_eq!((table.from, table.to), (1, 4));
        assert_eq!(table.aligns, [Align::Start, Align::End]);
        assert_eq!(table.rows[1], ["Ida \\| vuelta", "2"]);
        assert!(tables("| a |\nb").is_empty());
        assert!(tables("|---|\n|---|").is_empty());
        assert_eq!(words("| a | b |").as_deref(), Some("a · b"));
        assert_eq!(words("|---|").as_deref(), Some(""));
        assert_eq!(words("a | b"), None);
    }

    #[test]
    fn a_printed_table_keeps_its_columns() {
        let lines = plain(&tables(TEXT)[0]);
        assert_eq!(
            lines,
            [
                "Qué          │ Días",
                "─────────────┼─────",
                "Ida | vuelta │    2"
            ]
        );
    }

    #[test]
    fn a_clicked_cell_puts_the_cursor_after_its_words() {
        assert_eq!(cell_end("| ab  | c |", 0), 4);
        assert_eq!(cell_end("| ab  | c |", 1), 9);
        assert_eq!(cell_end("|     |   |", 0), 2);
    }

    #[test]
    fn tab_moves_between_cells_and_lines_them_up() {
        let cursor = TEXT.find("Qué").map(|b| TEXT[..b].chars().count()).unwrap();
        let (text, a, b) = step(TEXT, cursor, false).unwrap();
        let chosen: String = text.chars().skip(a).take(b - a).collect();
        assert_eq!(chosen, "Días");
        assert_eq!(
            text,
            "Plan\n| Qué           | Días |\n| ------------- | ---: |\n| Ida \\| vuelta | 2    |\nfin"
        );
        let (back, a, b) = step(&text, a, true).unwrap();
        assert_eq!(back.chars().skip(a).take(b - a).collect::<String>(), "Qué");
        // Past the last cell there is a new row.
        let last = text
            .find("2    |")
            .map(|b| text[..b].chars().count())
            .unwrap();
        let (longer, a, b) = step(&text, last, false).unwrap();
        assert_eq!((b - a, tables(&longer)[0].rows.len()), (0, 3));
        assert_eq!(step(TEXT, 1, false), None);
    }

    #[test]
    fn enter_adds_a_row_and_leaves_after_an_empty_one() {
        let text = new(&["a", "b"]);
        assert_eq!(text, "| a   | b   |\n| --- | --- |\n|     |     |");
        let end_of_header = text.find('\n').unwrap();
        let (more, cursor) = enter(&text, end_of_header).unwrap();
        assert_eq!(tables(&more)[0].rows.len(), 3);
        assert_eq!(crate::edit::line_of(&more, cursor), 2);
        let end = text.chars().count();
        let (left, cursor) = enter(&text, end).unwrap();
        assert_eq!(left, "| a   | b   |\n| --- | --- |\n");
        assert_eq!(cursor, left.chars().count());
    }
}
