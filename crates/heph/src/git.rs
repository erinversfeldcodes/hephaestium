//! Running `git` for the parts of `heph` that read or build a repository, with one way of saying
//! what went wrong: the command and what git said on its standard error.

use std::ffi::OsStr;
use std::path::Path;
use std::process::Command;

/// What git printed on standard output, from `directory`.
///
/// # Errors
///
/// Returns that git could not be run, or the command and what git said when it failed.
pub fn output(directory: &Path, args: &[&str]) -> Result<String, String> {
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
) -> Result<String, String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(args)
        .envs(environment.iter().copied())
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if output.status.success() {
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    } else {
        Err(format!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
}

/// Run git from `directory` for what it does, and not for what it prints.
///
/// # Errors
///
/// As for [`output`].
pub fn run(directory: &Path, args: &[&str]) -> Result<(), String> {
    output(directory, args).map(|_| ())
}

/// Clone `from` into `to` with these options (`-q` is always given).
///
/// # Errors
///
/// Returns that git could not be run, or what it said when the clone failed.
pub fn clone(from: impl AsRef<OsStr>, to: &Path, options: &[&str]) -> Result<(), String> {
    let output = Command::new("git")
        .args(["clone", "-q"])
        .args(options)
        .arg(from)
        .arg(to)
        .output()
        .map_err(|e| format!("git could not be run: {e}"))?;
    if output.status.success() {
        Ok(())
    } else {
        Err(format!(
            "git clone: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ))
    }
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
        assert!(failed.starts_with("git no-such-subcommand: "), "{failed}");

        let missing = output(Path::new("/nonexistent-directory-for-git"), &["status"])
            .expect_err("no such directory");
        assert!(
            missing.starts_with("git status: ") || missing.contains("git could not"),
            "{missing}"
        );
    }
}
