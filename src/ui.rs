//! Terminal output. Notes, warnings, and errors go to stderr so stdout stays clean
//! for paths and data that scripts and shell integration read.

use std::fmt::Display;

use anstyle::{AnsiColor, Style};

const PREFIX: &str = "wb:";
const WARNING: Style = AnsiColor::Yellow.on_default().bold();
const ERROR: Style = AnsiColor::Red.on_default().bold();
const HEADER: Style = Style::new().bold();
const GOOD: Style = AnsiColor::Green.on_default().bold();

/// Prints a progress or status note to stderr.
pub fn note(message: impl Display) {
    anstream::eprintln!("{PREFIX} {message}");
}

/// Prints a warning to stderr.
pub fn warn(message: impl Display) {
    anstream::eprintln!("{PREFIX} {WARNING}warning:{WARNING:#} {message}");
}

/// Prints an error and its chain of causes to stderr.
pub fn error(err: &anyhow::Error) {
    anstream::eprintln!("{PREFIX} {ERROR}error:{ERROR:#} {err}");
    for cause in err.chain().skip(1) {
        anstream::eprintln!("  caused by: {cause}");
    }
}

/// The outcome of one `wb doctor` check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Check {
    Ok,
    Warn,
    Fail,
}

/// Prints one line of a checklist to stdout.
pub fn check(outcome: Check, message: impl Display) {
    let (style, mark) = match outcome {
        Check::Ok => (GOOD, "ok  "),
        Check::Warn => (WARNING, "warn"),
        Check::Fail => (ERROR, "FAIL"),
    };
    anstream::println!("{style}{mark}{style:#}  {message}");
}

/// Prints a section heading to stdout.
pub fn heading(text: impl Display) {
    anstream::println!("{HEADER}{text}{HEADER:#}");
}

/// Formats rows as aligned columns separated by two spaces, with a bold header row.
/// The last column isn't padded.
pub fn table(headers: &[&str], rows: &[Vec<String>]) -> String {
    let mut widths: Vec<usize> = headers.iter().map(|h| h.chars().count()).collect();
    for row in rows {
        for (i, cell) in row.iter().enumerate() {
            if let Some(width) = widths.get_mut(i) {
                *width = (*width).max(cell.chars().count());
            }
        }
    }
    let header_cells: Vec<String> = headers.iter().map(|h| (*h).to_owned()).collect();
    let mut out = format!("{HEADER}{}{HEADER:#}\n", format_row(&header_cells, &widths));
    for row in rows {
        out.push_str(&format_row(row, &widths));
        out.push('\n');
    }
    out
}

fn format_row(cells: &[String], widths: &[usize]) -> String {
    let mut line = String::new();
    for (i, cell) in cells.iter().enumerate() {
        if i + 1 == cells.len() {
            line.push_str(cell);
        } else {
            let width = widths.get(i).copied().unwrap_or(0);
            let pad = width.saturating_sub(cell.chars().count());
            line.push_str(cell);
            line.push_str(&" ".repeat(pad + 2));
        }
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_aligns_columns_and_leaves_last_unpadded() {
        let rows = vec![
            vec!["a".to_owned(), "long value".to_owned(), "x".to_owned()],
            vec!["bbb".to_owned(), "v".to_owned(), "y".to_owned()],
        ];
        let out = table(&["H1", "H2", "H3"], &rows);
        let plain: Vec<&str> = out.lines().skip(1).collect();
        assert_eq!(plain, vec!["a    long value  x", "bbb  v           y"]);
    }
}
