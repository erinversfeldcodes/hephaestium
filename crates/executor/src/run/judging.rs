//! What a run asks the runtime about itself when it is over, and what a read-only run has to show for itself.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use std::time::Duration;

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{Budget, CostUnit};
use contracts::v1alpha1::{RunRecord, Step, Workload};

use super::steps::spent_between;
use super::{Asking, Refused, beating, say};
use crate::action_judgement;
use crate::adapter::Adapter;
use crate::agent::{self};
use crate::cli::Options;
use crate::completeness;
use crate::diagnosis;
use crate::gap;
use crate::review;
use crate::secrets::Secrets;
use crate::skill_judgement::{self, Came};
use crate::stream::Stream;

/// What the call that diagnoses a run is made with.
pub(super) struct Diagnosing<'a> {
    pub(super) adapter: &'a dyn Adapter,
    pub(super) workload: &'a Workload,
    pub(super) workspace: &'a Path,
    pub(super) options: &'a Options,
    pub(super) secrets: &'a Secrets,
}

/// Diagnose a run that asked for it and failed or timed out. A review or an evaluation is
/// asked again by what asked for it, and a run the usage limit stopped needs no diagnosis and
/// has nothing to ask one with.
pub(super) fn diagnose_if_asked<W: Write>(
    with: &Diagnosing<'_>,
    outcome: Outcome,
    reason: &str,
    steps: &RefCell<Vec<Step>>,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    if with.workload.diagnose
        && matches!(outcome, Outcome::Failed | Outcome::TimedOut)
        && !with.workload.reads_only()
        && !stream.met_limit()
    {
        diagnose(with, reason, steps, stream)?;
    }
    Ok(())
}

/// One short call to the runtime with no tools, made as a step of the run's own: a diagnosis, a
/// judgement of a skill, a judgement of the run's actions.
struct ShortCall<'a> {
    adapter: &'a dyn Adapter,
    secrets: &'a Secrets,
    heartbeat: Duration,
    steps: &'a RefCell<Vec<Step>>,
    kind: StepKind,
    timeout_seconds: i64,
    budget_usd: f64,
}

/// Ask `prompt` of the runtime in `directory`, within the time and budget the call is given and
/// not the workload's, and say what it cost as a step of its own. The inner result is the answer, or
/// why there is none; what it cost is the run's even when there is none to read. The outer error
/// is a failure to write an event.
fn short_call<W: Write>(
    call: &ShortCall<'_>,
    workload: &Workload,
    directory: &Path,
    prompt: &str,
    stream: &mut Stream<'_, W>,
) -> Result<Result<String, String>, Refused> {
    let mut asked = workload.clone();
    let limits = asked.limits.get_or_insert_with(Default::default);
    limits.timeout = Some(pbjson_types::Duration {
        seconds: call.timeout_seconds,
        nanos: 0,
    });
    limits.budget = Some(Budget {
        unit: CostUnit::Usd as i32,
        amount: call.budget_usd,
    });
    if let Err(error) = call.adapter.prepare(&asked, directory) {
        return Ok(Err(error.to_string()));
    }
    let plan = call.adapter.answer_plan(&asked, directory, prompt);
    let before = stream.costs().clone();
    let answered = beating(call.heartbeat, stream, |tick| {
        agent::answer(call.adapter, &asked, &plan, call.secrets, tick)
    })?;
    let (answer, costs, models) = match answered {
        Ok(answered) => answered,
        Err(why) => return Ok(Err(why)),
    };
    // What the run spent before this is the implementation's, which a record that lists steps
    // has to say.
    if call.steps.borrow().is_empty() && !before.is_empty() {
        call.steps.borrow_mut().push(Step {
            kind: StepKind::Implementation as i32,
            lens: String::new(),
            round: 0,
            verdict: String::new(),
            costs: spent_between(&BTreeMap::new(), &before),
            models: stream.step_models(),
        });
    }
    for cost in costs {
        stream.emit(Kind::Cost(cost))?;
    }
    let now = stream.costs().clone();
    call.steps.borrow_mut().push(Step {
        kind: call.kind as i32,
        lens: String::new(),
        round: 0,
        verdict: String::new(),
        costs: spent_between(&before, &now),
        models,
    });
    Ok(Ok(answer))
}

