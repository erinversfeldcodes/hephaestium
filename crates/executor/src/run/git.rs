//! The git commands a run makes in its workspace.

use std::cell::RefCell;
use std::path::Path;
use std::time::Duration;

use heph::process::{Ended, Tick, execute, execute_with_tail};

use super::say;

/// How long cloning and checking out may take.
const CLONE_TIMEOUT: Duration = Duration::from_secs(600);

/// Arguments for a git command that makes a commit or a merge, with an identity of its own
/// so that nothing depends on the checkout's configuration.
pub(super) fn with_identity<'a>(args: &[&'a str]) -> Vec<&'a str> {
    [
        "-c",
        "user.name=Hephaestium",
        "-c",
        "user.email=hephaestium@users.noreply.invalid",
        "-c",
        "commit.gpgsign=false",
    ]
    .into_iter()
    .chain(args.iter().copied())
    .collect()
}

/// The exit code of a git command, for one whose failure is an answer.
pub(super) fn git_exit(args: &[&str], directory: &Path) -> Result<i32, String> {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    match execute(&command, directory, CLONE_TIMEOUT, true, say) {
        Ok((Ended::Exited(code), _)) => Ok(code),
        _ => Err(format!("git {} could not be run", args.join(" "))),
    }
}

/// What a git command wrote to standard output.
pub(super) fn git_output(args: &[&str], directory: &Path) -> Result<String, String> {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    match execute(&command, directory, CLONE_TIMEOUT, true, say) {
        Ok((Ended::Exited(0), Some(bytes))) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => Err(format!("git {} failed", args.join(" "))),
    }
}

/// The files the workspace differs from the base commit by: those changed and
/// those new, and not those git ignores.
pub(super) fn changed_files(workspace: &Path, base: &str) -> Result<Vec<String>, String> {
    let mut changed = Vec::new();
    for args in [
        vec!["diff", "--name-only", "-z", base],
        vec!["ls-files", "--others", "--exclude-standard", "-z"],
    ] {
        let mut command = vec!["git".to_owned()];
        command.extend(args.iter().map(|a| (*a).to_owned()));
        match execute(&command, workspace, CLONE_TIMEOUT, true, say) {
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

pub(super) fn git(args: &[&str], directory: &Path, what: &str) -> Result<(), String> {
    git_ticking(args, directory, what, None)
}

/// [`git`], calling `tick` at its interval for as long as the command runs, for one that can
/// take long enough to be taken for a run that went silent.
pub(super) fn git_ticking(
    args: &[&str],
    directory: &Path,
    what: &str,
    tick: Option<Tick<'_>>,
) -> Result<(), String> {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    let said = RefCell::new(String::new());
    match execute_with_tail(
        &command,
        directory,
        CLONE_TIMEOUT,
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
