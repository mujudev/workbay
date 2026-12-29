//! Content checks for `wb doctor`: typed documents missing frontmatter or required
//! fields, broken relative links, an oversized AGENTS.md, and files git can see that
//! shouldn't be in the workspace repo (symlinks, files that look like secrets, large
//! binaries outside `assets/`).
//!
//! All of them are warnings. Gaps in documents of a `strict` type are failures under
//! `wb doctor --strict`, for CI or a pre-commit hook. Workspace contents are untrusted:
//! symlinks are reported, never followed.

use std::fmt;
use std::fs::{self, File};
use std::io::Read as _;
use std::path::{Component, Path, PathBuf};

use crate::doc_types::{PLAN, SCAFFOLD_FILE, Types};
use crate::{git, plans, state, workspace};

/// Agents read AGENTS.md in full at the start of every session. Claude Code warns about
/// instruction files over 40k characters too.
const MAX_AGENTS_CHARS: usize = 40_000;
const LARGE_BINARY_BYTES: u64 = 1024 * 1024;
const ASSETS_DIR: &str = "assets";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub path: String,
    pub message: String,
    /// A gap in a document of a strict type: a failure under `wb doctor --strict`.
    pub strict: bool,
}

/// Paths and messages quote workspace content (file names, link targets), which is
/// untrusted: control characters are shown escaped, so they can't drive the terminal.
impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let escaped = |text: &str| -> String {
            text.chars()
                .map(|c| {
                    if c.is_control() {
                        c.escape_default().to_string()
                    } else {
                        c.to_string()
                    }
                })
                .collect()
        };
        write!(f, "{}: {}", escaped(&self.path), escaped(&self.message))
    }
}

/// Every content check, and how many typed documents there are.
pub fn check(root: &Path, types: &Types) -> (Vec<Finding>, usize) {
    let mut findings = Vec::new();
    let count = typed_documents(root, types, &mut findings);
    agents_size(root, &mut findings);
    links(root, &mut findings);
    workspace_files(root, &mut findings);
    (findings, count)
}

fn finding(path: impl Into<String>, message: impl Into<String>) -> Finding {
    Finding {
        path: path.into(),
        message: message.into(),
        strict: false,
    }
}

/// The documents in each type's directory: frontmatter that parses, the right `type`,
/// and every required field with a value. Returns how many there are.
fn typed_documents(root: &Path, types: &Types, findings: &mut Vec<Finding>) -> usize {
    let mut count = 0;
    let plan_template = plans::template_text(root);
    // Documents with changes git doesn't have, so other sessions and machines can't see
    // them. Plans are left to drift (`wb plan check`), which reports them already.
    let has_git = root.join(".git").exists();
    for (name, doc_type) in types {
        // A symlinked directory is reported with the other files git can see.
        if workspace::reject_symlinks(root, Path::new(&doc_type.dir)).is_err() {
            continue;
        }
        let Ok(entries) = fs::read_dir(root.join(&doc_type.dir)) else {
            continue;
        };
        // Documents with changes git doesn't have, so other sessions and machines can't
        // see them. Plans are left to drift (`wb plan check`), which reports them already.
        let uncommitted: Vec<String> = if has_git && name != PLAN {
            git::changed_paths(root, &doc_type.dir)
        } else {
            Vec::new()
        };
        let mut documents: Vec<(String, bool)> = entries
            .filter_map(Result::ok)
            .filter_map(|entry| {
                let file_name = entry.file_name().to_string_lossy().into_owned();
                let is_md = Path::new(&file_name)
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("md"));
                let file_type = entry.file_type().ok()?;
                (is_md && file_name != SCAFFOLD_FILE && !file_type.is_dir())
                    .then(|| (file_name, file_type.is_symlink()))
            })
            .collect();
        documents.sort();
        for (file_name, is_symlink) in documents {
            count += 1;
            let document = Document {
                name,
                doc_type,
                file_name: &file_name,
                is_symlink,
            };
            check_document(root, &document, &uncommitted, &plan_template, findings);
        }
    }
    count
}

/// One document in a type's directory.
struct Document<'a> {
    name: &'a str,
    doc_type: &'a crate::doc_types::DocType,
    file_name: &'a str,
    is_symlink: bool,
}

