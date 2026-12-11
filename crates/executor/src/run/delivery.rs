//! Delivering what the run made: the checks before the push, the push, the pull request, and the questions a run that has nothing to deliver ends on.

use std::cell::Cell;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::{DeliveryBegan, Workload};
use heph::manifest::Manifest;

use super::bootstrap::{read_manifest, set_up_tools};
use super::gates::run_gates;
use super::judging::judge_actions_if_asked;
use super::revision::{account_for_findings, ask_for_message, with_branch};
use super::{Asking, Refused, beating, say};
use crate::cli::Options;
use crate::deliver;
use crate::git;
use crate::proof;
use crate::scan;
use crate::secrets::{self, Secrets};
use crate::stream::{Layer, Stream};

/// Deliver what an earlier run left in the workspace: the checks a run makes, the push and
/// the pull request, and no agent. The reading a run does before it pushes needs agents, so it
/// is not repeated here; the pull request is reviewed as any is.
pub(super) fn resume_delivery<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    secrets: &Secrets,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let failed = |reason: String| Ok((Outcome::Failed, reason));
    let Some(token) = secrets.get(secrets::GITHUB_TOKEN) else {
        return failed("there is no token to deliver with".to_owned());
    };
    // The branch is named as it was in the run that made it: by the manifest's template.
    let manifest = match read_manifest(workload, workspace) {
        Ok(manifest) => manifest,
        Err(reason) => return failed(reason),
    };
    let workload = &with_branch(workload, &manifest);
    let committed = match deliverable(workload, workspace) {
        Ok(committed) => committed,
        Err(reason) => return failed(reason),
    };
    // Build output is dropped when a run ends without completing, so the setup runs again.
    if let Err(reason) = set_up_tools(options, workload, workspace, &manifest, stream)? {
        return failed(reason);
    }
    let since = workload
        .repository
        .as_ref()
        .map(|repository| repository.base_commit.clone())
        .unwrap_or_default();
    let deferred = match run_gates(
        &manifest,
        workspace,
        &since,
        secrets,
        options.heartbeat,
        deadline,
        stream,
    )? {
        Ok(deferred) => deferred,
        Err(gates) => return failed(gates.summary),
    };
    let committed = match committed {
        Some(branch) => deliver::Committed {
            branch,
            made: Cell::new(true),
            kind: deliver::Kind::Work,
        },
        None => match deliver::commit_locally(workload, workspace) {
            Ok(committed) => committed,
            Err(reason) => return failed(reason),
        },
    };
    // This workspace may be one whose run ended before it was ever held to the list, so it is held
    // now. What the base gained since the run began is not the change, so the change is measured
    // from where the branch and the base branch part, as far as that can be found.
    let own_start = git::output(
        &[
            "merge-base",
            "HEAD",
            &format!(
                "origin/{}",
                crate::workload::repository(workload).base_branch
            ),
        ],
        workspace,
    )
    .map_or_else(|_| since.clone(), |found| found.trim().to_owned());
    if let Some(ended) = refuse_outside_the_paths((workload, workspace, &own_start), stream) {
        return Ok(ended);
    }
    if let Some(reason) = refuse_a_secret(
        (workload, workspace, &deferred, &committed),
        secrets,
        stream,
    ) {
        return failed(reason);
    }
    stream.emit(Kind::DeliveryBegan(DeliveryBegan {}))?;
    let delivered = beating(options.heartbeat, stream, |tick| {
        deliver::push_and_open(
            workload,
            workspace,
            &options.gh,
            token,
            &deferred,
            &committed,
            tick,
        )
    })?;
    match delivered {
        Ok(delivered) => finish_delivery(delivered, stream),
        Err(reason) => failed(reason),
    }
}

/// What a workspace holds to deliver: the branch its commit is already on, or nothing when the
/// change is still to be committed.
fn deliverable(workload: &Workload, workspace: &Path) -> Result<Option<String>, String> {
    if !workspace.join(".git").exists() {
        return Err(format!(
            "there is no workspace at {} to deliver from",
            workspace.display()
        ));
    }
    let repository = crate::workload::repository(workload);
    let expected = deliver::branch_of(workload);
    let on = git::output(&["rev-parse", "--abbrev-ref", "HEAD"], workspace)?
        .trim()
        .to_owned();
    let range = format!("{}..HEAD", repository.base_commit);
    let ahead = git::output(&["rev-list", "--count", &range], workspace)?.trim() != "0";
    if on == expected && ahead {
        return Ok(Some(on));
    }
    // As the clone left it, before any branch was made for the change.
    if on != "HEAD" && on != repository.base_branch && on != expected {
        return Err(format!(
            "the workspace is on the branch {on}, which is not the run's ({expected})"
        ));
    }
    if deliver::tree_changed(workspace)? {
        Ok(None)
    } else {
        Err("the workspace holds nothing to deliver: no change beyond its base".to_owned())
    }
}

