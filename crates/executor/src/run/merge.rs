//! Bringing in what the base branch gained: the merge a revision begins with, and the carrying of a first run's work onto the base's tip.

use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::{BaseMoved, Revision, Workload};
use heph::process::Tick;

use super::git::{changed_files, git, git_exit, git_output, git_ticking, with_identity};
use super::{Asking, Refused, beating};
use crate::agent::{self, End};
use crate::deliver;
use crate::stream::Stream;

/// A revision works on the branch as it is and on the base branch as it is now,
/// so what the base gained since the pull request was opened is merged in before
/// the agent starts. It is a merge commit, never a rebase, so the push that
/// delivers the revision is still a plain fast-forward of the branch.
///
/// A conflict is left in the working tree, merge unfinished, and returned: the agent
/// resolves it, and [`conclude_conflict`] commits the merge once it has.
pub(super) fn bring_in_base(
    workload: &Workload,
    workspace: &Path,
    tick: &mut Tick<'_>,
) -> Result<Option<Merge>, String> {
    let Some(revision) = workload.revision.as_ref() else {
        return Ok(None);
    };
    let base = &workload
        .repository
        .as_ref()
        .expect("checked when read")
        .base_branch;
    let tip = format!("origin/{base}");
    // The clone is fresh, so the base branch's tip is as it is now.
    if git_ticking(
        &["merge-base", "--is-ancestor", &tip, "HEAD"],
        workspace,
        "could not compare the branch with the base branch",
        Some(tick.reborrow()),
    )
    .is_ok()
    {
        return Ok(None);
    }
    let commits: Vec<String> = git_output(
        &["log", "--format=%h %s", "-n", "30", &format!("HEAD..{tip}")],
        workspace,
    )?
    .lines()
    .map(str::to_owned)
    .collect();
    let ours = git_output(
        &["diff", "--name-only", &format!("{tip}...HEAD")],
        workspace,
    )?;
    let gained = git_output(
        &["diff", "--name-only", &format!("HEAD...{tip}")],
        workspace,
    )?;
    let overlap: Vec<String> = gained
        .lines()
        .filter(|file| ours.lines().any(|mine| mine == *file))
        .map(str::to_owned)
        .collect();
    let message = format!("Merge branch '{base}' into {}", revision.branch);
    if git_ticking(
        &with_identity(&["merge", "--no-ff", "--no-edit", "-m", &message, &tip]),
        workspace,
        "could not merge the base branch",
        Some(tick.reborrow()),
    )
    .is_ok()
    {
        return Ok(None);
    }
    let conflicted: Vec<String> =
        git_output(&["diff", "--name-only", "--diff-filter=U"], workspace)?
            .lines()
            .map(str::to_owned)
            .collect();
    if conflicted.is_empty() {
        let _ = git_ticking(
            &["merge", "--abort"],
            workspace,
            "could not abort the merge",
            Some(tick.reborrow()),
        );
        return Err(format!(
            "the base branch '{base}' could not be merged into the branch, and git named no conflicting file"
        ));
    }
    Ok(Some(Merge {
        tip: git_output(&["rev-parse", &tip], workspace)?
            .trim()
            .to_owned(),
        commits,
        overlap,
        conflicted,
    }))
}

/// The workload as the agent is first asked about it: a revision whose branch conflicted with
/// the base is told what came in and which files are in conflict.
pub(super) fn with_conflict(workload: &Workload, conflict: Option<&Merge>) -> Workload {
    let mut told = workload.clone();
    if let (Some(merge), Some(revision)) = (conflict, told.revision.as_mut()) {
        let moved = moved_by(merge);
        revision.base_moved = Some(BaseMoved {
            conflicted_files: merge.conflicted.clone(),
            ..moved
        });
    }
    told
}

/// What the agent resolved of a conflict with the base: no file may still hold a conflict
/// marker, and then the merge is committed, so the push is a fast-forward of the branch. A file
/// the agent deleted is resolved. Returns the merge commit, which is what the change is
/// judged against.
pub(super) fn conclude_conflict(workspace: &Path, merge: &Merge) -> Result<String, String> {
    let left: Vec<&str> = merge
        .conflicted
        .iter()
        .filter(|file| holds_a_marker(&workspace.join(file)))
        .map(String::as_str)
        .collect();
    if !left.is_empty() {
        return Err(format!(
            "the branch conflicts with the base branch in {}, and the agent left a conflict marker in them, so nothing was pushed",
            left.join(", ")
        ));
    }
    git(
        &["add", "--all"],
        workspace,
        "could not stage the resolved merge",
    )?;
    git(
        &with_identity(&["commit", "--quiet", "--no-verify", "--no-edit"]),
        workspace,
        "could not commit the resolved merge",
    )?;
    Ok(git_output(&["rev-parse", "HEAD"], workspace)?
        .trim()
        .to_owned())
}