/// The checks for one typed document: frontmatter, its type, required fields, and (for a
/// plan) the plan format and leftover template text.
fn check_document(
    root: &Path,
    document: &Document<'_>,
    uncommitted: &[String],
    plan_template: &str,
    findings: &mut Vec<Finding>,
) {
    let Document {
        name,
        doc_type,
        file_name,
        is_symlink,
    } = *document;
    let path = format!("{}/{file_name}", doc_type.dir.trim_end_matches('/'));
    let gap = |message: String| Finding {
        path: path.clone(),
        message,
        strict: doc_type.strict,
    };
    if is_symlink {
        findings.push(gap("a symlink, which workbay doesn't follow".to_owned()));
        return;
    }
    if uncommitted.contains(&path) {
        let area = if path.starts_with("notes/") {
            "notes"
        } else {
            "docs"
        };
        findings.push(finding(
            &path,
            format!(
                "not committed, so other sessions don't see it: `{}`",
                plans::commit_command(&path, area, file_name.trim_end_matches(".md"))
            ),
        ));
    }
    let Ok(text) = fs::read_to_string(root.join(&path)) else {
        findings.push(gap("couldn't be read as UTF-8 text".to_owned()));
        return;
    };
    let Some(yaml) = plans::frontmatter(&text) else {
        findings.push(gap(format!(
            "no frontmatter: start it with a `---` block, like its scaffold, {}",
            doc_type.scaffold()
        )));
        return;
    };
    let fields = match serde_saphyr::from_str::<Option<serde_json::Value>>(yaml) {
        Ok(None) => serde_json::Map::new(),
        Ok(Some(serde_json::Value::Object(fields))) => fields,
        Ok(Some(_)) => {
            findings.push(gap(
                "its frontmatter isn't a set of `key: value` fields".to_owned()
            ));
            return;
        }
        Err(err) => {
            findings.push(gap(format!("invalid YAML frontmatter: {err}")));
            return;
        }
    };
    // Valid YAML can still not fit the plan format (`repos: api`), and then the
    // plan's claims on worktrees are lost.
    if name == PLAN {
        let parsed = plans::parse(file_name.to_owned(), &text);
        if let Some(problem) = parsed.problem {
            findings.push(gap(problem));
            return;
        }
        // Work has started, so the scaffold's text is a gap, not a draft.
        if matches!(parsed.status(), "active" | "blocked") {
            let sections = plans::placeholder_sections(&text, plan_template);
            if !sections.is_empty() {
                findings.push(finding(
                    &path,
                    placeholder_message(parsed.status(), &sections, &path),
                ));
            }
        }
    }
    // A draft isn't written yet (plans are checked above, from `active` on).
    let status = fields.get("status").and_then(serde_json::Value::as_str);
    if name != PLAN && status != Some("draft") {
        unwritten(root, doc_type, &path, &text, findings);
    }
    if status == Some("accepted") && fields.get("owner").is_some_and(is_empty) {
        findings.push(finding(
            &path,
            "accepted, but `owner` is empty: say who made the call",
        ));
    }
    if let Some(declared) = fields.get("type").and_then(serde_json::Value::as_str)
        && declared != name
    {
        findings.push(gap(format!(
            "`type: {declared}`, but it's in {}/, where documents are of type {name}",
            doc_type.dir
        )));
    }
    for field in &doc_type.required {
        match fields.get(field) {
            None => findings.push(gap(format!("no `{field}` in its frontmatter"))),
            Some(value) if is_empty(value) => {
                findings.push(gap(format!("`{field}` is empty")));
            }
            Some(_) => {}
        }
    }
}

/// The message for an active plan that still has the scaffold's text.
pub fn placeholder_message(status: &str, sections: &[String], path: &str) -> String {
    format!(
        "{status}, but still has the template's text in {}; edit those sections in {path}",
        sections.join(", ")
    )
}

fn is_empty(value: &serde_json::Value) -> bool {
    match value {
        serde_json::Value::Null => true,
        serde_json::Value::String(text) => text.trim().is_empty(),
        serde_json::Value::Array(items) => items.is_empty(),
        serde_json::Value::Object(map) => map.is_empty(),
        _ => false,
    }
}

/// Sections of a document past its draft that still hold its scaffold's text: never
/// written.
fn unwritten(
    root: &Path,
    doc_type: &crate::doc_types::DocType,
    path: &str,
    text: &str,
    findings: &mut Vec<Finding>,
) {
    let Some(scaffold) = scaffold_text(root, doc_type) else {
        return;
    };
    let sections = plans::placeholder_sections(text, &scaffold);
    if !sections.is_empty() {
        findings.push(finding(
            path,
            format!(
                "still has its scaffold's text in {}; write those sections, or delete them",
                sections.join(", ")
            ),
        ));
    }
}

