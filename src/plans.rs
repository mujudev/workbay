//! Plans in `notes/plans/`: Markdown files with YAML frontmatter. workbay reads the
//! frontmatter to show plan status and to tell which plan owns which worktree.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// The plan template's file name; never listed as a plan.
pub const TEMPLATE_FILE: &str = "TEMPLATE.md";

#[derive(Clone, Debug)]
pub struct Plan {
    pub file_name: String,
    pub title: String,
    pub meta: Meta,
    /// Why the frontmatter couldn't be read, if it couldn't.
    pub problem: Option<String>,
}

/// Plan frontmatter. Every field is optional so a half-written plan still loads.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct Meta {
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub created: Option<String>,
    #[serde(default)]
    pub updated: Option<String>,
    #[serde(default)]
    pub task: Option<String>,
    #[serde(default)]
    pub repos: Option<Vec<PlanRepo>>,
}

/// One entry in a plan's `repos:` block.
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
pub struct PlanRepo {
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub worktree: Option<String>,
    #[serde(default)]
    pub pr: Option<String>,
}

impl Plan {
    /// The plan's status, or "?" if it has none.
    pub fn status(&self) -> &str {
        self.meta
            .status
            .as_deref()
            .filter(|s| !s.is_empty())
            .unwrap_or("?")
    }

    /// Whether the plan is still in play (not done or abandoned).
    pub fn is_open(&self) -> bool {
        !matches!(self.status(), "done" | "abandoned")
    }

    /// Whether the plan's `repos:` block names this worktree path or branch.
    pub fn owns(&self, worktree: &str, branch: Option<&str>) -> bool {
        let Some(repos) = &self.meta.repos else {
            return false;
        };
        repos.iter().any(|entry| {
            let path_matches = entry
                .worktree
                .as_deref()
                .is_some_and(|w| w.trim_end_matches('/') == worktree);
            let branch_matches = branch.is_some_and(|b| entry.branch.as_deref() == Some(b));
            path_matches || branch_matches
        })
    }
}

/// Every plan in `dir`, sorted by file name (oldest first, given dated names).
pub fn load_all(dir: &Path) -> Result<Vec<Plan>> {
    let mut plans = Vec::new();
    let Ok(entries) = fs::read_dir(dir) else {
        return Ok(plans);
    };
    for entry in entries {
        let path = entry?.path();
        let Some(file_name) = path.file_name().map(|n| n.to_string_lossy().into_owned()) else {
            continue;
        };
        if file_name == TEMPLATE_FILE
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            || !path.is_file()
        {
            continue;
        }
        let text = fs::read_to_string(&path)
            .with_context(|| format!("couldn't read {}", path.display()))?;
        plans.push(parse(file_name, &text));
    }
    plans.sort_by(|a, b| a.file_name.cmp(&b.file_name));
    Ok(plans)
}

fn parse(file_name: String, text: &str) -> Plan {
    let (frontmatter, body) = split_frontmatter(text);
    let title = body
        .lines()
        .find_map(|line| line.strip_prefix("# "))
        .unwrap_or_default()
        .trim()
        .to_owned();
    let (meta, problem) = match frontmatter {
        None => (Meta::default(), Some("no YAML frontmatter".to_owned())),
        Some(yaml) => match serde_saphyr::from_str::<Option<Meta>>(yaml) {
            Ok(meta) => (meta.unwrap_or_default(), None),
            Err(err) => (
                Meta::default(),
                Some(format!("invalid YAML frontmatter: {err}")),
            ),
        },
    };
    Plan {
        file_name,
        title,
        meta,
        problem,
    }
}

fn split_frontmatter(text: &str) -> (Option<&str>, &str) {
    let Some(rest) = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))
    else {
        return (None, text);
    };
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.trim_end() == "---" {
            return (Some(&rest[..offset]), &rest[offset + line.len()..]);
        }
        offset += line.len();
    }
    (None, text)
}

/// The plan that owns a worktree, as "file (status)". Prefers open plans.
pub fn owner(plans: &[Plan], worktree: &str, branch: Option<&str>) -> Option<String> {
    let mut owners = plans.iter().filter(|plan| plan.owns(worktree, branch));
    let first = owners.next()?;
    let best = if first.is_open() {
        first
    } else {
        plans
            .iter()
            .filter(|plan| plan.owns(worktree, branch))
            .find(|plan| plan.is_open())
            .unwrap_or(first)
    };
    Some(format!("{} ({})", best.file_name, best.status()))
}

