//! Running `git` for the parts of `heph` that read or build a repository, with one way of saying
//! what went wrong: the command and what git said on its standard error.

use std::ffi::OsStr;
use std::fmt;
use std::path::Path;
use std::process::{Command, Output};

/// Why a git command gave nothing.
#[derive(Debug)]
pub enum GitError {
    /// Git could not be run at all: it is not there, or the directory is not.
    NotRun(std::io::Error),
    /// Git ran and refused, and said why.
    Failed {
        /// What it was asked: the subcommand, and not the rest, which may name a repository with a
        /// password in its address.
        asked: String,
        /// What it wrote on its standard error.
        said: String,
    },
}

impl fmt::Display for GitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRun(error) => write!(f, "git could not be run: {error}"),
            Self::Failed { asked, said } => write!(f, "git {asked}: {said}"),
        }
    }
}

impl std::error::Error for GitError {}

impl From<GitError> for String {
    fn from(error: GitError) -> Self {
        error.to_string()
    }
}

/// What a finished command wrote on its standard output as text, or why it failed.
fn stdout_of(output: &Output, asked: &str) -> Result<String, GitError> {
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(GitError::Failed {
            asked: asked.to_owned(),
            said: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        })
    }
}

/// What git printed on standard output, from `directory`.
///
/// # Errors
///
/// Returns that git could not be run, or the command and what git said when it failed.
pub fn output(directory: &Path, args: &[&str]) -> Result<String, GitError> {
    output_with(directory, args, &[])
}

/// [`output`], with these variables set in git's environment.
///
/// # Errors
///
/// As for [`output`].
pub fn output_with(
    directory: &Path,
    args: &[&str],
    environment: &[(&str, &str)],
) -> Result<String, GitError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .envs(environment.iter().copied())
        .output()
        .map_err(GitError::NotRun)?;
    stdout_of(&output, &subcommand(args))
}

/// The subcommand among the arguments: the first word that is not an option or an option's value.
fn subcommand(args: &[&str]) -> String {
    let mut rest = args.iter();
    while let Some(word) = rest.next() {
        match *word {
            "-c" | "-C" => {
                rest.next();
            }
            flag if flag.starts_with('-') => {}
            other => return other.to_owned(),
        }
    }
    String::new()
}

/// Run git from `directory` for what it does, and not for what it prints.
///
/// # Errors
///
/// As for [`output`].
pub fn run(directory: &Path, args: &[&str]) -> Result<(), GitError> {
    output(directory, args).map(|_| ())
}

/// Clone `from` into `to` with these options (`-q` is always given).
///
/// # Errors
///
/// Returns that git could not be run, or what it said when the clone failed.
pub fn clone(from: impl AsRef<OsStr>, to: &Path, options: &[&str]) -> Result<(), GitError> {
    let output = Command::new("git")
        .args(["clone", "-q"])
        .args(options)
        .arg(from)
        .arg(to)
        .output()
        .map_err(GitError::NotRun)?;
    stdout_of(&output, "clone").map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_git_prints_comes_back_and_what_it_says_when_it_fails_names_the_command() {
        let here = Path::new(env!("CARGO_MANIFEST_DIR"));
        let top = output(here, &["rev-parse", "--is-inside-work-tree"]).expect("a work tree");
        assert_eq!(top.trim(), "true");

        let failed = run(here, &["no-such-subcommand"]).expect_err("not a command");
        assert!(
            matches!(&failed, GitError::Failed { asked, .. } if asked == "no-such-subcommand"),
            "{failed}"
        );
        assert!(
            failed.to_string().starts_with("git no-such-subcommand: "),
            "{failed}"
        );
    }

    #[test]
    fn a_failure_names_the_subcommand_and_not_the_address_it_was_given() {
        assert_eq!(
            subcommand(&[
                "-c",
                "advice.detachedHead=false",
                "clone",
                "--quiet",
                "--",
                "https://user:secret@host/x"
            ]),
            "clone"
        );
        assert_eq!(subcommand(&["rev-parse", "HEAD"]), "rev-parse");
        assert_eq!(subcommand(&[]), "");
    }

    #[test]
    fn a_directory_that_is_not_there_is_a_refusal_by_git_naming_the_command() {
        let missing = output(Path::new("/nonexistent-directory-for-git"), &["status"])
            .expect_err("no such directory");
        assert!(
            matches!(&missing, GitError::Failed { asked, .. } if asked == "status"),
            "{missing}"
        );
    }
}