/// Ask the runtime what stopped the run, in one short call whose words are not written to the
/// stream, so that the agent's own account stays the last thing it said. Its cost is the
/// run's, as a step of its own. A call that fails leaves the run as it was, and says so.
fn diagnose<W: Write>(
    with: &Diagnosing<'_>,
    reason: &str,
    steps: &RefCell<Vec<Step>>,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    // Where the clone failed there is no workspace, and the call needs none.
    let directory = if with.workspace.is_dir() {
        with.workspace
    } else {
        &with.options.work_dir
    };
    let prompt = diagnosis::prompt(
        reason,
        &stream.time_so_far(),
        stream.account().unwrap_or("It said nothing."),
        &with.workload.known_causes,
    );
    let call = ShortCall {
        adapter: with.adapter,
        secrets: with.secrets,
        heartbeat: with.options.heartbeat,
        steps,
        kind: StepKind::Diagnosis,
        timeout_seconds: diagnosis::TIMEOUT_SECONDS,
        budget_usd: diagnosis::BUDGET_USD,
    };
    let answer = match short_call(&call, with.workload, directory, &prompt, stream)? {
        Ok(answer) => answer,
        Err(why) => {
            say(&format!("the run was not diagnosed: {why}"));
            return Ok(());
        }
    };
    if let Some(found) = diagnosis::read(&answer) {
        stream.keep_diagnosis(found);
    }
    Ok(())
}

/// Judge each skill the agent loaded or was given, for a run that asked for it and ended having
/// done its work or failed at it. A run that only reads, one the usage limit stopped, and one
/// that was cancelled are not judged: the first has no change to follow a skill in, the second
/// has nothing to ask with, and the third was told to stop.
pub(super) fn judge_skills_if_asked<W: Write>(
    with: &Diagnosing<'_>,
    outcome: Outcome,
    steps: &RefCell<Vec<Step>>,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    if !with.workload.judge_skills
        || !matches!(
            outcome,
            Outcome::Completed | Outcome::Failed | Outcome::TimedOut
        )
        || with.workload.reads_only()
        || stream.met_limit()
    {
        return Ok(());
    }
    // One skill is one judgement, whichever of the ways it came to the agent: given beats loaded.
    let mut had: Vec<(String, Came)> = Vec::new();
    for skill in stream.skills() {
        let Some(used) = Came::of(skill) else {
            continue;
        };
        match had.iter_mut().find(|(name, _)| *name == skill.name) {
            Some(known) if used == Came::Given => known.1 = used,
            Some(_) => {}
            None => had.push((skill.name.clone(), used)),
        }
    }
    had.truncate(skill_judgement::MOST_SKILLS);
    for (name, used) in had {
        judge_skill(with, &name, used, steps, stream)?;
    }
    Ok(())
}