/// A type's scaffold, if it can be read (and isn't reached through a symlink).
fn scaffold_text(root: &Path, doc_type: &crate::doc_types::DocType) -> Option<String> {
    let scaffold = doc_type.scaffold();
    workspace::reject_symlinks(root, Path::new(&scaffold)).ok()?;
    fs::read_to_string(root.join(scaffold)).ok()
}

fn agents_size(root: &Path, findings: &mut Vec<Finding>) {
    if workspace::reject_symlinks(root, Path::new("AGENTS.md")).is_err() {
        return;
    }
    let Ok(text) = fs::read_to_string(root.join("AGENTS.md")) else {
        return;
    };
    let chars = text.chars().count();
    if chars > MAX_AGENTS_CHARS {
        findings.push(finding(
            "AGENTS.md",
            format!(
                "{chars} characters; agents read it in full at the start of every session, so \
                 keep it under {MAX_AGENTS_CHARS}: move reference material into notes/ and link to it"
            ),
        ));
    }
}

/// Relative links in AGENTS.md, README.md, and the Markdown files under notes/ that
/// point at nothing. Links into repos/ and worktrees/ aren't checked: those are local
/// clones, not part of the workspace repo.
fn links(root: &Path, findings: &mut Vec<Finding>) {
    let mut files = vec!["AGENTS.md".to_owned(), "README.md".to_owned()];
    if workspace::reject_symlinks(root, Path::new("notes")).is_ok() {
        markdown_under(root, Path::new("notes"), &mut files);
    }
    for relative in files {
        if workspace::reject_symlinks(root, Path::new(&relative)).is_err() {
            continue;
        }
        let Ok(text) = fs::read_to_string(root.join(&relative)) else {
            continue;
        };
        let dir = Path::new(&relative).parent().unwrap_or(Path::new(""));
        for target in link_targets(&text) {
            match resolve_link(dir, &target) {
                Link::Skip => {}
                Link::Outside => findings.push(finding(
                    &relative,
                    format!("the link to {target} points outside the workspace"),
                )),
                Link::Path(path) => {
                    // A link through a symlink isn't followed (the symlink itself is
                    // reported with the other files).
                    if workspace::reject_symlinks(root, &path).is_ok()
                        && fs::symlink_metadata(root.join(&path)).is_err()
                    {
                        findings.push(finding(
                            &relative,
                            format!("broken link: {target} doesn't exist"),
                        ));
                    }
                }
            }
        }
    }
}

/// Markdown files under `dir` (relative to `root`), not following symlinks, scaffolds
/// left out.
fn markdown_under(root: &Path, dir: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    let mut entries: Vec<_> = entries.filter_map(Result::ok).collect();
    entries.sort_by_key(fs::DirEntry::file_name);
    for entry in entries {
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        let path = dir.join(entry.file_name());
        if file_type.is_dir() {
            markdown_under(root, &path, files);
        } else if file_type.is_file()
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            && entry.file_name() != SCAFFOLD_FILE
        {
            files.push(slash(&path));
        }
    }
}

/// The targets of inline links (`[text](target)`, images too) and reference definitions
/// (`[label]: target`), outside code blocks and code spans.
fn link_targets(text: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut in_fence = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_fence = !in_fence;
            continue;
        }
        if in_fence || line.starts_with("    ") || line.starts_with('\t') {
            continue;
        }
        let line = without_code_spans(line);
        if let Some(target) = reference_definition(&line) {
            targets.push(target);
            continue;
        }
        let mut rest = line.as_str();
        while let Some(at) = rest.find("](") {
            rest = &rest[at + 2..];
            let mut depth = 0;
            let end = rest
                .char_indices()
                .find(|&(_, c)| {
                    match c {
                        '(' => depth += 1,
                        ')' if depth == 0 => return true,
                        ')' => depth -= 1,
                        _ => {}
                    }
                    false
                })
                .map_or(rest.len(), |(i, _)| i);
            let inner = rest[..end].trim();
            let target = if let Some(bracketed) = inner.strip_prefix('<') {
                bracketed.split('>').next().unwrap_or_default()
            } else {
                inner.split_whitespace().next().unwrap_or_default()
            };
            targets.push(target.to_owned());
            rest = &rest[end..];
        }
    }
    targets
}

