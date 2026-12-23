//! `notes/decisions.md`, the append-only decision log workspaces kept before decisions
//! became one file each, and splitting it into `notes/decisions/`.
//!
//! An entry is a `## ` heading, usually `## YYYY-MM-DD: Title`, and everything under it
//! up to the next one. Headings inside fenced code blocks don't count: the log's own
//! instructions show an example entry in one.

use std::fmt::Write as _;

use anyhow::Result;

use crate::plans;

pub const LOG: &str = "notes/decisions.md";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub date: Option<String>,
    pub title: String,
    /// The text under the heading, trimmed.
    pub body: String,
}

/// A parsed log: its entries, and the text outside them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parsed {
    /// Oldest first (the log is append-only, newest at the bottom).
    pub entries: Vec<Entry>,
    /// Everything that isn't an entry: an intro, a `# ` section and its text. The split
    /// keeps it in the pointer file, so nothing in the log is lost. The old template's
    /// own title, intro, and example entry aren't kept.
    pub rest: String,
}

/// The log's entries, oldest first.
pub fn parse(text: &str) -> Vec<Entry> {
    parse_log(text).entries
}

pub fn parse_log(text: &str) -> Parsed {
    let mut entries: Vec<Entry> = Vec::new();
    let mut rest: Vec<&str> = Vec::new();
    let mut body: Vec<&str> = Vec::new();
    let mut in_entry = false;
    let mut seen_title = false;
    let mut fence: Option<Vec<&str>> = None;
    let finish = |entries: &mut Vec<Entry>, body: &mut Vec<&str>| {
        if let Some(last) = entries.last_mut() {
            body.join("\n").trim().clone_into(&mut last.body);
        }
        body.clear();
    };
    for line in text.lines() {
        let trimmed = line.trim_start();
        let is_fence = trimmed.starts_with("```") || trimmed.starts_with("~~~");
        if let Some(block) = &mut fence {
            block.push(line);
            if is_fence {
                let block = fence.take().unwrap_or_default();
                keep_block(block, in_entry, &mut body, &mut rest);
            }
            continue;
        }
        if is_fence {
            fence = Some(vec![line]);
        } else if let Some(heading) = line.strip_prefix("## ") {
            if in_entry {
                finish(&mut entries, &mut body);
            }
            let (date, title) = split_heading(heading);
            entries.push(Entry {
                date,
                title,
                body: String::new(),
            });
            in_entry = true;
        } else if line.starts_with("# ") {
            if in_entry {
                finish(&mut entries, &mut body);
                in_entry = false;
            }
            // The log's own title.
            if seen_title || !entries.is_empty() {
                rest.push(line);
            }
            seen_title = true;
        } else if in_entry {
            body.push(line);
        } else {
            rest.push(line);
        }
    }
    if let Some(block) = fence {
        keep_block(block, in_entry, &mut body, &mut rest);
    }
    if in_entry {
        finish(&mut entries, &mut body);
    }
    Parsed {
        entries,
        rest: without_boilerplate(&rest.join("\n")),
    }
}

/// A fenced code block goes with its entry; outside entries, it's kept unless it's an
/// example entry (with a `YYYY-MM-DD` placeholder).
fn keep_block<'a>(
    block: Vec<&'a str>,
    in_entry: bool,
    body: &mut Vec<&'a str>,
    rest: &mut Vec<&'a str>,
) {
    if in_entry {
        body.extend(block);
    } else if !block.iter().any(|line| line.contains("YYYY-MM-DD")) {
        rest.extend(block);
    }
}