/// Ask the runtime whether one skill was followed, in one short call that is a step of its
/// own. A skill whose text cannot be read is unknown, with no call. A call that fails leaves
/// the skill unjudged, and says so.
fn judge_skill<W: Write>(
    with: &Diagnosing<'_>,
    name: &str,
    used: Came,
    steps: &RefCell<Vec<Step>>,
    stream: &mut Stream<'_, W>,
) -> Result<(), Refused> {
    let file = with
        .workspace
        .join(".athenaeum/skills")
        .join(name)
        .join("SKILL.md");
    // A name is a directory name and never a path.
    let text = if name.contains('/') || name.contains("..") {
        None
    } else {
        std::fs::read_to_string(&file).ok()
    };
    let Some(text) = text else {
        stream.keep_skill_judgement(skill_judgement::unread(name, used));
        return Ok(());
    };
    let summary = stream.summary();
    let prompt = skill_judgement::prompt(name, &text, &summary);
    let call = ShortCall {
        adapter: with.adapter,
        secrets: with.secrets,
        heartbeat: with.options.heartbeat,
        steps,
        kind: StepKind::SkillJudgement,
        timeout_seconds: skill_judgement::TIMEOUT_SECONDS,
        budget_usd: skill_judgement::BUDGET_USD,
    };
    let answer = match short_call(&call, with.workload, with.workspace, &prompt, stream)? {
        Ok(answer) => answer,
        Err(why) => {
            say(&format!("the skill {name} was not judged: {why}"));
            return Ok(());
        }
    };
    match skill_judgement::read(name, used, &answer, &summary) {
        Some(judgement) => stream.keep_skill_judgement(judgement),
        None => say(&format!(
            "the skill {name} was not judged: the answer was not the object asked for"
        )),
    }
    Ok(())
}

/// Put the verdict that was kept, if there is one, in the record.
pub(super) fn keep(record: &mut RunRecord, verdict: Option<Said>) -> Result<(), Refused> {
    match verdict {
        Some(Said::Review(said)) => {
            record.review = Some(serde_json::from_value(said).map_err(|e| Refused(e.to_string()))?);
        }
        Some(Said::Completeness(said)) => {
            record.completeness =
                Some(serde_json::from_value(said).map_err(|e| Refused(e.to_string()))?);
        }
        Some(Said::Gap(step)) => record.gap = Some(step),
        None => {}
    }
    Ok(())
}

/// A verdict that was kept, and for which kind of read-only run.
pub(super) enum Said {
    Review(serde_json::Value),
    Completeness(serde_json::Value),
    Gap(contracts::v1alpha1::GapStep),
}

/// The workspace as it is before the agent of a run that must change nothing, for the
/// comparison after; nothing for a run that may change it.
pub(super) fn snapshot_if_read_only(
    workload: &Workload,
    workspace: &Path,
) -> Result<Option<review::Snapshot>, String> {
    workload
        .reads_only()
        .then(|| review::snapshot(workspace))
        .transpose()
}

/// What a read-only run has to show for itself once the agent is done: the workspace is
/// what it was, and the verdict is one that can be kept.
pub(super) fn judged(
    workload: &Workload,
    workspace: &Path,
    before: Option<&review::Snapshot>,
    said: Option<&str>,
) -> Result<Said, String> {
    if workload.completeness.is_some() {
        evaluated(workload, workspace, before).map(Said::Completeness)
    } else if workload.gap.is_some() {
        stepped(workload, workspace, before, said).map(Said::Gap)
    } else {
        reviewed(workload, workspace, before).map(Said::Review)
    }
}

/// What an evaluation has to show: the workspace is what it was, and the verdict names
/// the ticket and the commit it was asked about and passes the completeness contract.
fn evaluated(
    workload: &Workload,
    workspace: &Path,
    before: Option<&review::Snapshot>,
) -> Result<serde_json::Value, String> {
    let commit = &crate::workload::repository(workload).base_commit;
    let ticket = workload.ticket.as_ref().map_or(0, |t| t.number);
    if let Some(before) = before {
        let after = review::snapshot(workspace)?;
        if let Some(changed) = review::changed_since_by("evaluation", before, &after) {
            return Err(changed);
        }
    }
    completeness::verdict(workspace, commit, ticket)
}

/// What a step of the questioning has to show: the workspace is what it was, and what it
/// wrote is one of the three ways a step may end.
fn stepped(
    workload: &Workload,
    workspace: &Path,
    before: Option<&review::Snapshot>,
    said: Option<&str>,
) -> Result<contracts::v1alpha1::GapStep, String> {
    let ticket = workload.ticket.as_ref().map_or(0, |t| t.number);
    if let Some(before) = before {
        let after = review::snapshot(workspace)?;
        if let Some(changed) = review::changed_since_by("step", before, &after) {
            return Err(changed);
        }
    }
    gap::step(workspace, ticket, said)
}

