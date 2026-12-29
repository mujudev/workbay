//! `workbay.toml`, the workspace manifest. It marks the workspace root and lists the
//! repos the workspace uses. workbay edits it in place, keeping your comments.

use std::fs;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use toml_edit::{ArrayOfTables, DocumentMut, Item, Table};

use crate::commands::vars;

pub const FILE_NAME: &str = "workbay.toml";

#[derive(Clone, Debug, Deserialize)]
pub struct Manifest {
    pub workspace: WorkspaceTable,
    #[serde(default, rename = "repo")]
    pub repos: Vec<Repo>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WorkspaceTable {
    pub name: String,
    #[serde(default = "default_template")]
    pub template: String,
    /// Template layers to render; `None` means the template's defaults.
    pub layers: Option<Vec<String>>,
}

fn default_template() -> String {
    "default".to_owned()
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Repo {
    pub name: String,
    /// Empty for a repo with no remote yet (`wb repo new`).
    #[serde(default)]
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub default_branch: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub why: String,
}

impl Manifest {
    pub fn load(path: &Path) -> Result<Self> {
        let text = fs::read_to_string(path)
            .with_context(|| format!("couldn't read {}", path.display()))?;
        let manifest: Self = toml::from_str(&text)
            .with_context(|| format!("invalid workspace manifest {}", path.display()))?;
        manifest
            .validate()
            .with_context(|| format!("invalid workspace manifest {}", path.display()))?;
        Ok(manifest)
    }

    /// A workspace can come from someone else's repo, so its manifest is untrusted input:
    /// names become paths under repos/, and URLs become `git clone` arguments.
    fn validate(&self) -> Result<()> {
        for repo in &self.repos {
            vars::validate_name("repo", &repo.name)?;
            if repo.url.starts_with('-') {
                bail!(
                    "the url of repo '{}' starts with '-', so git would read it as an option",
                    repo.name
                );
            }
        }
        Ok(())
    }

    pub fn repo(&self, name: &str) -> Option<&Repo> {
        self.repos.iter().find(|repo| repo.name == name)
    }
}

pub fn create(path: &Path, name: &str, template: &str, layers: &[String]) -> Result<()> {
    let layer_list: Vec<String> = layers.iter().map(|l| quote(l)).collect();
    let text = format!(
        "# workbay workspace manifest: https://github.com/mujudev/workbay\n\
         #\n\
         # `wb repo add` and `wb repo rm` edit the [[repo]] list and keep your comments.\n\
         # `wb sync` clones anything listed here that's missing.\n\
         \n\
         [workspace]\n\
         name = {}\n\
         template = {}\n\
         # Template layers to render. Change the list, then run `wb upgrade`.\n\
         layers = [{}]\n",
        quote(name),
        quote(template),
        layer_list.join(", "),
    );
    fs::write(path, text).with_context(|| format!("couldn't write {}", path.display()))
}

pub fn upsert_repo(path: &Path, repo: &Repo) -> Result<()> {
    let mut doc = read_document(path)?;
    let list = repo_list(&mut doc)?;
    let existing = list
        .iter_mut()
        .find(|table| table_name(table) == Some(repo.name.as_str()));
    if let Some(table) = existing {
        fill_table(table, repo);
    } else {
        let mut table = Table::new();
        fill_table(&mut table, repo);
        list.push(table);
    }
    write_document(path, &doc)
}

pub fn remove_repo(path: &Path, name: &str) -> Result<bool> {
    let mut doc = read_document(path)?;
    let list = repo_list(&mut doc)?;
    let before = list.len();
    list.retain(|table| table_name(table) != Some(name));
    let removed = list.len() != before;
    if removed {
        write_document(path, &doc)?;
    }
    Ok(removed)
}

fn read_document(path: &Path) -> Result<DocumentMut> {
    let text =
        fs::read_to_string(path).with_context(|| format!("couldn't read {}", path.display()))?;
    text.parse()
        .with_context(|| format!("invalid workspace manifest {}", path.display()))
}

fn write_document(path: &Path, doc: &DocumentMut) -> Result<()> {
    fs::write(path, doc.to_string()).with_context(|| format!("couldn't write {}", path.display()))
}

fn repo_list(doc: &mut DocumentMut) -> Result<&mut ArrayOfTables> {
    doc.entry("repo")
        .or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()))
        .as_array_of_tables_mut()
        .context("`repo` in workbay.toml must be a list of [[repo]] tables")
}

fn table_name(table: &Table) -> Option<&str> {
    table.get("name").and_then(Item::as_str)
}

fn fill_table(table: &mut Table, repo: &Repo) {
    table["name"] = toml_edit::value(repo.name.as_str());
    table["url"] = toml_edit::value(repo.url.as_str());
    // An empty URL reads like a mistake without a word on what it means.
    if repo.url.is_empty()
        && let Some(url) = table["url"].as_value_mut()
    {
        url.decor_mut().set_suffix(format!(
            " # no remote yet: `wb repo add <url> --name {}` connects it",
            repo.name
        ));
    }
    if repo.default_branch.is_empty() {
        table.remove("default_branch");
    } else {
        table["default_branch"] = toml_edit::value(repo.default_branch.as_str());
    }
    if repo.why.is_empty() {
        table.remove("why");
    } else {
        table["why"] = toml_edit::value(repo.why.as_str());
    }
}

/// A TOML string literal for `text`.
fn quote(text: &str) -> String {
    toml_edit::Value::from(text).to_string().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(name: &str, why: &str) -> Repo {
        Repo {
            name: name.to_owned(),
            url: format!("https://example.com/{name}.git"),
            default_branch: "main".to_owned(),
            why: why.to_owned(),
        }
    }

    #[test]
    fn create_then_edit_keeps_comments() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(FILE_NAME);
        create(&path, "demo", "default", &["claude".to_owned()]).unwrap();
        fs::write(
            &path,
            format!("{}# my own note\n", fs::read_to_string(&path).unwrap()),
        )
        .unwrap();

        upsert_repo(&path, &repo("app", "")).unwrap();
        upsert_repo(&path, &repo("lib", "shared code")).unwrap();
        upsert_repo(&path, &repo("app", "the product")).unwrap();

        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("# my own note"), "{text}");
        assert!(text.contains("# Template layers to render."), "{text}");
        let manifest = Manifest::load(&path).unwrap();
        assert_eq!(manifest.workspace.name, "demo");
        assert_eq!(manifest.workspace.layers, Some(vec!["claude".to_owned()]));
        let names: Vec<&str> = manifest.repos.iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, vec!["app", "lib"]);
        assert_eq!(manifest.repo("app").unwrap().why, "the product");

        assert!(remove_repo(&path, "app").unwrap());
        assert!(!remove_repo(&path, "app").unwrap());
        assert_eq!(Manifest::load(&path).unwrap().repos.len(), 1);
    }

    #[test]
    fn quotes_strings_safely() {
        assert_eq!(quote("plain"), "\"plain\"");
        assert_eq!(quote("say \"hi\""), "'say \"hi\"'");
    }
}
