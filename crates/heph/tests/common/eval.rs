//! What the evaluation tests share: a tiny fixture git repository with commits made on dates
//! the test chooses, so that a history cut by date is the same on every machine.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::Scratch;

/// Run git in `directory`, with an identity and dates that do not depend on the machine, and
/// return its standard output trimmed.
pub fn git(directory: &Path, args: &[&str], date: &str) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .env("GIT_AUTHOR_NAME", "fixture")
        .env("GIT_AUTHOR_EMAIL", "fixture@example.invalid")
        .env("GIT_COMMITTER_NAME", "fixture")
        .env("GIT_COMMITTER_EMAIL", "fixture@example.invalid")
        .env("GIT_AUTHOR_DATE", date)
        .env("GIT_COMMITTER_DATE", date)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_SYSTEM", "/dev/null")
        .output()
        .expect("git to run");
    assert!(
        output.status.success(),
        "git {args:?} failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

/// A git repository the test builds up commit by commit.
pub struct Repo {
    pub path: PathBuf,
}

impl Repo {
    pub fn new(scratch: &Scratch, name: &str) -> Self {
        let path = scratch.0.join(name);
        std::fs::create_dir_all(&path).expect("a directory");
        git(&path, &["init", "-q", "-b", "main"], "2026-01-01T00:00:00Z");
        Self { path }
    }

    /// Write the files, commit them with `message` at `date`, and return the commit.
    pub fn commit(&self, files: &[(&str, &str)], message: &str, date: &str) -> String {
        for (relative, text) in files {
            let file = self.path.join(relative);
            std::fs::create_dir_all(file.parent().expect("a parent")).expect("a directory");
            std::fs::write(&file, text).expect("a file");
        }
        git(&self.path, &["add", "-A"], date);
        git(&self.path, &["commit", "-q", "-m", message], date);
        git(&self.path, &["rev-parse", "HEAD"], date)
    }

    pub fn head(&self) -> String {
        git(&self.path, &["rev-parse", "HEAD"], "2026-01-01T00:00:00Z")
    }
}