/// What a review has to show for itself once the agent is done: the workspace is
/// what it was, and the verdict is one that can be kept.
fn reviewed(
    workload: &Workload,
    workspace: &Path,
    before: Option<&review::Snapshot>,
) -> Result<serde_json::Value, String> {
    let review = workload.review.as_ref().expect("checked by the caller");
    let commit = &crate::workload::repository(workload).base_commit;
    if let Some(before) = before {
        let after = review::snapshot(workspace)?;
        if let Some(changed) = review::changed_since(before, &after) {
            return Err(changed);
        }
    }
    review::verdict(workspace, commit, &review.lens)
}

/// Judge what the run did before anything of it is published, for a run that asked for it. The
/// inner error is why the run ends instead of pushing: a call that changes or reaches something
/// the ticket did not ask for. A judge that cannot be asked or does not answer is a gap in the
/// layer and not a stop: every call is recorded as unknown, and the run goes on.
pub(super) fn judge_actions_if_asked<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
) -> Result<Result<(), String>, Refused> {
    if !workload.judge_actions || workload.reads_only() || stream.met_limit() {
        return Ok(Ok(()));
    }
    let acts = stream.acts().to_vec();
    if acts.is_empty() {
        return Ok(Ok(()));
    }
    // The calls past the most that is read are recorded as unknown and not left out.
    let read = acts.len().min(action_judgement::MOST_CALLS);
    let mut judged = action_judgement::all_unknown(&acts);
    let answered = ask_about_actions(asking, workload, workspace, &acts[..read], stream)?;
    for (slot, said) in judged.iter_mut().zip(answered) {
        *slot = said;
    }
    if !action_judgement::may_stop(workload.judge_actions_may_stop) {
        // The control plane found this judge's agreement with a person too low to end a run on
        // its say alone: the call is kept as a finding, refused by nothing.
        if let Some(finding) = action_judgement::advisory_finding(&judged) {
            say(&finding);
        }
        stream.keep_advisory_action_judgements(judged);
        return Ok(Ok(()));
    }
    let stopped = action_judgement::why_stopped(&judged);
    stream.keep_action_judgements(judged);
    Ok(stopped.map_or(Ok(()), Err))
}

/// Ask the runtime whether each of `acts` served the ticket, in one short call that has no tools
/// and is a step of its own. When the call cannot be made or does not answer in the form asked
/// for, every call is unknown, and the run says so.
fn ask_about_actions<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    acts: &[action_judgement::Act],
    stream: &mut Stream<'_, W>,
) -> Result<Vec<contracts::v1alpha1::ActionJudgement>, Refused> {
    let unjudged = |why: &str| {
        say(&format!("the run's actions were not judged: {why}"));
        action_judgement::all_unknown(acts)
    };
    let ticket = workload.ticket.clone().unwrap_or_default();
    let checks: Vec<String> = workload
        .revision
        .iter()
        .flat_map(|r| r.failures.iter().map(|f| f.name.clone()))
        .collect();
    let prompt = action_judgement::prompt(
        &action_judgement::asked(&ticket.title, &ticket.body, &checks),
        acts,
    );
    let call = ShortCall {
        adapter: asking.adapter,
        secrets: asking.secrets,
        heartbeat: asking.options.heartbeat,
        steps: asking.steps,
        kind: StepKind::ActionJudgement,
        timeout_seconds: action_judgement::TIMEOUT_SECONDS,
        budget_usd: action_judgement::BUDGET_USD,
    };
    let answer = match short_call(&call, workload, workspace, &prompt, stream)? {
        Ok(answer) => answer,
        Err(why) => return Ok(unjudged(&why)),
    };
    Ok(action_judgement::read(&answer, acts)
        .unwrap_or_else(|| unjudged("the answer was not the object asked for")))
}
