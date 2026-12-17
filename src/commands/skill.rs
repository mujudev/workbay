//! `wb skill`: print or install the Agent Skill (agentskills.io) that teaches coding agents
//! to use wb. The source is skills/workbay/ in the repo, which `gh skill` and `npx skills`
//! also install from; the copy built into wb always matches the installed version.

use std::path::{Path, PathBuf};
use std::{env, fs};

use anyhow::{Context, Result};

use crate::cli::{SkillCommand, SkillInstallArgs, SkillTarget};
use crate::commands::help;
use crate::{ui, workspace};

pub const NAME: &str = "workbay";
pub const SKILL_MD: &str = include_str!("../../skills/workbay/SKILL.md");
pub const REFERENCE_PATH: &str = "references/commands.md";

pub fn run(command: &SkillCommand) -> Result<()> {
    match command {
        SkillCommand::Show => print!("{SKILL_MD}"),
        SkillCommand::Install(args) => install(args)?,
    }
    Ok(())
}

fn install(args: &SkillInstallArgs) -> Result<()> {
    let targets = if args.target.is_empty() {
        vec![SkillTarget::Claude, SkillTarget::Agents]
    } else {
        args.target.clone()
    };
    let project = if args.project {
        Some(env::current_dir()?)
    } else {
        None
    };
    for target in targets {
        let dir = match &project {
            Some(root) => {
                let relative = project_dir(target);
                // A repo can be someone else's, and a symlink in it could redirect the write.
                workspace::reject_symlinks(root, &relative.join("references"))?;
                root.join(relative)
            }
            None => user_dir(target)?,
        };
        write(&dir)?;
        ui::note(format_args!(
            "installed the {NAME} skill for {}",
            describe(target)
        ));
        println!("{}", dir.join("SKILL.md").display());
    }
    Ok(())
}

fn write(dir: &Path) -> Result<()> {
    for (relative, contents) in files() {
        let path = dir.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)
                .with_context(|| format!("couldn't create {}", parent.display()))?;
        }
        fs::write(&path, contents).with_context(|| format!("couldn't write {}", path.display()))?;
    }
    Ok(())
}

/// The skill's files, relative to its directory.
fn files() -> [(&'static str, String); 2] {
    [
        ("SKILL.md", SKILL_MD.to_owned()),
        (REFERENCE_PATH, help::reference()),
    ]
}

fn describe(target: SkillTarget) -> &'static str {
    match target {
        SkillTarget::Claude => "Claude Code",
        SkillTarget::Agents => "agents that read .agents/skills (Codex, Cursor, and others)",
    }
}

fn project_dir(target: SkillTarget) -> PathBuf {
    let base = match target {
        SkillTarget::Claude => ".claude",
        SkillTarget::Agents => ".agents",
    };
    Path::new(base).join("skills").join(NAME)
}

/// Where a target's skills live in your home directory. Claude Code moves `~/.claude` to
/// `$CLAUDE_CONFIG_DIR` when that's set.
fn user_dir(target: SkillTarget) -> Result<PathBuf> {
    if target == SkillTarget::Claude
        && let Some(dir) = env::var_os("CLAUDE_CONFIG_DIR").filter(|dir| !dir.is_empty())
    {
        return Ok(PathBuf::from(dir).join("skills").join(NAME));
    }
    let home = env::var_os("HOME").context("can't find your home directory: HOME isn't set")?;
    Ok(PathBuf::from(home).join(project_dir(target)))
}

/// An installed copy of the skill in your home directory.
pub struct Installed {
    pub target: &'static str,
    pub dir: PathBuf,
    pub current: bool,
}

/// The skills `wb skill install` would manage in your home directory, and whether each
/// matches this version of wb.
pub fn installed() -> Vec<Installed> {
    [SkillTarget::Claude, SkillTarget::Agents]
        .into_iter()
        .filter_map(|target| {
            let dir = user_dir(target).ok()?;
            let skill = fs::read_to_string(dir.join("SKILL.md")).ok()?;
            let reference = fs::read_to_string(dir.join(REFERENCE_PATH)).unwrap_or_default();
            Some(Installed {
                target: describe(target),
                current: skill == SKILL_MD && reference == help::reference(),
                dir,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde::Deserialize;

    use super::*;

    /// The fields the Agent Skills spec requires, with its limits (agentskills.io/specification).
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Frontmatter {
        name: String,
        description: String,
    }

    #[test]
    fn skill_follows_the_agent_skills_spec() {
        let rest = SKILL_MD.strip_prefix("---\n").expect("frontmatter first");
        let (yaml, body) = rest.split_once("\n---\n").expect("closed frontmatter");
        let frontmatter: Frontmatter = serde_saphyr::from_str(yaml).unwrap();
        assert_eq!(frontmatter.name, NAME, "name must match the directory");
        assert!(frontmatter.name.len() <= 64);
        assert!(
            frontmatter
                .name
                .chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        );
        assert!((1..=1024).contains(&frontmatter.description.len()));
        assert!(body.lines().count() < 500, "keep SKILL.md under 500 lines");
        assert!(body.contains(REFERENCE_PATH));
    }
}
