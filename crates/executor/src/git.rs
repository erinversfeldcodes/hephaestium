//! How the executor starts git: one home for the command, the identity a commit is made under,
//! and the ways its answer is read, so that each place that asks git something asks it the same
//! way.

use std::cell::RefCell;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

use heph::process::{Ended, Tick, execute, execute_with_tail};

use crate::run::say;

/// How long a git command may take, which cloning and checking out is what needs.
const TIMEOUT: Duration = Duration::from_secs(600);

/// What git is told, ahead of a command that makes a commit or a merge, so that it has an
/// identity of its own and nothing depends on the checkout's configuration.
pub const IDENTITY: [&str; 6] = [
    "-c",
    "user.name=Hephaestium",
    "-c",
    "user.email=hephaestium@users.noreply.invalid",
    "-c",
    "commit.gpgsign=false",
];

/// The command line of git with `args`.
#[must_use]
pub fn argv(args: &[&str]) -> Vec<String> {
    std::iter::once("git")
        .chain(args.iter().copied())
        .map(str::to_owned)
        .collect()
}

/// Git, to be run in `directory`, for the commands that are read or fed as they run.
#[must_use]
pub fn command_in(directory: &Path) -> Command {
    let mut command = Command::new("git");
    command.current_dir(directory);
    command
}

/// Arguments for a git command that makes a commit or a merge, under the identity of the
/// executor.
#[must_use]
pub fn with_identity<'a>(args: &[&'a str]) -> Vec<&'a str> {
    IDENTITY.into_iter().chain(args.iter().copied()).collect()
}

/// The exit code of a git command, for one whose failure is an answer.
///
/// # Errors
///
/// Why git could not be run.
pub fn exit_code(args: &[&str], directory: &Path) -> Result<i32, String> {
    match execute(&argv(args), directory, TIMEOUT, true, say) {
        Ok((Ended::Exited(code), _)) => Ok(code),
        _ => Err(format!("git {} could not be run", args.join(" "))),
    }
}

/// What a git command wrote to standard output.
///
/// # Errors
///
/// That git failed, or could not be run.
pub fn output(args: &[&str], directory: &Path) -> Result<String, String> {
    match execute(&argv(args), directory, TIMEOUT, true, say) {
        Ok((Ended::Exited(0), Some(bytes))) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => Err(format!("git {} failed", args.join(" "))),
    }
}

/// The commit the directory is at.
///
/// # Errors
///
/// That git could not say.
pub fn head(directory: &Path) -> Result<String, String> {
    output(&["rev-parse", "HEAD"], directory).map(|text| text.trim().to_owned())
}

/// The files the workspace differs from the base commit by: those changed and
/// those new, and not those git ignores.
///
/// # Errors
///
/// That git could not say.
pub fn changed_files(workspace: &Path, base: &str) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    for args in [
        vec!["diff", "--name-only", "-z", base],
        vec!["ls-files", "--others", "--exclude-standard", "-z"],
    ] {
        match execute(&argv(&args), workspace, TIMEOUT, true, say) {
            Ok((Ended::Exited(0), Some(bytes))) => changed.extend(
                bytes
                    .split(|b| *b == 0)
                    .filter(|name| !name.is_empty())
                    .map(|name| String::from_utf8_lossy(name).into_owned()),
            ),
            _ => return Err("could not find what the agent changed in the workspace".to_owned()),
        }
    }
    Ok(changed)
}

/// Every file the head differs from `base` by, as committed: those added, changed and deleted,
/// with a rename given as the old name and the new one (git is told not to detect renames, so a
/// move is never one name).
///
/// # Errors
///
/// That git could not say.
pub fn touched_files(workspace: &Path, base: &str) -> Result<Vec<String>, String> {
    let args = ["diff", "--name-only", "-z", "--no-renames", base, "HEAD"];
    match execute(&argv(&args), workspace, TIMEOUT, true, say) {
        Ok((Ended::Exited(0), Some(bytes))) => Ok(bytes
            .split(|b| *b == 0)
            .filter(|name| !name.is_empty())
            .map(|name| String::from_utf8_lossy(name).into_owned())
            .collect()),
        _ => Err("could not find what the change touches".to_owned()),
    }
}

/// Run a git command that changes the workspace, and say `what` it was for when it fails.
///
/// # Errors
///
/// `what`, and how git failed.
pub fn run(args: &[&str], directory: &Path, what: &str) -> Result<(), String> {
    run_ticking(args, directory, what, None)
}

/// [`run`], calling `tick` at its interval for as long as the command runs, for one that can
/// take long enough to be taken for a run that went silent.
///
/// # Errors
///
/// `what`, and how git failed.
pub fn run_ticking(
    args: &[&str],
    directory: &Path,
    what: &str,
    tick: Option<Tick<'_>>,
) -> Result<(), String> {
    let said = RefCell::new(String::new());
    match execute_with_tail(
        &argv(args),
        directory,
        TIMEOUT,
        false,
        &[],
        |message| {
            say(message);
            message.clone_into(&mut said.borrow_mut());
        },
        None,
        tick,
    ) {
        Ok((Ended::Exited(0), _)) => Ok(()),
        Ok((Ended::Exited(code), _)) => Err(format!("{what}: git exited with code {code}")),
        Ok((Ended::TimedOut, _)) => Err(format!("{what}: git timed out")),
        Ok((Ended::Cancelled, _)) => Err(format!("{what}: cancelled")),
        Ok((Ended::NotRun(_), _)) => Err(format!(
            "{what}: git could not be started: {}",
            said.into_inner()
        )),
        Err(error) => Err(format!("{what}: {error}")),
    }
}