/// What carrying the work onto the base branch came to.
pub(super) enum Carried {
    /// The work stands on this commit and nothing more is needed.
    Onto(String),
    /// The work and what the base gained are merged in the working tree, and the agent is to
    /// resolve what is left and reconfirm its change.
    Merged(Merge),
}

/// A change merged with what the base gained, left in the working tree for the agent.
pub(super) struct Merge {
    /// The base branch's tip, which the merged work stands on.
    pub(super) tip: String,
    /// What came in, one line a commit.
    pub(super) commits: Vec<String>,
    /// The files both the change and the base changed.
    pub(super) overlap: Vec<String>,
    /// The files where both changed the same lines, which hold conflict markers.
    pub(super) conflicted: Vec<String>,
}

/// The workload as the agent is asked about it a second time: its own first change, which no
/// pull request holds yet, and what came in. A revision with no pull request is how the
/// prompt says so.
fn asked_again(workload: &Workload, merge: &Merge) -> Workload {
    let mut asked = workload.clone();
    asked.revision = Some(Revision {
        attempt: 1,
        base_moved: Some(moved_by(merge)),
        ..Revision::default()
    });
    asked
}

/// What came in, as the agent is told it.
fn moved_by(merge: &Merge) -> BaseMoved {
    BaseMoved {
        commits: merge.commits.clone(),
        overlapping_files: merge.overlap.clone(),
        conflicted_files: Vec::new(),
    }
}

/// Ask the agent to resolve what the base changed and reconfirm its change, and check what it
/// left. The inner error is how the run ended, when it did not go on.
pub(super) fn resolve_merge<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    merge: &Merge,
    stream: &mut Stream<'_, W>,
) -> Result<Result<String, (Outcome, String)>, Refused> {
    match agent::run(
        asking.adapter,
        &asked_again(workload, merge),
        workspace,
        asking.options.heartbeat,
        asking.secrets,
        asking.spent,
        stream,
    )? {
        End::Done => {}
        End::Failed(reason) => return Ok(Err((Outcome::Failed, reason))),
        End::TimedOut(reason) => return Ok(Err((Outcome::TimedOut, reason))),
        End::Cancelled => return Ok(Err((Outcome::Failed, String::new()))),
    }
    Ok(settle_merge(workspace, merge).map_err(|reason| (Outcome::Failed, reason)))
}

/// Carry the work onto the base branch when it is about to be delivered, and leave it
/// where it is otherwise: a run that opens no pull request has no ground to be on.
pub(super) fn carry_if<W: Write>(
    credential: deliver::Credential<'_>,
    delivering: bool,
    workload: &Workload,
    workspace: &Path,
    since: String,
    heartbeat: Duration,
    stream: &mut Stream<'_, W>,
) -> Result<Result<Carried, String>, Refused> {
    if delivering {
        // Fetching the base branch reaches the network and can take minutes.
        beating(heartbeat, stream, |tick| {
            carry_onto_base(credential, workload, workspace, &since, tick)
        })
        .map_err(Refused::from)
    } else {
        Ok(Ok(Carried::Onto(since)))
    }
}

/// A first run can take minutes, and the base branch can move in that time. Before its
/// pull request is opened, the work is carried onto the base branch's current tip, so
/// the pull request is not opened against ground that has changed.
///
/// Work that touches nothing the base branch touched is carried over mechanically, with
/// no commit of its own: the checkout moves to the tip and the uncommitted work goes
/// with it, so the pull request has one commit on current ground. Work that touches
/// a file the base also touched is merged with it in the working tree, and what is left,
/// conflict markers where both changed the same lines, goes to the agent to resolve.
/// Returns where the work now stands.
fn carry_onto_base(
    credential: deliver::Credential<'_>,
    workload: &Workload,
    workspace: &Path,
    since: &str,
    tick: &mut Tick<'_>,
) -> Result<Carried, String> {
    if workload.revision.is_some() || workload.review.is_some() {
        return Ok(Carried::Onto(since.to_owned()));
    }
    let base = &workload
        .repository
        .as_ref()
        .expect("checked when read")
        .base_branch;
    credential.git(
        &["fetch", "--quiet", "origin", base],
        workspace,
        "could not fetch the base branch",
        tick,
    )?;
    let tip = git_output(&["rev-parse", "FETCH_HEAD"], workspace)?
        .trim()
        .to_owned();
    if tip == since {
        return Ok(Carried::Onto(tip));
    }
    let ours = changed_files(workspace, since)?;
    if ours.is_empty() {
        // Nothing to carry: delivery says the agent changed nothing.
        return Ok(Carried::Onto(since.to_owned()));
    }
    let range = format!("{since}..{tip}");
    let gained = git_output(&["diff", "--name-only", &range], workspace)?;
    let overlap: Vec<String> = gained
        .lines()
        .filter(|file| ours.iter().any(|mine| mine == file))
        .map(str::to_owned)
        .collect();
    if !overlap.is_empty() {
        return merge_with_base(workspace, since, &tip, overlap);
    }
    git(
        &["stash", "push", "--quiet", "--include-untracked"],
        workspace,
        "could not set the work aside to move it onto the base branch",
    )?;
    git(
        &[
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--quiet",
            "--detach",
            &tip,
        ],
        workspace,
        "could not check out the base branch's tip",
    )?;
    git(
        &["stash", "pop", "--quiet"],
        workspace,
        "could not put the work back on the base branch's tip",
    )?;
    Ok(Carried::Onto(tip))
}

