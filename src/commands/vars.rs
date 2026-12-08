//! Template variables shared by `wb init` and `wb upgrade`.

use std::collections::BTreeMap;

use anyhow::{Context, Result, bail};

use crate::config;

pub fn apply_overrides(
    vars: &mut BTreeMap<String, toml::Value>,
    overrides: &[String],
) -> Result<()> {
    for item in overrides {
        let Some((key, value)) = item.split_once('=') else {
            bail!("--var needs KEY=VALUE, got '{item}'");
        };
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            bail!("--var key '{key}' must be letters, digits, and underscores");
        }
        if key == "layers" || key == "workbay_version" {
            bail!("--var can't set '{key}'; workbay provides it");
        }
        vars.insert(key.to_owned(), toml::Value::from(value));
    }
    Ok(())
}

/// `name` and `branch_prefix` end up in paths, branch names, and JSON, so they're checked
/// wherever they come from: the config, the command line, or a workspace's state.toml.
pub fn validate_builtin(vars: &BTreeMap<String, toml::Value>) -> Result<()> {
    if let Some(name) = vars.get("name") {
        let name = name
            .as_str()
            .context("the `name` variable must be a string")?;
        validate_name("workspace", name)?;
    }
    if let Some(prefix) = vars.get("branch_prefix") {
        let prefix = prefix
            .as_str()
            .context("the `branch_prefix` variable must be a string")?;
        config::validate_branch_prefix(prefix)?;
    }
    Ok(())
}

pub fn validate_name(kind: &str, name: &str) -> Result<()> {
    let mut chars = name.chars();
    let valid_start = chars.next().is_some_and(|c| c.is_ascii_alphanumeric());
    let valid_rest = chars.all(|c| c.is_ascii_alphanumeric() || "._-".contains(c));
    if !valid_start || !valid_rest {
        bail!(
            "{kind} name '{name}' must be letters, digits, '.', '_' or '-', starting with a \
             letter or digit"
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overrides_parse_key_value_pairs() {
        let mut vars = BTreeMap::new();
        apply_overrides(
            &mut vars,
            &["team=platform".to_owned(), "empty=".to_owned()],
        )
        .unwrap();
        assert_eq!(vars["team"].as_str(), Some("platform"));
        assert_eq!(vars["empty"].as_str(), Some(""));
        assert!(apply_overrides(&mut vars, &["novalue".to_owned()]).is_err());
        assert!(apply_overrides(&mut vars, &["bad key=x".to_owned()]).is_err());
        assert!(apply_overrides(&mut vars, &["layers=x".to_owned()]).is_err());
    }

    #[test]
    fn names() {
        for good in ["a", "my-project", "v1.2_x"] {
            assert!(validate_name("workspace", good).is_ok(), "{good}");
        }
        for bad in ["", "-x", ".hidden", "a/b", "a b"] {
            assert!(validate_name("workspace", bad).is_err(), "{bad}");
        }
    }
}