/// `text` without the old template's instructions ("Append-only. ..." and "Template:").
fn without_boilerplate(text: &str) -> String {
    text.split("\n\n")
        .map(str::trim)
        .filter(|paragraph| {
            !paragraph.is_empty()
                && !paragraph.starts_with("Append-only.")
                && *paragraph != "Template:"
        })
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// `YYYY-MM-DD: Title` (or `YYYY-MM-DD - Title`, `YYYY-MM-DD Title`) into its parts. A
/// heading without a leading date is all title.
fn split_heading(heading: &str) -> (Option<String>, String) {
    let heading = heading.trim();
    if let Some(date) = heading.get(..10).filter(|d| plans::is_date(d)) {
        let title = heading[10..]
            .trim_start_matches([':', '-', '–', '—', ' ', '\t'])
            .trim();
        if !title.is_empty() {
            return (Some(date.to_owned()), title.to_owned());
        }
    }
    (None, heading.to_owned())
}

/// A decision document for `entry`: the scaffold's frontmatter with `status: accepted`
/// and the entry's date, then the title and the entry's text as written.
pub fn render(scaffold: &str, entry: &Entry) -> Result<String> {
    let date = entry.date.clone().unwrap_or_default();
    let frontmatter_end = scaffold.strip_prefix("---\n").and_then(|rest| {
        rest.find("\n---\n")
            .map(|at| at + "---\n".len() + "\n---\n".len())
    });
    let mut out = match frontmatter_end {
        Some(end) => {
            let mut frontmatter = scaffold[..end].to_owned();
            for (field, value) in [
                ("status", "accepted"),
                ("created", &date),
                ("updated", &date),
            ] {
                if plans::has_field(&frontmatter, field) {
                    frontmatter = plans::set_field(&frontmatter, field, value)?;
                }
            }
            // Other placeholders (none in the default scaffold) get the entry's date too.
            format!("{}\n", frontmatter.replace("YYYY-MM-DD", &date))
        }
        None => String::new(),
    };
    let _ = writeln!(out, "# {}", entry.title);
    if !entry.body.is_empty() {
        let _ = write!(out, "\n{}\n", entry.body);
    }
    Ok(out)
}

/// What's left in `notes/decisions.md` after a split: where each entry went, so links to
/// the log still lead somewhere, then `rest`, the log's text that wasn't an entry. `dir`
/// is the decision type's directory.
pub fn pointer(today: &str, dir: &str, moved: &[(String, String)], rest: &str) -> String {
    // Links are relative to notes/, where the log is.
    let link_dir = dir
        .strip_prefix("notes/")
        .map_or_else(|| format!("../{dir}"), str::to_owned);
    let mut out = format!(
        "# Decisions\n\nMoved on {today} to one file per decision in `{dir}/` \
         (`wb new decision \"<title>\"` adds one):\n\n"
    );
    for (title, file_name) in moved {
        let _ = writeln!(out, "- [{title}]({link_dir}/{file_name})");
    }
    if !rest.is_empty() {
        let _ = write!(out, "\nKept from the log:\n\n{rest}\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOG_TEXT: &str = "# Decisions

Append-only. Newest at the bottom.

Template:

```
## YYYY-MM-DD: Short title

- **Decision:** what we chose.
```

## 2026-01-02: Use Postgres

- **Decision:** Postgres.
- **Why:** we know it.

## 2026-02-03 - Drop Redis
Not needed.

## Keep the monorepo

No date on this one.
";

    #[test]
    fn entries_are_headings_outside_code_blocks() {
        let entries = parse(LOG_TEXT);
        assert_eq!(
            entries,
            vec![
                Entry {
                    date: Some("2026-01-02".to_owned()),
                    title: "Use Postgres".to_owned(),
                    body: "- **Decision:** Postgres.\n- **Why:** we know it.".to_owned(),
                },
                Entry {
                    date: Some("2026-02-03".to_owned()),
                    title: "Drop Redis".to_owned(),
                    body: "Not needed.".to_owned(),
                },
                Entry {
                    date: None,
                    title: "Keep the monorepo".to_owned(),
                    body: "No date on this one.".to_owned(),
                },
            ]
        );
        assert_eq!(parse("# Decisions\n\nNothing yet.\n"), Vec::new());
    }

    #[test]
    fn nothing_outside_the_entries_is_lost() {
        let log = "# Decisions\n\nOur own intro.\n\n## 2026-01-02: A\n\nText A.\n\n# Archive\n\nOlder ones.\n\n## 2025-06-01: B\n\nText B.\n";
        let parsed = parse_log(log);
        let titles: Vec<&str> = parsed.entries.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["A", "B"]);
        assert_eq!(parsed.entries[0].body, "Text A.");
        assert_eq!(parsed.rest, "Our own intro.\n\n# Archive\n\nOlder ones.");
        // The old template's own intro and example aren't worth keeping.
        assert_eq!(parse_log(LOG_TEXT).rest, "");
    }

    #[test]
    fn the_pointer_links_to_wherever_decisions_live() {
        let moved = [("A".to_owned(), "0001-a.md".to_owned())];
        let text = pointer("2026-03-04", "notes/decisions", &moved, "");
        assert!(text.contains("- [A](decisions/0001-a.md)"), "{text}");
        let text = pointer("2026-03-04", "docs/adr", &moved, "Kept text.");
        assert!(text.contains("`docs/adr/`"), "{text}");
        assert!(text.contains("- [A](../docs/adr/0001-a.md)"), "{text}");
        assert!(text.contains("Kept text."), "{text}");
    }

    #[test]
    fn entries_render_into_the_scaffold() {
        let scaffold = include_str!("../templates/default/files/notes/decisions/TEMPLATE.md");
        let entry = &parse(LOG_TEXT)[0];
        let text = render(scaffold, entry).unwrap();
        assert!(
            text.starts_with("---\ntype: decision\nstatus: accepted "),
            "{text}"
        );
        assert!(
            text.contains("created: 2026-01-02\nupdated: 2026-01-02\n"),
            "{text}"
        );
        assert!(
            text.ends_with(
                "---\n\n# Use Postgres\n\n- **Decision:** Postgres.\n- **Why:** we know it.\n"
            ),
            "{text}"
        );
        assert!(!text.contains("## Context"), "{text}");
        let plan = plans::parse("x.md".to_owned(), &text);
        assert_eq!(plan.problem, None);

        let undated = render(scaffold, &parse(LOG_TEXT)[2]).unwrap();
        assert!(undated.contains("created:\nupdated:\n"), "{undated}");
        assert_eq!(
            render("", &parse(LOG_TEXT)[1]).unwrap(),
            "# Drop Redis\n\nNot needed.\n"
        );
    }
}
