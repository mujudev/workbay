//! Shared helpers for integration tests: an isolated environment per test, so tests
//! never read your real config, git identity, or GitHub login, and never touch the
//! network.

#![allow(
    dead_code,
    reason = "each test file uses a different subset of these helpers"
)]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

/// A temporary home, config, and git setup for one test.
pub struct Env {
    tmp: TempDir,
}

impl Env {
    pub fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        // Canonical path, so it matches what git reports (macOS's /var is a symlink).
        let root = fs::canonicalize(tmp.path()).unwrap();
        fs::create_dir_all(root.join("home")).unwrap();
        fs::create_dir_all(root.join("config")).unwrap();
        fs::write(
            root.join("gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.com\n\
             [init]\n\tdefaultBranch = main\n\
             [advice]\n\tdetachedHead = false\n",
        )
        .unwrap();
        Self { tmp }
    }

    /// The test's scratch directory.
    pub fn path(&self) -> PathBuf {
        fs::canonicalize(self.tmp.path()).unwrap()
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path().join("config")
    }

    /// `wb` running in `dir` with only the environment the test sets up.
    pub fn wb(&self, dir: &Path) -> assert_cmd::Command {
        let mut cmd = assert_cmd::Command::new(env!("CARGO_BIN_EXE_wb"));
        cmd.current_dir(dir);
        self.isolate(cmd.env_clear());
        cmd
    }

    /// Runs git in `dir` and returns its stdout. Panics if git fails.
    pub fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut cmd = Command::new("git");
        cmd.current_dir(dir).args(args).env_clear();
        for (key, value) in self.vars() {
            cmd.env(key, value);
        }
        let out = cmd.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    /// A bare repo at `<scratch>/<name>.git` with one commit on main, a `.gitignore` that
    /// ignores `.env`, and a `feature/x` branch. Returns its path.
    pub fn upstream(&self, name: &str) -> PathBuf {
        let source = self.path().join(format!("{name}-src"));
        fs::create_dir_all(&source).unwrap();
        self.git(&source, &["init", "-q"]);
        fs::write(source.join("README.md"), "hello\n").unwrap();
        fs::write(source.join(".gitignore"), ".env\n").unwrap();
        self.git(&source, &["add", "README.md", ".gitignore"]);
        self.git(&source, &["commit", "-qm", "init"]);
        self.git(&source, &["branch", "feature/x"]);
        let bare = self.path().join(format!("{name}.git"));
        self.git(
            self.path().as_path(),
            &[
                "clone",
                "-q",
                "--bare",
                source.to_str().unwrap(),
                bare.to_str().unwrap(),
            ],
        );
        bare
    }

    /// Creates a workspace called `name` in the scratch directory and returns its root.
    pub fn workspace(&self, name: &str) -> PathBuf {
        self.wb(&self.path())
            .args(["init", name])
            .assert()
            .success();
        self.path().join(name)
    }

    fn isolate(&self, cmd: &mut assert_cmd::Command) {
        for (key, value) in self.vars() {
            cmd.env(key, value);
        }
    }

    fn vars(&self) -> Vec<(&'static str, String)> {
        let root = self.path();
        vec![
            ("PATH", std::env::var("PATH").unwrap()),
            ("HOME", root.join("home").display().to_string()),
            (
                "WORKBAY_CONFIG",
                root.join("config/config.toml").display().to_string(),
            ),
            ("WORKBAY_BRANCH_PREFIX", "tester".to_owned()),
            ("WORKBAY_GH", root.join("no-gh").display().to_string()),
            (
                "GIT_CONFIG_GLOBAL",
                root.join("gitconfig").display().to_string(),
            ),
            ("GIT_CONFIG_NOSYSTEM", "1".to_owned()),
            ("NO_COLOR", "1".to_owned()),
        ]
    }
}

/// Reads a file to a string.
pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("couldn't read {}: {err}", path.display()))
}