/// Open the pull request when the run was asked to and holds the token to, and say how
/// the workload ended. The outer error is a failure to write an event.
pub(super) fn deliver_if_asked<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    (manifest, since): (&Manifest, &str),
    deferred: &[deliver::Deferred],
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let (options, secrets) = (asking.options, asking.secrets);
    let (true, Some(token)) = (options.deliver, secrets.get(secrets::GITHUB_TOKEN)) else {
        return Ok((Outcome::Completed, String::new()));
    };
    ask_for_message(asking, workload, workspace, stream)?;
    if let Err(ended) = account_for_findings(asking, workload, workspace, stream)? {
        return Ok(ended);
    }
    let committed = match deliver::commit_locally(workload, workspace) {
        Ok(committed) => committed,
        Err(reason) => return Ok((Outcome::Failed, reason)),
    };
    if committed.kind == deliver::Kind::NothingToBringIn {
        // The branch already holds the base: the revision's job was done before it began.
        return Ok((
            Outcome::Completed,
            "nothing to bring in: the branch already holds the base branch".to_owned(),
        ));
    }
    publish(
        &Publishing {
            options,
            workload,
            workspace,
            checked: (manifest, since),
            token,
            deferred,
            committed: &committed,
            asking,
            secrets,
        },
        stream,
    )
}

/// What a delivery is made of once the change is committed.
pub(super) struct Publishing<'a> {
    pub(super) options: &'a Options,
    pub(super) workload: &'a Workload,
    pub(super) workspace: &'a Path,
    /// The manifest and the commit the change is measured from, which the red-first check is made
    /// with.
    pub(super) checked: (&'a Manifest, &'a str),
    pub(super) token: &'a str,
    pub(super) deferred: &'a [deliver::Deferred],
    pub(super) committed: &'a deliver::Committed,
    /// What the agent is asked with again, which the action judge is asked with too.
    pub(super) asking: &'a Asking<'a>,
    /// What the executor holds, so that what is pushed can be read for it.
    pub(super) secrets: &'a Secrets,
}

/// Prove the tests the change added, refuse a change whose description is the one already there,
/// and push and open the pull request.
pub(super) fn publish<W: Write>(
    delivery: &Publishing<'_>,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let Publishing {
        options,
        workload,
        workspace,
        checked: (manifest, since),
        token,
        deferred,
        committed,
        asking,
        secrets,
    } = *delivery;
    // Before the model is asked anything about the change and before anything leaves the machine.
    if let Some(ended) = refuse_outside_the_paths((workload, workspace, since), stream) {
        return Ok(ended);
    }
    if let Err(reason) = judge_actions_if_asked(asking, workload, workspace, stream)? {
        return Ok((Outcome::Failed, reason));
    }
    if let Err(reason) = prove(
        (workload, workspace, manifest, since),
        options.heartbeat,
        stream,
    ) {
        return Ok((Outcome::Failed, reason));
    }
    // Reading the pull request's description reaches the network, before anything is published.
    let worth_delivering = beating(options.heartbeat, stream, |tick| {
        deliver::refuse_unchanged_description(
            workload,
            workspace,
            &options.gh,
            token,
            deferred,
            committed,
            tick,
        )
    })?;
    if let Err(reason) = worth_delivering {
        return Ok((Outcome::Failed, reason));
    }
    if let Some(reason) =
        refuse_a_secret((workload, workspace, deferred, committed), secrets, stream)
    {
        return Ok((Outcome::Failed, reason));
    }
    // Said before the push and not after it: a run whose executor is lost from here on may have
    // published, and must not be started again, however the push went.
    stream.emit(Kind::DeliveryBegan(DeliveryBegan {}))?;
    // The push and the pull request's creation reach the network and can take minutes.
    let delivered = beating(options.heartbeat, stream, |tick| {
        deliver::push_and_open(
            workload,
            workspace,
            &options.gh,
            token,
            deferred,
            committed,
            tick,
        )
    })?;
    match delivered {
        Ok(delivered) => finish_delivery(delivered, stream),
        Err(reason) => Ok((Outcome::Failed, reason)),
    }
}