/// The target of a reference definition, `[label]: target` with an optional quoted
/// title after it. Footnotes (`[^1]: text`) and other text that starts with a bracketed
/// label aren't definitions.
fn reference_definition(line: &str) -> Option<String> {
    let rest = line.trim_start().strip_prefix('[')?;
    let (label, after) = rest.split_once(']')?;
    let after = after.strip_prefix(':')?.trim_start();
    if label.is_empty() || label.starts_with('^') {
        return None;
    }
    let (target, title) = if let Some(bracketed) = after.strip_prefix('<') {
        let (target, title) = bracketed.split_once('>')?;
        (target, title)
    } else {
        after.split_once(char::is_whitespace).unwrap_or((after, ""))
    };
    let title = title.trim();
    let is_title = title.is_empty() || title.starts_with(['"', '\'', '(']);
    (!target.is_empty() && is_title).then(|| target.to_owned())
}

fn without_code_spans(line: &str) -> String {
    let mut out = String::new();
    for (i, part) in line.split('`').enumerate() {
        if i % 2 == 0 {
            out.push_str(part);
        }
    }
    out
}

enum Link {
    Skip,
    Outside,
    Path(PathBuf),
}

/// Where `target`, a link in a file in `dir`, points in the workspace.
fn resolve_link(dir: &Path, target: &str) -> Link {
    let target = target.split(['#', '?']).next().unwrap_or_default();
    let is_external = target.contains("://")
        || ["mailto:", "tel:", "data:", "javascript:"]
            .iter()
            .any(|scheme| target.to_ascii_lowercase().starts_with(scheme));
    if target.is_empty() || is_external || target.contains("{{") {
        return Link::Skip;
    }
    let target = target.replace("%20", " ");
    // A leading slash means the workspace root, as on code forges.
    let joined = match target.strip_prefix('/') {
        Some(from_root) => PathBuf::from(from_root),
        None => dir.join(&target),
    };
    let mut path = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::Normal(part) => path.push(part),
            Component::ParentDir => {
                if !path.pop() {
                    return Link::Outside;
                }
            }
            Component::CurDir => {}
            Component::RootDir | Component::Prefix(_) => return Link::Outside,
        }
    }
    let first = path
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned());
    if matches!(first.as_deref(), Some("repos" | "worktrees")) {
        return Link::Skip;
    }
    Link::Path(path)
}

/// Files git can see in the workspace (tracked, or untracked and not ignored): symlinks,
/// files that look like secrets, and large binaries outside assets/.
fn workspace_files(root: &Path, findings: &mut Vec<Finding>) {
    let files = if root.join(".git").exists() {
        match git::visible_files(root) {
            Ok(files) => files,
            Err(_) => return,
        }
    } else {
        let mut files = Vec::new();
        walk(root, Path::new(""), &mut files);
        files
    };
    for relative in files {
        // workbay's own copies of the template's files.
        if Path::new(&relative).starts_with(state::DIR_NAME) {
            continue;
        }
        let path = root.join(&relative);
        let Ok(metadata) = fs::symlink_metadata(&path) else {
            continue;
        };
        // A parent directory that's a symlink (swapped in after git listed the file).
        if let Some(parent) = Path::new(&relative).parent()
            && workspace::reject_symlinks(root, parent).is_err()
        {
            continue;
        }
        if metadata.file_type().is_symlink() {
            findings.push(finding(
                &relative,
                "a symlink: workbay doesn't follow symlinks in the workspace, and the link may \
                 not resolve on another machine",
            ));
            continue;
        }
        if looks_secret(&relative) {
            findings.push(finding(
                &relative,
                "looks like it holds secrets (by its name), and git can see it: move it out of \
                 the workspace, or add it to .gitignore; if it was committed, rotate what's in it",
            ));
        }
        let in_assets = Path::new(&relative).starts_with(ASSETS_DIR);
        if !in_assets
            && metadata.len() > LARGE_BINARY_BYTES
            && is_binary(&path)
            && git::attribute(root, &relative, "filter").is_none_or(|filter| filter != "lfs")
        {
            #[allow(clippy::cast_precision_loss, reason = "a rounded size for a message")]
            let megabytes = metadata.len() as f64 / (1024.0 * 1024.0);
            findings.push(finding(
                &relative,
                format!(
                    "a {megabytes:.1} MB binary file outside {ASSETS_DIR}/: binaries go in \
                     {ASSETS_DIR}/ (or Git LFS), so the workspace repo stays quick to clone"
                ),
            ));
        }
    }
}

