//! Terminal output. Notes, warnings, and errors go to stderr so stdout stays clean
//! for paths and data that scripts and shell integration read.

use std::fmt::Display;

use anstyle::{AnsiColor, Style};

const PREFIX: &str = "wb:";
const WARNING: Style = AnsiColor::Yellow.on_default().bold();
const ERROR: Style = AnsiColor::Red.on_default().bold();
const HEADER: Style = Style::new().bold();
const GOOD: Style = AnsiColor::Green.on_default().bold();
const INFO: Style = AnsiColor::Blue.on_default().bold();

/// "1 commit", "2 commits": a count with its noun, singular or plural.
pub fn count(n: usize, singular: &str, plural: &str) -> String {
    if n == 1 {
        format!("1 {singular}")
    } else {
        format!("{n} {plural}")
    }
}

/// Levenshtein distance between `a` and `b`.
pub fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut previous = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let current = row[j + 1];
            row[j + 1] = if ca == *cb {
                previous
            } else {
                1 + previous.min(row[j]).min(row[j + 1])
            };
            previous = current;
        }
    }
    row[b.len()]
}

thread_local! {
    /// What the notes and warnings printed now are about (a repo, when one command works
    /// in several), set by `Scope`.
    static SCOPE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// While alive, notes and warnings start with `label: `.
pub struct Scope;

impl Scope {
    pub fn new(label: &str) -> Self {
        SCOPE.with(|scope| *scope.borrow_mut() = Some(label.to_owned()));
        Self
    }
}

impl Drop for Scope {
    fn drop(&mut self) {
        SCOPE.with(|scope| *scope.borrow_mut() = None);
    }
}

fn scope() -> String {
    SCOPE.with(|scope| {
        scope
            .borrow()
            .as_ref()
            .map(|label| format!("{label}: "))
            .unwrap_or_default()
    })
}

pub fn note(message: impl Display) {
    anstream::eprintln!("{PREFIX} {}{message}", scope());
}

pub fn warn(message: impl Display) {
    anstream::eprintln!("{PREFIX} {WARNING}warning:{WARNING:#} {}{message}", scope());
}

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
    /// Worth knowing, but nothing is wrong: something optional isn't set up.
    Info,
    Warn,
    Fail,
}

/// Prints one line of a checklist to stdout.
pub fn check(outcome: Check, message: impl Display) {
    let (style, mark) = match outcome {
        Check::Ok => (GOOD, "ok  "),
        Check::Info => (INFO, "info"),
        Check::Warn => (WARNING, "warn"),
        Check::Fail => (ERROR, "FAIL"),
    };
    anstream::println!("{style}{mark}{style:#}  {message}");
}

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