/// Merge the agent's work with what the base gained, in the working tree. The work is
/// committed for a moment, on the commit the run began at, so that git can merge it as it
/// merges anything: the result is left staged with conflict markers where both changed the
/// same lines, and is not committed. That commit is never pushed.
fn merge_with_base(
    workspace: &Path,
    since: &str,
    tip: &str,
    overlap: Vec<String>,
) -> Result<Carried, String> {
    git(
        &["add", "--all"],
        workspace,
        "could not set the work aside to merge it",
    )?;
    git(
        &with_identity(&[
            "commit",
            "--quiet",
            "--no-verify",
            "-m",
            "the agent's change, set aside to be merged",
        ]),
        workspace,
        "could not set the work aside to merge it",
    )?;
    let work = git_output(&["rev-parse", "HEAD"], workspace)?
        .trim()
        .to_owned();
    git(
        &[
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--quiet",
            "--detach",
            tip,
        ],
        workspace,
        "could not check out the base branch's tip",
    )?;
    // Exit 1 is a merge with conflicts, which is what the agent is for; any other failure
    // is a merge that could not be made.
    let code = git_exit(
        &with_identity(&["merge", "--no-commit", "--no-ff", "--quiet", &work]),
        workspace,
    )?;
    if code > 1 {
        return Err(format!(
            "git could not merge the change with what the base branch gained (exit code {code})"
        ));
    }
    let conflicted: Vec<String> =
        git_output(&["diff", "--name-only", "--diff-filter=U"], workspace)?
            .lines()
            .map(str::to_owned)
            .collect();
    let range = format!("{since}..{tip}");
    let commits: Vec<String> =
        git_output(&["log", "--format=%h %s", "-n", "30", &range], workspace)?
            .lines()
            .map(str::to_owned)
            .collect();
    Ok(Carried::Merged(Merge {
        tip: tip.to_owned(),
        commits,
        overlap,
        conflicted,
    }))
}

/// What the agent left of the merge: no file may still hold a conflict marker. Then the
/// merge is given up as a merge and the resolved tree is kept as uncommitted work on the
/// base's tip, as the mechanical carry leaves it, so that what delivery commits is one
/// commit on current ground. Returns the commit the work stands on.
fn settle_merge(workspace: &Path, merge: &Merge) -> Result<String, String> {
    let mut files: Vec<&String> = merge.overlap.iter().chain(&merge.conflicted).collect();
    files.sort();
    files.dedup();
    let left: Vec<&str> = files
        .into_iter()
        .filter(|file| holds_a_marker(&workspace.join(file)))
        .map(String::as_str)
        .collect();
    if !left.is_empty() {
        return Err(format!(
            "the agent left a conflict marker in {}, so the change was not delivered",
            left.join(", ")
        ));
    }
    git(&["merge", "--quit"], workspace, "could not leave the merge")?;
    git(
        &["reset", "--quiet", "--mixed", &merge.tip],
        workspace,
        "could not put the resolved work on the base branch's tip",
    )?;
    Ok(merge.tip.clone())
}

/// Whether a file has a line git would have written to mark a conflict.
fn holds_a_marker(path: &Path) -> bool {
    fs::read_to_string(path).is_ok_and(|text| {
        text.lines().any(|line| {
            ["<<<<<<<", ">>>>>>>"]
                .iter()
                .any(|mark| line == *mark || line.starts_with(&format!("{mark} ")))
        })
    })
}
