//! Shared helpers for integration tests: an isolated environment per test, so tests
//! never read your real config, git identity, or GitHub login, and never touch the
//! network. Tests assume a Unix system (workbay doesn't support Windows yet).

#![allow(
    dead_code,
    reason = "each test file uses a different subset of these helpers"
)]

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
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
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::write(
            root.join("gitconfig"),
            "[user]\n\tname = Test\n\temail = test@example.com\n\
             [init]\n\tdefaultBranch = main\n\
             [advice]\n\tdetachedHead = false\n",
        )
        .unwrap();
        Self { tmp }
    }

    pub fn path(&self) -> PathBuf {
        fs::canonicalize(self.tmp.path()).unwrap()
    }

    pub fn config_dir(&self) -> PathBuf {
        self.path().join("config")
    }

    /// Writes the user config file `wb` reads.
    pub fn write_config(&self, text: &str) {
        fs::write(self.config_dir().join("config.toml"), text).unwrap();
    }

    /// `wb` running in `dir` with only the environment the test sets up.
    pub fn wb(&self, dir: &Path) -> assert_cmd::Command {
        let mut cmd = assert_cmd::Command::new(env!("CARGO_BIN_EXE_wb"));
        cmd.current_dir(dir);
        self.isolate(cmd.env_clear());
        cmd
    }

    /// Runs `wb args` in `dir` and returns its stdout. Panics, showing stderr, if it fails.
    pub fn stdout(&self, dir: &Path, args: &[&str]) -> String {
        let output = self.wb(dir).args(args).output().unwrap();
        assert!(
            output.status.success(),
            "wb {args:?} failed: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    /// Runs `wb args` in `dir` and parses its stdout as JSON. Panics if it fails.
    pub fn json(&self, dir: &Path, args: &[&str]) -> serde_json::Value {
        let stdout = self.stdout(dir, args);
        serde_json::from_str(&stdout).unwrap_or_else(|err| panic!("{err}: {stdout}"))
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

    /// A workspace called `demo`, made with `wb init demo <init_args>`, with `upstream`
    /// cloned into it (as `app` for `app.git`). Returns its root.
    pub fn workspace_with_repo(&self, upstream: &Path, init_args: &[&str]) -> PathBuf {
        let mut args = vec!["init", "demo"];
        args.extend(init_args);
        self.wb(&self.path()).args(&args).assert().success();
        let root = self.path().join("demo");
        self.wb(&root)
            .args(["repo", "add", upstream.to_str().unwrap()])
            .assert()
            .success();
        root
    }

    /// Writes a template of yours called `name`: `template.toml` with `spec`, and `files`
    /// (path inside the template, contents). Returns its directory.
    pub fn template(&self, name: &str, spec: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = self.config_dir().join("templates").join(name);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("template.toml"), spec).unwrap();
        for (path, contents) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, contents).unwrap();
        }
        dir
    }

    /// Writes an executable shell script called `name` to the test's `bin` directory,
    /// which is first on `PATH`, and returns its path.
    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.path().join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    /// A fake GitHub CLI, installed as `gh` on `PATH`. Point `wb` at it with
    /// `.env("WORKBAY_GH", &gh)`; without that, `wb` finds no gh at all. It appends each
    /// call's arguments to [`Env::gh_log`], and:
    ///
    /// - answers the batched pull request query with `pull_requests`: branch name to an
    ///   answer like `#7 OPEN` or `#8 MERGED <sha>`; other branches have none;
    /// - is logged in as `octo`;
    /// - `repo create <owner>/<name> --source <dir> ...` creates a bare repo under
    ///   `<scratch>/github/`, adds it as `origin` of `<dir>`, and pushes;
    /// - `pr view` prints `$FAKE_PR_URL`, or fails when it's unset;
    /// - `browse` prints its arguments and working directory.
    pub fn fake_gh(&self, pull_requests: &[(&str, &str)]) -> PathBuf {
        let mut cases = String::new();
        for (branch, answer) in pull_requests {
            let _ = writeln!(
                cases,
                "      b[0-9]*={branch}) echo \"${{arg%%=*}} {answer}\" ;;"
            );
        }
        let root = self.path();
        self.script(
            "gh",
            &format!(
                "echo \"$*\" >> '{log}'\n\
                 case \"$1 $2\" in\n\
                 '--version '*|'auth status') exit 0 ;;\n\
                 'api user') echo octo ;;\n\
                 'api graphql')\n\
                   for arg in \"$@\"; do\n\
                     case \"$arg\" in\n\
                 {cases}\
                       b[0-9]*=*) echo \"${{arg%%=*}} -\" ;;\n\
                     esac\n\
                   done ;;\n\
                 'repo create')\n\
                   name=$3; shift 3\n\
                   while [ $# -gt 0 ]; do\n\
                     [ \"$1\" = --source ] && source=$2\n\
                     shift\n\
                   done\n\
                   bare='{github}'/$name.git\n\
                   git init -q --bare \"$bare\" &&\n\
                     git -C \"$source\" remote add origin \"$bare\" &&\n\
                     git -C \"$source\" push -q -u origin HEAD ;;\n\
                 'pr view') [ -n \"${{FAKE_PR_URL:-}}\" ] || exit 1; echo \"$FAKE_PR_URL\" ;;\n\
                 browse*) echo \"gh $* in $(pwd -P)\" ;;\n\
                 *) echo \"fake gh doesn't support: $*\" >&2; exit 1 ;;\n\
                 esac\n",
                log = self.gh_log().display(),
                github = root.join("github").display(),
            ),
        )
    }

    /// Where [`Env::fake_gh`] logs its calls, one line of arguments per call.
    pub fn gh_log(&self) -> PathBuf {
        self.path().join("gh-calls.log")
    }

    /// The `PATH` tests run with: the test's `bin` directory, then yours (for git and sh).
    pub fn search_path(&self) -> String {
        format!(
            "{}:{}",
            self.path().join("bin").display(),
            std::env::var("PATH").unwrap()
        )
    }

    fn isolate(&self, cmd: &mut assert_cmd::Command) {
        for (key, value) in self.vars() {
            cmd.env(key, value);
        }
    }

    pub fn vars(&self) -> Vec<(&'static str, String)> {
        let root = self.path();
        vec![
            ("PATH", self.search_path()),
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

pub fn read(path: &Path) -> String {
    fs::read_to_string(path).unwrap_or_else(|err| panic!("couldn't read {}: {err}", path.display()))
}