/// A workspace without git: every file but .git/, repos/, and worktrees/.
fn walk(root: &Path, dir: &Path, files: &mut Vec<String>) {
    let Ok(entries) = fs::read_dir(root.join(dir)) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = dir.join(entry.file_name());
        if dir.as_os_str().is_empty()
            && matches!(
                entry.file_name().to_str(),
                Some(".git" | "repos" | "worktrees")
            )
        {
            continue;
        }
        match entry.file_type() {
            Ok(file_type) if file_type.is_dir() => walk(root, &path, files),
            Ok(_) => files.push(slash(&path)),
            Err(_) => {}
        }
    }
}

fn looks_secret(relative: &str) -> bool {
    let name = relative
        .rsplit('/')
        .next()
        .unwrap_or(relative)
        .to_ascii_lowercase();
    let env_file = name == ".env"
        || name.strip_prefix(".env.").is_some_and(|suffix| {
            !matches!(
                suffix,
                "example" | "sample" | "template" | "dist" | "defaults"
            )
        });
    let key_file = [".pem", ".key", ".p12", ".pfx", ".keystore", ".jks"]
        .iter()
        .any(|ext| name.ends_with(ext));
    let named = matches!(
        name.as_str(),
        "id_rsa" | "id_dsa" | "id_ecdsa" | "id_ed25519" | ".netrc" | ".pgpass" | "credentials.json"
    );
    env_file || key_file || named
}

/// Whether the file has a NUL byte in its first 8 KB, the way git tells binary files.
fn is_binary(path: &Path) -> bool {
    let mut head = [0; 8000];
    File::open(path)
        .and_then(|mut file| file.read(&mut head))
        .is_ok_and(|read| head[..read].contains(&0))
}

fn slash(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_targets_skip_code() {
        let text = "See [plan](plans/a.md) and ![img](<assets/my pic.png> \"title\").\n\
            `[not](a link)` here.\n\
            ```\n[also not](x.md)\n```\n\
            [ref]: ../README.md#top\n\
            [nested](a_(b).md)\n";
        assert_eq!(
            link_targets(text),
            vec![
                "plans/a.md",
                "assets/my pic.png",
                "../README.md#top",
                "a_(b).md"
            ]
        );
    }

    #[test]
    fn footnotes_and_text_in_brackets_arent_reference_links() {
        let text = "[^1]: Source was the vendor docs\n\
            [Note]: see [plan](plans/gone.md)\n\
            [ref]: <a b.md> \"Title\"\n";
        assert_eq!(link_targets(text), vec!["plans/gone.md", "a b.md"]);
    }

    #[test]
    fn findings_show_control_characters_escaped() {
        let shown = finding("notes/\u{1b}[31mx.md", "broken link: \u{7}").to_string();
        assert!(!shown.chars().any(char::is_control), "{shown:?}");
        assert!(shown.contains("\\u{1b}"), "{shown}");
    }

    #[test]
    fn links_resolve_in_the_workspace() {
        let at = |dir: &str, target: &str| match resolve_link(Path::new(dir), target) {
            Link::Skip => "skip".to_owned(),
            Link::Outside => "outside".to_owned(),
            Link::Path(path) => slash(&path),
        };
        assert_eq!(at("notes", "plans/a.md#step"), "notes/plans/a.md");
        assert_eq!(
            at("notes/plans", "../decisions/0001-x.md"),
            "notes/decisions/0001-x.md"
        );
        assert_eq!(at("notes", "/README.md"), "README.md");
        assert_eq!(at("notes", "../../etc/passwd"), "outside");
        assert_eq!(at("", "repos/api/README.md"), "skip");
        assert_eq!(at("", "https://example.com/x.md"), "skip");
        assert_eq!(at("", "#heading"), "skip");
        assert_eq!(at("", "MAILTO:a@b.c"), "skip");
        assert_eq!(at("notes", "my%20notes.md"), "notes/my notes.md");
    }

    #[test]
    fn secret_looking_names() {
        for name in [
            "notes/.env",
            "x/.env.local",
            "deploy.pem",
            "keys/id_ed25519",
            ".netrc",
        ] {
            assert!(looks_secret(name), "{name}");
        }
        for name in [
            ".env.example",
            "notes/env.md",
            "id_ed25519.pub",
            "keyboard.md",
        ] {
            assert!(!looks_secret(name), "{name}");
        }
    }
}
