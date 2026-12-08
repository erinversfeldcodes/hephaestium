//! What a run asks of the agent again after its first answer: the commit message, and the account of each finding a revision was made to answer.

use std::cell::Cell;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{Revision, Workload};
use heph::manifest::Manifest;

use super::before_push::{
    note_step, reads_before_push, spent_between, step_finished, step_started,
};
use super::delivery::blocked_reason;
use super::{Asking, Refused};
use crate::agent::{self};
use crate::deliver;
use crate::findings;
use crate::stream::Stream;

/// The workload with the branch its work goes on, named from the manifest read before the agent
/// started: what the agent writes into the workspace afterwards is never read for it. A revision
/// keeps the branch of its pull request.
pub(super) fn with_branch(workload: &Workload, manifest: &Manifest) -> Workload {
    let mut named = workload.clone();
    named.branch.clear();
    if workload.revision.is_none() {
        let template = manifest
            .branch
            .as_ref()
            .and_then(|branch| branch.template.as_deref());
        if let Ok(branch) = deliver::named_branch(template, workload) {
            named.branch = branch;
        }
    }
    named
}

/// Ask the agent, once, for the commit message it left out or wrote wrongly, when its work
/// changed the tree. It is asked in this run, within what the run has left of its budget, and
/// whatever it writes is judged afterwards by the caller: a message that is still unusable is
/// then dealt with there. An ask that fails or runs out of time changes nothing about that: the
/// work is kept and the caller settles the message it finds. The ask gets only the time the run
/// has left of the workload's timeout, and is not made when none is left.
pub(super) fn ask_for_message<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    let Some(problem) = deliver::message_problem(workspace) else {
        return Ok(());
    };
    if asking.asked.get() {
        return Ok(());
    }
    if !deliver::tree_changed(workspace).unwrap_or(false) || heph::process::cancelled() {
        return Ok(());
    }
    ask_again(
        asking,
        workload,
        workspace,
        stream,
        &asking.asked,
        "commit message",
        format!(
            "{problem}. Change no file. Write a conventional commit subject to {}.",
            deliver::MESSAGE_FILE
        ),
    )
}

/// Ask the agent, once for each thing, for something it was to leave and did not, within what
/// the run has left of its time and budget. What it leaves is judged by the caller.
fn ask_again<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
    already: &Cell<bool>,
    name: &str,
    excerpt: String,
) -> Result<(), Refused> {
    let mut asked = workload.clone();
    let limits = asked.limits.get_or_insert_with(Default::default);
    let allowed = limits.timeout.as_ref().map_or(Duration::ZERO, |timeout| {
        Duration::new(
            u64::try_from(timeout.seconds).unwrap_or(0),
            u32::try_from(timeout.nanos).unwrap_or(0),
        )
    });
    let left = allowed.saturating_sub(asking.started.elapsed());
    let budget_spent = limits
        .budget
        .as_ref()
        .is_some_and(|budget| asking.spent.get() >= budget.amount);
    if left.is_zero() || budget_spent {
        return Ok(());
    }
    already.set(true);
    if let Some(timeout) = limits.timeout.as_mut() {
        timeout.seconds = i64::try_from(left.as_secs()).unwrap_or(i64::MAX);
        timeout.nanos = i32::try_from(left.subsec_nanos()).unwrap_or(0);
    }
    let revision = asked.revision.get_or_insert_with(|| Revision {
        attempt: 1,
        ..Revision::default()
    });
    revision.base_moved = None;
    revision.failures = vec![contracts::v1alpha1::FailedCheck {
        name: name.to_owned(),
        result: "failure".to_owned(),
        excerpt,
    }];
    asked.review = None;
    asked.completeness = None;
    asked.gap = None;
    asked.judged_after_merge = false;
    asked.lenses.clear();
    asked.prepush_rounds = 0;

    let told = reads_before_push(workload);
    let round = workload.prepush_rounds + 1;
    let marked = stream.costs().clone();
    if told {
        step_started(stream, StepKind::Revision, round, "")?;
    }
    let ended = agent::run(
        asking.adapter,
        &asked,
        workspace,
        asking.options.heartbeat,
        asking.secrets,
        asking.spent,
        stream,
    )?;
    if told {
        step_finished(stream, StepKind::Revision, round, "", "")?;
        let now = stream.costs().clone();
        note_step(
            asking,
            StepKind::Revision,
            "",
            round,
            "",
            (spent_between(&marked, &now), stream.step_models()),
        );
    }
    // Whatever way the ask ended, the tree it leaves is judged by the caller.
    drop(ended);
    Ok(())
}

/// Take the account a revision gives of each blocking finding it was started by, asking once
/// for one that is missing. The inner error is how the run ends instead of delivering: a
/// finding still has no account, or none could be met and there is nothing to push.
pub(super) fn account_for_findings<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
) -> Result<Result<(), (Outcome, String)>, Refused> {
    let expected = findings::expected(workload);
    if expected.is_empty() {
        return Ok(Ok(()));
    }
    let mut read = findings::read(workspace, &expected);
    if let Err(missing) = &read {
        let file = deliver::at(workspace, findings::FILE);
        let excerpt = format!(
            "{} of the findings have no account. Change no file for this. {}",
            missing.len(),
            findings::instruction(&file, &expected)
        );
        let already = Cell::new(false);
        ask_again(
            asking,
            workload,
            workspace,
            stream,
            &already,
            "finding accounts",
            excerpt,
        )?;
        read = findings::read(workspace, &expected);
    }
    match read {
        Err(missing) => {
            let missing = missing.join("; ");
            // With no change and no new account, the missing accounts are not the fault to
            // look for.
            let untouched = !deliver::tree_changed(workspace).unwrap_or(true)
                && !workspace.join(deliver::DESCRIPTION_FILE).exists();
            let reason = if untouched {
                format!("the revision ended without a change, and gave no account of {missing}")
            } else {
                format!("nothing was pushed: there is no account of {missing}")
            };
            Ok(Err((Outcome::Failed, reason)))
        }
        Ok(accounts) => {
            let question = findings::question(&accounts);
            stream.keep_accounts(accounts);
            // With nothing changed and nothing said anew there is nothing to push, and only
            // the question is left.
            if let Some(question) = question
                && !deliver::tree_changed(workspace).unwrap_or(true)
                && !workspace.join(deliver::DESCRIPTION_FILE).exists()
            {
                stream.ask(&question);
                return Ok(Err((Outcome::Blocked, blocked_reason(workload))));
            }
            Ok(Ok(()))
        }
    }
}