/// A file-name-safe slug: lowercase letters, digits, and single dashes.
pub fn slugify(title: &str) -> String {
    let mut slug = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c.to_ascii_lowercase());
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let mut slug = slug.trim_end_matches('-').to_owned();
    if slug.len() > 60 {
        slug.truncate(60);
        slug = slug.trim_end_matches('-').to_owned();
    }
    slug
}

pub fn instantiate(template: &str, title: &str, today: &str, task: Option<&str>) -> String {
    let mut out = String::new();
    let mut title_done = false;
    for line in template.split_inclusive('\n') {
        let newline = if line.ends_with('\n') { "\n" } else { "" };
        let content = line.trim_end_matches(['\n', '\r']);
        let replaced = if !title_done && content.starts_with("# ") {
            title_done = true;
            format!("# {title}")
        } else if let (Some(url), true) = (task, content.starts_with("task:")) {
            format!("task: {url}")
        } else {
            content.replace("YYYY-MM-DD", today)
        };
        out.push_str(&replaced);
        out.push_str(newline);
    }
    out
}

/// Used when a workspace has no `notes/plans/TEMPLATE.md`.
pub const FALLBACK_TEMPLATE: &str = "---\n\
status: draft\n\
created: YYYY-MM-DD\n\
updated: YYYY-MM-DD\n\
task:\n\
repos: []\n\
---\n\
\n\
# Title\n\
\n\
## Goal\n\
\n\
## Steps\n\
\n\
- [ ] First step\n\
\n\
## Progress log\n\
\n\
- YYYY-MM-DD: Plan created.\n";

#[cfg(test)]
mod tests {
    use super::*;

    const PLAN: &str = r#"---
status: active           # draft | active
created: 2026-01-02
updated: 2026-01-03
task: https://tracker.example/T-1
repos:
  - repo: app
    branch: "me/fix-login"
    worktree: worktrees/app/fix-login
    pr:
---

# Fix login

Body.
"#;

    fn plan(text: &str) -> Plan {
        parse("p.md".to_owned(), text)
    }

    #[test]
    fn parses_frontmatter_and_title() {
        let plan = plan(PLAN);
        assert_eq!(plan.problem, None);
        assert_eq!(plan.status(), "active");
        assert_eq!(plan.meta.updated.as_deref(), Some("2026-01-03"));
        assert_eq!(plan.title, "Fix login");
        assert!(plan.owns("worktrees/app/fix-login", None));
        assert!(plan.owns("elsewhere", Some("me/fix-login")));
        assert!(!plan.owns("worktrees/app/other", Some("other")));
    }

    #[test]
    fn the_plan_template_parses() {
        let text = include_str!("../templates/default/files/notes/plans/TEMPLATE.md");
        let plan = plan(text);
        assert_eq!(plan.problem, None);
        assert_eq!(plan.status(), "draft");
    }

    #[test]
    fn bad_frontmatter_is_reported_not_fatal() {
        let broken = plan("---\nstatus: [unclosed\n---\n# T\n");
        assert!(broken.problem.as_deref().unwrap().contains("invalid YAML"));
        assert_eq!(broken.status(), "?");
        assert_eq!(broken.title, "T");
        assert!(plan("# No frontmatter\n").problem.is_some());
    }

    #[test]
    fn owner_prefers_open_plans() {
        let mut done = plan(PLAN);
        done.meta.status = Some("done".to_owned());
        done.file_name = "a.md".to_owned();
        let mut open = plan(PLAN);
        open.file_name = "b.md".to_owned();
        let plans = vec![done, open];
        assert_eq!(
            owner(&plans, "worktrees/app/fix-login", None).as_deref(),
            Some("b.md (active)")
        );
        assert_eq!(owner(&plans, "nope", None), None);
    }

    #[test]
    fn slugify_titles() {
        assert_eq!(slugify("Fix the Login bug!"), "fix-the-login-bug");
        assert_eq!(slugify("  --weird__spacing--  "), "weird-spacing");
        assert_eq!(slugify("ünïcode only"), "n-code-only");
        assert!(slugify(&"x".repeat(100)).len() <= 60);
    }

    #[test]
    fn instantiate_fills_dates_title_and_task() {
        let text = include_str!("../templates/default/files/notes/plans/TEMPLATE.md");
        let out = instantiate(text, "Fix login", "2026-02-03", Some("https://t/1"));
        assert!(out.contains("created: 2026-02-03\n"));
        assert!(out.contains("# Fix login\n"));
        assert!(out.contains("task: https://t/1\n"));
        assert!(out.contains("- 2026-02-03: Plan created."));
        assert!(!out.contains("YYYY-MM-DD"));
        assert_eq!(plan(&out).problem, None);
    }
}