/// Hold the change to the paths its ticket may change. A file outside them stops the run before
/// the push: the refusal is recorded against the output layer, naming the files, and a person is
/// asked whether to widen the list or ask for a smaller change. A change that cannot be read
/// stops it too, as a person's question about nothing would not be one. Nothing is asked of a
/// ticket that names no list.
fn refuse_outside_the_paths<W: Write>(
    (workload, workspace, since): (&Workload, &Path, &str),
    stream: &mut Stream<'_, W>,
) -> Option<(Outcome, String)> {
    match crate::change_paths::refusal(workload, workspace, since) {
        Ok(None) => None,
        Ok(Some((reason, question))) => {
            stream.refuse(Layer::Output, "push of the change", &reason);
            stream.ask(&question);
            Some((Outcome::Blocked, reason))
        }
        Err(why) => {
            let reason = format!(
                "nothing was pushed: {why}, so it could not be checked against the paths the ticket may change"
            );
            stream.refuse(Layer::Output, "push of the change", &reason);
            Some((Outcome::Failed, reason))
        }
    }
}

/// Read what is about to be pushed for a secret. Where one is found nothing is pushed: the
/// refusal is recorded against the output layer, and the reason, which never holds the secret, is
/// what the run ends on.
fn refuse_a_secret<W: Write>(
    (workload, workspace, deferred, committed): (
        &Workload,
        &Path,
        &[deliver::Deferred],
        &deliver::Committed,
    ),
    secrets: &Secrets,
    stream: &mut Stream<'_, W>,
) -> Option<String> {
    let blocked = deliver::check_outgoing(
        workload,
        workspace,
        deferred,
        committed,
        &secrets.redactor(),
    )
    .err()?;
    stream.refuse(Layer::Output, &blocked.what, &blocked.reason);
    Some(blocked.reason)
}

/// Run the red-first check on what the run is about to deliver, and keep what it found in the
/// record and for the description. A check that cannot be made says nothing and stops nothing; one
/// that could not put the workspace back stops the run, since what it holds is not the agent's work.
fn prove<W: Write>(
    (workload, workspace, manifest, since): (&Workload, &Path, &Manifest, &str),
    heartbeat: Duration,
    stream: &mut Stream<'_, W>,
) -> Result<(), String> {
    let Ok(changed) = git::changed_files(workspace, since) else {
        return Ok(());
    };
    let environment =
        crate::toolenv::environment(workload, workspace, |name| std::env::var(name).ok());
    let Ok(checked) = beating(heartbeat, stream, |tick| {
        proof::check(
            manifest,
            workspace,
            since,
            &changed,
            &environment,
            &say,
            tick,
        )
    }) else {
        return Ok(());
    };
    let found = checked?;
    if let Ok(text) = serde_json::to_string(&found) {
        let _ = std::fs::write(proof::found_path(workspace), text);
    }
    stream.keep_proofs(proof::for_the_record(&found), found.untested);
    Ok(())
}

/// How a run ends whose work reached the code host.
fn finish_delivery<W: Write>(
    delivered: deliver::Delivered,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    match delivered {
        deliver::Delivered::Open(pull_request) => {
            stream.emit(Kind::PullRequestOpened(pull_request))?;
            // What could be fixed is on the pull request; what could not is a person's.
            if let Some(question) = stream.unmet_question() {
                stream.ask(&question);
                return Ok((
                    Outcome::Blocked,
                    "what could be fixed is pushed; some findings need a person".to_owned(),
                ));
            }
            Ok((Outcome::Completed, String::new()))
        }
        deliver::Delivered::PushedOnly {
            pushed,
            why,
            passing,
        } => {
            let mut reason = format!(
                "the branch {} is pushed and its pull request is not open: {why}",
                pushed.branch
            );
            stream.keep_pushed(pushed);
            if passing {
                return Ok((Outcome::PushedWithoutPullRequest, reason));
            }
            reason.push_str(
                "; once that is put right, approving the ticket again opens the pull request from the branch without running the agent",
            );
            Ok((Outcome::Failed, reason))
        }
    }
}

/// Why the run ended blocked and not failed.
pub(super) fn blocked_reason(workload: &Workload) -> String {
    if workload.revision.is_some() {
        "the agent cannot go on without a person's answer".to_owned()
    } else {
        "the agent has nothing to deliver, and a person is asked what to do".to_owned()
    }
}

/// What a person is asked when the agent ended `blocked`: its reason as it wrote it, which is
/// data for the person to read.
fn blocked_question(reason: &str, account: Option<&str>) -> String {
    let mut question = String::from(
        "The agent stopped and says that what stands in the way is not caused by its change and cannot be fixed within this ticket's scope, so nothing was pushed.\n\n",
    );
    if reason.is_empty() {
        question.push_str("The agent gave no reason.");
    } else {
        question.push_str("Its reason, as it wrote it:\n\n");
        question.push_str(reason);
    }
    question.push_str(
        "\n\nA person decides whether to widen the ticket, to fix it in a ticket of its own, or to close this one.",
    );
    if let Some(account) = account {
        question.push_str("\n\nThe agent's account:\n\n");
        question.push_str(account);
    }
    question
}

/// Why the run ended blocked and not failed, for a run that may have ended on the agent's own word.
pub(super) fn blocked_reason_for(workload: &Workload, workspace: &Path) -> String {
    let asked = fs::read_to_string(workspace.join(deliver::QUESTION_FILE))
        .is_ok_and(|text| !text.trim().is_empty());
    if !asked && deliver::blocked_by_agent(workspace).is_some() {
        "the agent says what blocks it is not caused by the change and cannot be fixed within the ticket's scope".to_owned()
    } else {
        blocked_reason(workload)
    }
}

/// What a person is asked, when the agent's work ended without anything to deliver or with
/// something it could not decide: its own question; that the base already fixes the ticket,
/// which a person closes; or, for a first run that is to deliver and changed nothing, what the
/// agent said about why. None when there is something to carry on with, or nothing to say.
pub(super) fn stops_to_ask<W: Write>(
    workload: &Workload,
    workspace: &Path,
    delivering: bool,
    stream: &Stream<'_, W>,
) -> Option<String> {
    let account = stream.account();
    if let Ok(text) = fs::read_to_string(workspace.join(deliver::QUESTION_FILE))
        && !text.trim().is_empty()
    {
        return Some(text.trim().to_owned());
    }
    // What the agent says it cannot mend inside the ticket is put to a person with its reason, as
    // its own question is, whatever it left in the tree: nothing is pushed.
    if let Some(reason) = deliver::blocked_by_agent(workspace) {
        return Some(blocked_question(&reason, account));
    }
    // A revision is judged on what it changed; only a first run is asked about the ticket.
    if workload.revision.is_some() {
        return None;
    }
    if let Some(commit) = deliver::resolved_by(workspace) {
        let mut question = format!(
            "The ticket's problem looks already fixed on the base branch, by commit {commit}, so there is nothing to change. Should a person close the ticket?"
        );
        if let Some(account) = account {
            question.push_str("\n\nThe agent's account:\n\n");
            question.push_str(account);
        }
        return Some(question);
    }
    let unchanged = git::output(&["status", "--porcelain"], workspace).is_ok_and(|s| s.is_empty());
    if delivering && unchanged {
        return account.map(str::to_owned);
    }
    None
}

/// When the agent found the base already fixes the ticket and left nothing changed, open the
/// draft that says so and point the question at it. A draft that cannot be opened leaves the
/// question, with why.
pub(super) fn draft_for_resolved<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    question: &mut String,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    let (options, secrets) = (asking.options, asking.secrets);
    // A question the agent wrote is what it stopped for, whatever else it left.
    let asked = workspace.join(deliver::QUESTION_FILE).exists();
    let (Some(token), Some(commit), true, false) = (
        secrets.get(secrets::GITHUB_TOKEN),
        deliver::resolved_by(workspace),
        workload.revision.is_none(),
        asked,
    ) else {
        return Ok(());
    };
    if deliver::tree_changed(workspace).unwrap_or(true) {
        return Ok(());
    }
    let checked = stream
        .account()
        .unwrap_or("The agent said nothing of what it checked.")
        .to_owned();
    // What the agent said it checked goes into the draft's description, so it is read for a secret
    // as a pushed description is: a draft that would hold one is not opened, and the question says
    // so without saying what was found.
    let found = scan::Scanner::new(&secrets.redactor()).text(&checked, "pull request description");
    if !found.is_empty() {
        let _ = write!(
            question,
            "\n\nA draft pull request was not opened: {}",
            scan::refusal_of_description(&found)
        );
        return Ok(());
    }
    stream.emit(Kind::DeliveryBegan(DeliveryBegan {}))?;
    let opened = beating(options.heartbeat, stream, |tick| {
        deliver::open_resolved_draft(
            workload,
            workspace,
            &options.gh,
            token,
            &commit,
            &checked,
            tick,
        )
    })?;
    match opened {
        Ok(pull_request) => {
            // Writing into a string cannot fail.
            let _ = write!(question, "\n\nDraft pull request: {}", pull_request.url);
            stream.emit(Kind::PullRequestOpened(pull_request))?;
        }
        Err(why) => {
            let _ = write!(
                question,
                "\n\nA draft pull request could not be opened: {why}"
            );
        }
    }
    Ok(())
}
