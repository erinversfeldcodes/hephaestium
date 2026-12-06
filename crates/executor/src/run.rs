//! Running one workload: prepare a workspace, play the agent, say how it ended.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use contracts::v1alpha1::agent_runtime::Kind as AgentKind;
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{
    BaseMoved, CostTotal, DeliveryBegan, GateFinished, GateStarted, Heartbeat, Lens, Revision,
    RunRecord, Started, Step, StepFinished, StepStarted, TokenBreakdown, Workload, WorkspaceReady,
};
use heph::gate;
use heph::manifest::{self, BootstrapStep, Manifest};
use heph::process::{Ended, Go, Tail, Tick, execute, execute_with_tail};

use crate::action_judgement;
use crate::adapter::{Adapter, Stub};
use crate::agent::{self, End};
use crate::claude_code::ClaudeCode;
use crate::cli::Options;
use crate::completeness;
use crate::deliver;
use crate::diagnosis;
use crate::gap;
use crate::prepush::{self, Reading};
use crate::proof;
use crate::redact::Redactor;
use crate::review;
use crate::scan;
use crate::secrets::{self, Secrets};
use crate::skill_judgement;
use crate::stream::{Phase, Spent, Stream};
use crate::{findings, toolenv, transcript, workload};
use contracts::v1alpha1::skill_loaded;
use contracts::v1alpha1::{Budget, CostUnit};
use heph::caches;

/// How long cloning and checking out may take.
const CLONE_TIMEOUT: Duration = Duration::from_secs(600);

/// A workload that could not be run, as distinct from one that ran and failed.
#[derive(Debug)]
pub struct Refused(pub String);

impl std::fmt::Display for Refused {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<std::io::Error> for Refused {
    fn from(error: std::io::Error) -> Self {
        Self(error.to_string())
    }
}

/// What a run is made of before it begins: the options as they stand once resolved and given the
/// run's own change, the workload read, and the workspace it is to work in, which is never one
/// that is already there unless a delivery is all that is asked.
fn opened(options: &Options) -> Result<(Options, Workload, PathBuf), Refused> {
    let options = resolved(options)?;
    let text = fs::read_to_string(&options.workload)
        .map_err(|e| Refused(format!("{}: {e}", options.workload.display())))?;
    let workload = workload::read(&text)
        .map_err(|e| Refused(format!("{}: {e}", options.workload.display())))?;
    let options = with_own_change(&options, &workload.id);
    let workspace = options.work_dir.join(&workload.id);
    if workspace.exists() && !options.resume_delivery {
        return Err(Refused(format!(
            "{} already exists, and a workspace is never reused",
            workspace.display()
        )));
    }
    Ok((options, workload, workspace))
}

/// Run the workload `options` names, writing its events to `out`.
///
/// Everything that can be checked before anything happens is checked first, so
/// a workload that is refused leaves nothing behind. From the moment the first
/// event is written, whatever goes wrong is an outcome of the workload and
/// ends in a `finished` event.
///
/// # Errors
///
/// Returns why the workload could not be run, or why its events or its record
/// could not be written.
pub fn run(
    options: &Options,
    executor_version: &str,
    secrets: &Secrets,
    out: &mut impl Write,
) -> Result<(), Refused> {
    let (options, workload, workspace) = opened(options)?;
    let options = &options;
    let adapter = adapter_for(options, &workload)?;

    let redactor = secrets.redactor();
    let mut stream = Stream::new(out, &workload.id)
        .redacting(redactor.clone())
        .reaching(workload.reach.as_ref());
    stream.emit(Kind::Started(Started {
        executor_version: executor_version.to_owned(),
    }))?;
    let mut verdict: Option<Said> = None;
    // What the workload has spent on every agent it has run, so that asking the agent a
    // second time spends from the budget the first left and not from a new one.
    let spent = Cell::new(0.0_f64);
    // When the run began, so that asking the agent again is held to the time the run has left.
    let started = Instant::now();
    let deadline = deadline_of(&workload, started);
    // Which agents the run started and what each spent, when it reads its own change.
    let steps = RefCell::new(Vec::<Step>::new());
    let (outcome, reason) = match begin(options, &workload, &workspace, secrets, deadline, &mut stream)? {
        Begun::Ready {
            manifest,
            since,
            conflict,
        } => {
            // What the agent is told, when the base conflicted with the branch, includes the
            // commits that came in and the files in conflict.
            let workload = with_conflict(&workload, conflict.as_ref());
            let workload = with_branch(&workload, &manifest);
            // A review or an evaluation is held to changing nothing, so what the
            // workspace is before the agent runs is kept to compare with what it is after.
            let before = match snapshot_if_read_only(&workload, &workspace) {
                Ok(before) => before,
                Err(reason) => {
                    return finish_failed(
                        stream,
                        &workload,
                        &reason,
                        options,
                        executor_version,
                        &redactor,
                    );
                }
            };
            let ended = run_first_agent(
                adapter.as_ref(),
                &workload,
                &workspace,
                options,
                secrets,
                &spent,
                &mut stream,
            )?;
            match ended {
                End::Done if workload.reads_only() => {
                    match judged(&workload, &workspace, before.as_ref(), stream.account()) {
                        Ok(said) => {
                            verdict = Some(said);
                            (Outcome::Completed, String::new())
                        }
                        Err(reason) => (Outcome::Failed, reason),
                    }
                }
                End::Done => {
                    let asking = Asking {
                        adapter: adapter.as_ref(),
                        options,
                        secrets,
                        spent: &spent,
                        steps: &steps,
                        started,
                        deadline,
                        asked: Cell::new(false),
                    };
                    finish_first_run(
                        &asking,
                        &workload,
                        &workspace,
                        &manifest,
                        since,
                        conflict.as_ref(),
                        &mut stream,
                    )?
                }
                End::Failed(reason) => (Outcome::Failed, reason),
                End::TimedOut(reason) => (Outcome::TimedOut, reason),
                End::Cancelled => (Outcome::Failed, String::new()),
            }
        }
        Begun::Ended(outcome, reason) => (outcome, reason),
    };

    let (outcome, reason) = or_cancelled(outcome, reason);
    let with = Diagnosing {
        adapter: adapter.as_ref(),
        workload: &workload,
        workspace: &workspace,
        options,
        secrets,
    };
    diagnose_if_asked(&with, outcome, &reason, &steps, &mut stream)?;
    judge_skills_if_asked(&with, outcome, &steps, &mut stream)?;
    clean_up(&workspace);
    let mut record = stream.finish(&workload, outcome, &reason, executor_version)?;
    record.steps = steps.into_inner();
    note_what_the_run_left(&mut record, &workspace);
    keep(&mut record, verdict)?;
    write_record(&options.record, &record, &redactor)
}

/// What the run left beside its workspace that the record says: the loads it made under the
/// bounded helper, and the observations of live systems it ran.
fn note_what_the_run_left(record: &mut RunRecord, workspace: &Path) {
    record.loads = agent::loads_of(workspace);
    let refusals = crate::observe::refused(workspace)
        .into_iter()
        .map(|(name, why)| ("observation", format!("observe {name}"), why))
        .chain(
            record
                .loads
                .iter()
                .filter(|load| !load.refused.is_empty())
                .map(|load| ("load", load.command.clone(), load.refused.clone())),
        )
        .collect::<Vec<_>>();
    record
        .refused
        .extend(
            refusals
                .into_iter()
                .map(|(layer, what, why)| contracts::v1alpha1::Refused {
                    layer: layer.to_owned(),
                    what: what.chars().take(300).collect(),
                    why,
                }),
        );
    record
        .reached
        .extend(crate::observe::made(workspace).into_iter().map(|name| {
            contracts::v1alpha1::Reached {
                kind: "observation".to_owned(),
                target: name,
            }
        }));
}

/// What the call that diagnoses a run is made with.
struct Diagnosing<'a> {
    adapter: &'a dyn Adapter,
    workload: &'a Workload,
    workspace: &'a Path,
    options: &'a Options,
    secrets: &'a Secrets,
}

/// Diagnose a run that asked for it and failed or timed out. A review or an evaluation is
/// asked again by what asked for it, and a run the usage limit stopped needs no diagnosis and
/// has nothing to ask one with.
fn diagnose_if_asked<W: Write>(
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
    let mut asked = with.workload.clone();
    let limits = asked.limits.get_or_insert_with(Default::default);
    limits.timeout = Some(pbjson_types::Duration {
        seconds: diagnosis::TIMEOUT_SECONDS,
        nanos: 0,
    });
    limits.budget = Some(Budget {
        unit: CostUnit::Usd as i32,
        amount: diagnosis::BUDGET_USD,
    });
    let prompt = diagnosis::prompt(
        reason,
        &stream.time_so_far(),
        stream.account().unwrap_or("It said nothing."),
        &with.workload.known_causes,
    );
    if let Err(error) = with.adapter.prepare(&asked, directory) {
        say(&format!("the run was not diagnosed: {error}"));
        return Ok(());
    }
    let plan = with.adapter.answer_plan(&asked, directory, &prompt);
    let before = stream.costs().clone();
    let answered = beating(with.options.heartbeat, stream, |tick| {
        agent::answer(with.adapter, &asked, &plan, with.secrets, tick)
    })?;
    let (answer, costs, models) = match answered {
        Ok(answered) => answered,
        Err(why) => {
            say(&format!("the run was not diagnosed: {why}"));
            return Ok(());
        }
    };
    // What the run spent before this is the implementation's, which a record that lists steps
    // has to say.
    if steps.borrow().is_empty() && !before.is_empty() {
        steps.borrow_mut().push(Step {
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
    steps.borrow_mut().push(Step {
        kind: StepKind::Diagnosis as i32,
        lens: String::new(),
        round: 0,
        verdict: String::new(),
        costs: spent_between(&before, &now),
        models,
    });
    if let Some(found) = diagnosis::read(&answer) {
        stream.keep_diagnosis(found);
    }
    Ok(())
}

/// Judge each skill the agent loaded or was given, for a run that asked for it and ended having
/// done its work or failed at it. A run that only reads, one the usage limit stopped, and one
/// that was cancelled are not judged: the first has no change to follow a skill in, the second
/// has nothing to ask with, and the third was told to stop.
fn judge_skills_if_asked<W: Write>(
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
    let mut had: Vec<(String, String)> = Vec::new();
    for skill in stream.skills() {
        let used = match skill_loaded::Use::try_from(skill.r#use) {
            Ok(skill_loaded::Use::Loaded) => "loaded",
            Ok(skill_loaded::Use::Given) => "given",
            // What was only offered was not used, and so cannot be followed.
            _ => continue,
        };
        match had.iter_mut().find(|(name, _)| *name == skill.name) {
            Some(known) if used == "given" => used.clone_into(&mut known.1),
            Some(_) => {}
            None => had.push((skill.name.clone(), used.to_owned())),
        }
    }
    had.truncate(skill_judgement::MOST_SKILLS);
    for (name, used) in had {
        judge_skill(with, &name, &used, steps, stream)?;
    }
    Ok(())
}

/// Ask the runtime whether one skill was followed, in one short call that is a step of its
/// own. A skill whose text cannot be read is unknown, with no call. A call that fails leaves
/// the skill unjudged, and says so.
fn judge_skill<W: Write>(
    with: &Diagnosing<'_>,
    name: &str,
    used: &str,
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
    let mut asked = with.workload.clone();
    let limits = asked.limits.get_or_insert_with(Default::default);
    limits.timeout = Some(pbjson_types::Duration {
        seconds: skill_judgement::TIMEOUT_SECONDS,
        nanos: 0,
    });
    limits.budget = Some(Budget {
        unit: CostUnit::Usd as i32,
        amount: skill_judgement::BUDGET_USD,
    });
    let summary = stream.summary();
    let prompt = skill_judgement::prompt(name, &text, &summary);
    if let Err(error) = with.adapter.prepare(&asked, with.workspace) {
        say(&format!("the skill {name} was not judged: {error}"));
        return Ok(());
    }
    let plan = with.adapter.answer_plan(&asked, with.workspace, &prompt);
    let before = stream.costs().clone();
    let answered = beating(with.options.heartbeat, stream, |tick| {
        agent::answer(with.adapter, &asked, &plan, with.secrets, tick)
    })?;
    let (answer, costs, models) = match answered {
        Ok(answered) => answered,
        Err(why) => {
            say(&format!("the skill {name} was not judged: {why}"));
            return Ok(());
        }
    };
    if steps.borrow().is_empty() && !before.is_empty() {
        steps.borrow_mut().push(Step {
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
    steps.borrow_mut().push(Step {
        kind: StepKind::SkillJudgement as i32,
        lens: String::new(),
        round: 0,
        verdict: String::new(),
        costs: spent_between(&before, &now),
        models,
    });
    match skill_judgement::read(name, used, &answer, &summary) {
        Some(judgement) => stream.keep_skill_judgement(judgement),
        None => say(&format!(
            "the skill {name} was not judged: the answer was not the object asked for"
        )),
    }
    Ok(())
}

/// Told to stop while it was still working: whatever else went wrong in the stopping, this is
/// how it ended. A workload that had already completed stays completed.
fn or_cancelled(outcome: Outcome, reason: String) -> (Outcome, String) {
    if !heph::process::cancelled() || outcome == Outcome::Completed {
        return (outcome, reason);
    }
    if reason.is_empty() {
        (Outcome::Cancelled, "cancelled by a signal".to_owned())
    } else {
        (
            Outcome::Cancelled,
            format!("cancelled by a signal: {reason}"),
        )
    }
}

/// End what the run started: a gate or a script may have left something running, and nothing
/// the run started outlives it.
fn clean_up(workspace: &Path) {
    let _ = heph::process::stop_processes_under(workspace);
    heph::container::finished();
}

/// Run the agent that makes the change. A run that reads its own change says which agent is
/// running, so this one is told too.
fn run_first_agent<W: Write>(
    adapter: &dyn Adapter,
    workload: &Workload,
    workspace: &Path,
    options: &Options,
    secrets: &Secrets,
    spent: &Cell<f64>,
    stream: &mut Stream<'_, W>,
) -> Result<End, Refused> {
    let told = options.deliver
        && secrets.get(secrets::GITHUB_TOKEN).is_some()
        && reads_before_push(workload);
    if told {
        step_started(stream, StepKind::Implementation, 0, "")?;
    }
    let ended = agent::run(
        adapter,
        workload,
        workspace,
        options.heartbeat,
        secrets,
        spent,
        stream,
    )?;
    if told {
        step_finished(stream, StepKind::Implementation, 0, "", "")?;
    }
    Ok(ended)
}

/// Put the verdict that was kept, if there is one, in the record.
fn keep(record: &mut RunRecord, verdict: Option<Said>) -> Result<(), Refused> {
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
enum Said {
    Review(serde_json::Value),
    Completeness(serde_json::Value),
    Gap(contracts::v1alpha1::GapStep),
}

/// The workspace as it is before the agent of a run that must change nothing, for the
/// comparison after; nothing for a run that may change it.
fn snapshot_if_read_only(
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
fn judged(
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
    let commit = &workload
        .repository
        .as_ref()
        .expect("checked when read")
        .base_commit;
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
    let commit = &workload
        .repository
        .as_ref()
        .expect("checked when read")
        .base_commit;
    if let Some(before) = before {
        let after = review::snapshot(workspace)?;
        if let Some(changed) = review::changed_since(before, &after) {
            return Err(changed);
        }
    }
    review::verdict(workspace, commit, &review.lens)
}

/// Contain what the run starts in the container the options name, or nothing when they name none.
/// A container whose network is not limited is not started unless the operator said so.
fn contain(options: &Options) -> Result<(), Refused> {
    let container = &options.container;
    let Some(image) = &container.image else {
        heph::container::set(None);
        return Ok(());
    };
    let limited = container.network.is_some() && container.proxy.is_some();
    if !limited && !container.open {
        return Err(Refused(
            "--container needs --container-network and --container-proxy, which limit what the run can reach, or --container-open-network to say that it is not limited".to_owned(),
        ));
    }
    heph::container::set(Some(heph::container::Spec {
        image: image.clone(),
        network: container.network.clone(),
        proxy: container.proxy.clone(),
        mount: options.work_dir.clone(),
    }));
    Ok(())
}

/// The options, with what a lost run of this workload left in its own checkout as the change to
/// go on from when asked to. That checkout is cleared, so the workspace can be made.
fn with_own_change(options: &Options, id: &str) -> Options {
    let own = (options.continue_own && !options.resume_delivery)
        .then(|| {
            let run_directory = options.work_dir.parent().unwrap_or(&options.work_dir);
            heph::workspaces::clear_for_a_new_start(run_directory, id, &say)
        })
        .flatten();
    Options {
        continue_from: own
            .map(|c| (c.patch, c.attempt))
            .or_else(|| options.continue_from.clone()),
        ..options.clone()
    }
}

/// Apply the change an earlier attempt left to the fresh clone, as a patch and nothing else.
/// Returns that attempt's id when it applied. A patch that does not apply cleanly leaves the
/// clone as it was, and the run starts from the base, which the log says.
fn apply_earlier_change(
    options: &Options,
    workspace: &Path,
    tick: &mut Tick<'_>,
) -> Option<String> {
    let (patch, attempt) = options.continue_from.as_ref()?;
    let patch = patch.display().to_string();
    match git_ticking(
        &["apply", "--binary", "--whitespace=nowarn", "--", &patch],
        workspace,
        "could not apply the earlier attempt's change",
        Some(tick.reborrow()),
    ) {
        Ok(()) => {
            say(&format!("continuing the change left by attempt {attempt}"));
            Some(attempt.clone())
        }
        Err(reason) => {
            say(&format!(
                "starting from the base: the change left by attempt {attempt} does not apply: {reason}"
            ));
            None
        }
    }
}

/// End a workload that failed before its agent could run, writing its record.
fn finish_failed(
    stream: Stream<'_, impl Write>,
    workload: &Workload,
    reason: &str,
    options: &Options,
    executor_version: &str,
    redactor: &Redactor,
) -> Result<(), Refused> {
    let record = stream.finish(workload, Outcome::Failed, reason, executor_version)?;
    write_record(&options.record, &record, redactor)
}

/// When the run's own time is up, if the workload gave it any: what a stack is held to, so that
/// no command of it is given longer than is left. It belongs to the run that was started, and is
/// passed to what needs it.
fn deadline_of(workload: &Workload, started: Instant) -> Option<Instant> {
    let timeout = workload.limits.as_ref()?.timeout.as_ref()?;
    started.checked_add(Duration::new(
        u64::try_from(timeout.seconds).unwrap_or(0),
        u32::try_from(timeout.nanos).unwrap_or(0),
    ))
}

/// What a run begins with: a workspace made ready for an agent, or how the run ended before there
/// was one to give it (setup that failed, or a delivery that was all it was asked for).
enum Begun {
    Ready {
        manifest: Box<Manifest>,
        /// The commit the work is measured from.
        since: String,
        /// What the base brought in that conflicts with the branch, when it did.
        conflict: Option<Merge>,
    },
    Ended(Outcome, String),
}

fn begin<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    secrets: &Secrets,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
) -> Result<Begun, Refused> {
    if options.resume_delivery {
        let (outcome, reason) = resume_delivery(options, workload, workspace, secrets, deadline, stream)?;
        stream.resumed(&workload.id);
        return Ok(Begun::Ended(outcome, reason));
    }
    Ok(
        match prepare(options, workload, workspace, secrets, stream) {
            Ok((manifest, since, conflict)) => Begun::Ready {
                manifest: Box::new(manifest),
                since,
                conflict,
            },
            Err(reason) => Begun::Ended(Outcome::Failed, reason),
        },
    )
}

/// Deliver what an earlier run left in the workspace: the checks a run makes, the push and
/// the pull request, and no agent. The reading a run does before it pushes needs agents, so it
/// is not repeated here; the pull request is reviewed as any is.
fn resume_delivery<W: Write>(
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
    let repository = workload.repository.as_ref().expect("checked when read");
    let expected = deliver::branch_of(workload);
    let on = git_output(&["rev-parse", "--abbrev-ref", "HEAD"], workspace)?
        .trim()
        .to_owned();
    let range = format!("{}..HEAD", repository.base_commit);
    let ahead = git_output(&["rev-list", "--count", &range], workspace)?.trim() != "0";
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

/// Refuse, before the agent runs, a ticket whose key or a template whose rendering would not make
/// a branch. A revision goes on its pull request's branch and is not asked.
fn check_branch(workload: &Workload, workspace: &Path, manifest: &Manifest) -> Result<(), String> {
    if workload.revision.is_some() {
        return Ok(());
    }
    let template = manifest
        .branch
        .as_ref()
        .and_then(|branch| branch.template.as_deref());
    // The name the work will be pushed on, with the number of the start added when the ticket has
    // been started again, is what git is asked about.
    let named = deliver::restarted(&deliver::named_branch(template, workload)?, workload.restart);
    deliver::check_ref(&named, workspace)
}

/// The manifest the workspace holds for the workload, or why it cannot be read.
fn read_manifest(workload: &Workload, workspace: &Path) -> Result<Manifest, String> {
    let file = workspace.join(workload::manifest_path(workload));
    let text = fs::read_to_string(&file)
        .map_err(|e| format!("the manifest {} could not be read: {e}", file.display()))?;
    manifest::parse(&text).map_err(|e| format!("the manifest is not valid: {e:?}"))
}

/// Make the home the workspace's tools keep their packages in, one beside the workspaces so that a
/// package fetched for one run is not fetched for the next, and run the manifest's bootstrap steps
/// with them. The inner error is why the steps could not be run; the outer one, that the event of
/// the heartbeat could not be written.
fn set_up_tools<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    manifest: &Manifest,
    stream: &mut Stream<'_, W>,
) -> std::io::Result<Result<(), String>> {
    let tools = toolenv::environment(workload, workspace, |name| std::env::var(name).ok());
    if let Err(e) = fs::create_dir_all(toolenv::home(workspace)) {
        return Ok(Err(format!(
            "the home for the workspace's tools could not be made: {e}"
        )));
    }
    beating(options.heartbeat, stream, |tick| {
        bootstrap_with_caches(manifest, workspace, &tools, tick)
    })
}

/// Why a run is not started where the worker requires a container and none is set.
pub const NO_CONTAINER: &str = "this worker runs agents only in a container; start it with --container IMAGE or, knowing there is no boundary, with --uncontained";

/// Make the workspace and run the manifest's bootstrap steps in it.
///
/// Returns why the workload cannot go on, as the reason it ends failed.
fn prepare<W: Write>(
    options: &Options,
    workload: &Workload,
    workspace: &Path,
    secrets: &Secrets,
    stream: &mut Stream<'_, W>,
) -> Result<(Manifest, String, Option<Merge>), String> {
    if options.container.required && options.container.image.is_none() {
        return Err(NO_CONTAINER.to_owned());
    }
    // The clone and the merge of the base can take minutes on a large repository, and the
    // bootstrap steps longer, so each is waited for with a heartbeat written at the interval.
    let (commit, conflict, continued) = beating(options.heartbeat, stream, |tick| {
        clone(options, secrets, workload, workspace, tick)?;
        let continued = apply_earlier_change(options, workspace, tick);
        let conflict = bring_in_base(workload, workspace, tick)?;
        // A review of a pushed commit works in a fresh clone, which does not hold the file the
        // implementer wrote their account in, so the account is read from the pull request.
        if let Some(review) = workload
            .review
            .as_ref()
            .filter(|review| !review.pull_request_url.is_empty())
        {
            let token = secrets
                .get(secrets::GITHUB_TOKEN)
                .or_else(|| secrets.get(secrets::READ_TOKEN))
                .unwrap_or_default();
            deliver::fetch_description(
                &review.pull_request_url,
                workspace,
                &options.gh,
                token,
                tick,
            )?;
        }
        // A run that will push finds out now whether it can, before any agent is paid for.
        if let (true, false, Some(token)) = (
            options.deliver,
            workload.reads_only(),
            secrets.get(secrets::GITHUB_TOKEN),
        ) {
            deliver::check_push(workload, workspace, &options.gh, token, tick)?;
        }
        Ok::<_, String>((
            git_output(&["rev-parse", "HEAD"], workspace)?
                .trim()
                .to_owned(),
            conflict,
            continued,
        ))
    })
    .map_err(|e| format!("the event could not be written: {e}"))??;
    if let Some(attempt) = &continued {
        stream.continued(attempt);
    }
    stream
        .emit(Kind::WorkspaceReady(WorkspaceReady {
            path: workspace.display().to_string(),
            commit: commit.clone(),
        }))
        .map_err(|e| format!("the event could not be written: {e}"))?;

    let manifest = read_manifest(workload, workspace)?;
    check_branch(workload, workspace, &manifest)?;
    set_up_tools(options, workload, workspace, &manifest, stream)
        .map_err(|e| format!("the event could not be written: {e}"))??;
    Ok((manifest, commit, conflict))
}

/// A cache setting that is a whole number, none when it is not set, and refused by its name
/// when it is anything else.
fn whole_number_setting(name: &str) -> Result<Option<u64>, String> {
    let Some(text) = std::env::var_os(name).filter(|text| !text.is_empty()) else {
        return Ok(None);
    };
    text.to_str()
        .and_then(|text| text.trim().parse().ok())
        .map(Some)
        .ok_or_else(|| {
            format!(
                "{name} must be a whole number, not '{}'",
                text.to_string_lossy()
            )
        })
}

/// Run the manifest's bootstrap steps with the tools' caches filled from the shared ones, and
/// publish what the steps added when they all succeeded. A run that cannot have the shared
/// caches says so and fetches for itself: that is slower and no worse.
fn bootstrap_with_caches(
    manifest: &Manifest,
    workspace: &Path,
    tools: &[(String, String)],
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let home = toolenv::home(workspace);
    let shared = std::env::var_os(caches::DIRECTORY_VARIABLE)
        .map(PathBuf::from)
        .filter(|directory| !directory.as_os_str().is_empty() && !manifest.bootstrap.is_empty());
    let wait = whole_number_setting(caches::WAIT_VARIABLE)?
        .map_or(caches::DEFAULT_WAIT, Duration::from_secs);
    let limit = whole_number_setting(caches::LIMIT_VARIABLE)?
        .map_or(caches::DEFAULT_LIMIT, |gigabytes| {
            gigabytes.saturating_mul(1_000_000_000)
        });
    if let Some(shared) = &shared
        && let Err(why) = caches::fill(shared, &home, wait, tick)
    {
        say(&format!("running without the shared caches: {why}"));
    }
    for (index, step) in manifest.bootstrap.iter().enumerate() {
        bootstrap(manifest, index + 1, step, workspace, tools, tick)?;
    }
    if let Some(shared) = &shared
        && let Err(why) = caches::publish(&home, shared, limit, wait, tick)
    {
        say(&format!("what was fetched was not shared: {why}"));
    }
    Ok(())
}

/// A revision works on the branch as it is and on the base branch as it is now,
/// so what the base gained since the pull request was opened is merged in before
/// the agent starts. It is a merge commit, never a rebase, so the push that
/// delivers the revision is still a plain fast-forward of the branch.
///
/// A conflict is left in the working tree, merge unfinished, and returned: the agent
/// resolves it, and [`conclude_conflict`] commits the merge once it has.
fn bring_in_base(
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
/// The workload with the branch its work goes on, named from the manifest read before the agent
/// started: what the agent writes into the workspace afterwards is never read for it. A revision
/// keeps the branch of its pull request.
fn with_branch(workload: &Workload, manifest: &Manifest) -> Workload {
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

fn with_conflict(workload: &Workload, conflict: Option<&Merge>) -> Workload {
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
fn conclude_conflict(workspace: &Path, merge: &Merge) -> Result<String, String> {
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

/// Ask the agent, once, for the commit message it left out or wrote wrongly, when its work
/// changed the tree. It is asked in this run, within what the run has left of its budget, and
/// whatever it writes is judged afterwards by the caller: a message that is still unusable is
/// then dealt with there. An ask that fails or runs out of time changes nothing about that: the
/// work is kept and the caller settles the message it finds. The ask gets only the time the run
/// has left of the workload's timeout, and is not made when none is left.
fn ask_for_message<W: Write>(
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
fn account_for_findings<W: Write>(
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

/// Open the pull request when the run was asked to and holds the token to, and say how
/// the workload ended. The outer error is a failure to write an event.
fn deliver_if_asked<W: Write>(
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
struct Publishing<'a> {
    options: &'a Options,
    workload: &'a Workload,
    workspace: &'a Path,
    /// The manifest and the commit the change is measured from, which the red-first check is made
    /// with.
    checked: (&'a Manifest, &'a str),
    token: &'a str,
    deferred: &'a [deliver::Deferred],
    committed: &'a deliver::Committed,
    /// What the agent is asked with again, which the action judge is asked with too.
    asking: &'a Asking<'a>,
    /// What the executor holds, so that what is pushed can be read for it.
    secrets: &'a Secrets,
}

/// Judge what the run did before anything of it is published, for a run that asked for it. The
/// inner error is why the run ends instead of pushing: a call that changes or reaches something
/// the ticket did not ask for. A judge that cannot be asked or does not answer is a gap in the
/// layer and not a stop: every call is recorded as unknown, and the run goes on.
fn judge_actions_if_asked<W: Write>(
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
    let mut asked = workload.clone();
    let limits = asked.limits.get_or_insert_with(Default::default);
    limits.timeout = Some(pbjson_types::Duration {
        seconds: action_judgement::TIMEOUT_SECONDS,
        nanos: 0,
    });
    limits.budget = Some(Budget {
        unit: CostUnit::Usd as i32,
        amount: action_judgement::BUDGET_USD,
    });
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
    if let Err(error) = asking.adapter.prepare(&asked, workspace) {
        return Ok(unjudged(&error.to_string()));
    }
    let plan = asking.adapter.answer_plan(&asked, workspace, &prompt);
    let before = stream.costs().clone();
    let answered = beating(asking.options.heartbeat, stream, |tick| {
        agent::answer(asking.adapter, &asked, &plan, asking.secrets, tick)
    })?;
    let (answer, costs, models) = match answered {
        Ok(answered) => answered,
        Err(why) => return Ok(unjudged(&why)),
    };
    if asking.steps.borrow().is_empty() && !before.is_empty() {
        asking.steps.borrow_mut().push(Step {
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
    asking.steps.borrow_mut().push(Step {
        kind: StepKind::ActionJudgement as i32,
        lens: String::new(),
        round: 0,
        verdict: String::new(),
        costs: spent_between(&before, &now),
        models,
    });
    Ok(action_judgement::read(&answer, acts)
        .unwrap_or_else(|| unjudged("the answer was not the object asked for")))
}

/// Prove the tests the change added, refuse a change whose description is the one already there,
/// and push and open the pull request.
fn publish<W: Write>(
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
    stream.refuse("output", &blocked.what, &blocked.reason);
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
    let Ok(changed) = changed_files(workspace, since) else {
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

/// What carrying the work onto the base branch came to.
enum Carried {
    /// The work stands on this commit and nothing more is needed.
    Onto(String),
    /// The work and what the base gained are merged in the working tree, and the agent is to
    /// resolve what is left and reconfirm its change.
    Merged(Merge),
}

/// A change merged with what the base gained, left in the working tree for the agent.
struct Merge {
    /// The base branch's tip, which the merged work stands on.
    tip: String,
    /// What came in, one line a commit.
    commits: Vec<String>,
    /// The files both the change and the base changed.
    overlap: Vec<String>,
    /// The files where both changed the same lines, which hold conflict markers.
    conflicted: Vec<String>,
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

/// What asking the agent a second time needs, besides the workload.
struct Asking<'a> {
    adapter: &'a dyn Adapter,
    options: &'a Options,
    secrets: &'a Secrets,
    spent: &'a Cell<f64>,
    /// The agents the run started, in order, as the run record lists them.
    steps: &'a RefCell<Vec<Step>>,
    /// When the run began.
    started: Instant,
    /// When the run's time is up, if it has a limit.
    deadline: Option<Instant>,
    /// Whether the agent has already been asked for a commit message in this run: it is asked
    /// once, however many times the message is read afterwards.
    asked: Cell<bool>,
}

/// What a first run or a revision does once its agent is done: carry the work onto the base
/// branch as it is now, asking the agent to resolve what the base changed, then judge it by
/// the repository's gates and open the pull request.
fn finish_first_run<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    manifest: &Manifest,
    since: String,
    conflict: Option<&Merge>,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let (options, secrets) = (asking.options, asking.secrets);
    let delivering = options.deliver && secrets.get(secrets::GITHUB_TOKEN).is_some();
    if let Some(mut question) = stops_to_ask(workload, workspace, delivering, stream) {
        if delivering {
            draft_for_resolved(asking, workload, workspace, &mut question, stream)?;
        }
        stream.ask(&question);
        return Ok((Outcome::Blocked, blocked_reason(workload)));
    }
    // A revision whose branch conflicted with the base: what the agent resolved is committed as
    // the merge, and the files are judged against that commit and not the old head.
    let since = match conflict.map(|merge| conclude_conflict(workspace, merge)) {
        Some(Ok(merged)) => merged,
        Some(Err(reason)) => return Ok((Outcome::Failed, reason)),
        None => since,
    };
    let carried = carry_if(
        credential(options, secrets),
        delivering,
        workload,
        workspace,
        since,
        options.heartbeat,
        stream,
    )?;
    let since = match carried {
        Ok(Carried::Onto(since)) => since,
        // The base changed what the agent changed: the agent resolves the difference and
        // reconfirms its change, in this run and within its budget, and what it leaves is
        // checked before anything is judged.
        Ok(Carried::Merged(merge)) => {
            match resolve_merge(asking, workload, workspace, &merge, stream)? {
                Ok(since) => since,
                Err(ended) => return Ok(ended),
            }
        }
        Err(reason) => return Ok((Outcome::Failed, reason)),
    };
    // A run that reads before it pushes runs the gates itself, because a gate that fails is
    // handed to the implementing agent to fix, in the same rounds a reader's finding is.
    if delivering && reads_before_push(workload) {
        return read_before_push(asking, workload, workspace, manifest, &since, stream);
    }
    match run_gates(
        manifest,
        workspace,
        &since,
        secrets,
        options.heartbeat,
        asking.deadline,
        stream,
    )? {
        Ok(deferred) => deliver_if_asked(
            asking,
            workload,
            workspace,
            (manifest, &since),
            &deferred,
            stream,
        ),
        Err(failed) => Ok((Outcome::Failed, failed.summary)),
    }
}

/// Why the run ended blocked and not failed.
fn blocked_reason(workload: &Workload) -> String {
    if workload.revision.is_some() {
        "the agent cannot go on without a person's answer".to_owned()
    } else {
        "the agent has nothing to deliver, and a person is asked what to do".to_owned()
    }
}

/// What a person is asked, when the agent's work ended without anything to deliver or with
/// something it could not decide: its own question; that the base already fixes the ticket,
/// which a person closes; or, for a first run that is to deliver and changed nothing, what the
/// agent said about why. None when there is something to carry on with, or nothing to say.
fn stops_to_ask<W: Write>(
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
    let unchanged = git_output(&["status", "--porcelain"], workspace).is_ok_and(|s| s.is_empty());
    if delivering && unchanged {
        return account.map(str::to_owned);
    }
    None
}

/// When the agent found the base already fixes the ticket and left nothing changed, open the
/// draft that says so and point the question at it. A draft that cannot be opened leaves the
/// question, with why.
fn draft_for_resolved<W: Write>(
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
            scan::refusal(&found, None).replacen(
                "nothing was pushed: the change holds",
                "its description would hold",
                1
            )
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

/// Whether the run reads its own change under lenses before it pushes: it was given lenses and
/// rounds to read them in. A workload that is itself a read is never one that reads.
fn reads_before_push(workload: &Workload) -> bool {
    !workload.lenses.is_empty() && workload.prepush_rounds > 0 && !workload.reads_only()
}

/// Say that the agent of a step has started: its events follow, and this is what tells one
/// agent's from another's. The kind is the run record's, whose values the event's mirror.
fn step_started<W: Write>(
    stream: &mut Stream<'_, W>,
    kind: StepKind,
    round: i32,
    lens: &str,
) -> Result<(), Refused> {
    stream.emit(Kind::StepStarted(StepStarted {
        kind: kind as i32,
        round,
        lens: lens.to_owned(),
    }))?;
    Ok(())
}

/// Say that the agent of a step has ended, and for a reading what it ended in.
fn step_finished<W: Write>(
    stream: &mut Stream<'_, W>,
    kind: StepKind,
    round: i32,
    lens: &str,
    verdict: &str,
) -> Result<(), Refused> {
    stream.emit(Kind::StepFinished(StepFinished {
        kind: kind as i32,
        round,
        lens: lens.to_owned(),
        verdict: verdict.to_owned(),
    }))?;
    Ok(())
}

/// What a step spent: what the run had spent after it, less what it had before. The parts of a
/// token cost are taken the same way, and a step whose runtime gave none has none.
fn spent_between(
    before: &BTreeMap<(i32, i32), Spent>,
    after: &BTreeMap<(i32, i32), Spent>,
) -> Vec<CostTotal> {
    after
        .iter()
        .filter_map(|(&(unit, source), now)| {
            let was = before.get(&(unit, source)).cloned().unwrap_or_default();
            let amount = now.amount - was.amount;
            (amount > 0.0).then(|| CostTotal {
                unit,
                amount,
                source,
                breakdown: parts_between(was.breakdown.as_ref(), now.breakdown.as_ref()),
            })
        })
        .collect()
}

/// The parts of tokens a step spent: those after it, less those before. None when no part
/// grew, which is a step whose runtime did not say how its tokens were made up.
fn parts_between(
    before: Option<&TokenBreakdown>,
    after: Option<&TokenBreakdown>,
) -> Option<TokenBreakdown> {
    let now = after?;
    let was = before.copied().unwrap_or_default();
    let spent = TokenBreakdown {
        input: now.input - was.input,
        output: now.output - was.output,
        cache_creation: now.cache_creation - was.cache_creation,
        cache_read: now.cache_read - was.cache_read,
    };
    let grew = [
        spent.input,
        spent.output,
        spent.cache_creation,
        spent.cache_read,
    ]
    .iter()
    .any(|part| *part > 0.0);
    grew.then_some(spent)
}

/// Record a step: the agent that ran, for what, and what it spent.
fn note_step(
    asking: &Asking<'_>,
    kind: StepKind,
    lens: &str,
    round: i32,
    verdict: &str,
    (costs, models): (Vec<CostTotal>, Vec<String>),
) {
    asking.steps.borrow_mut().push(Step {
        kind: kind as i32,
        lens: lens.to_owned(),
        round,
        verdict: verdict.to_owned(),
        costs,
        models,
    });
}

/// The lenses the change needs, from what it changed and the components that own it, out of
/// the library the workload carries.
fn lenses_needed<'a>(
    workload: &'a Workload,
    manifest: &Manifest,
    workspace: &Path,
    since: &str,
) -> Result<Vec<&'a Lens>, String> {
    let changed = changed_files(workspace, since)?;
    let plan = heph::lenses::plan(manifest, &changed).map_err(|error| error.to_string())?;
    let needed: Vec<String> = plan.lenses.iter().map(|lens| lens.pack.clone()).collect();
    Ok(prepush::choose(&workload.lenses, &needed))
}

/// How long to wait before a reader that could not run is started again: an outage of the API
/// is waited out and not spent in three attempts at once. `HEPH_READER_RETRY_WAIT_MS`, ten
/// seconds if it is not set, and a stop is noticed while waiting.
fn wait_before_trying_again() {
    let wait = environment("HEPH_READER_RETRY_WAIT_MS")
        .and_then(|text| text.parse::<u64>().ok())
        .unwrap_or(10_000);
    let deadline = std::time::Instant::now() + Duration::from_millis(wait);
    while std::time::Instant::now() < deadline && !heph::process::cancelled() {
        std::thread::sleep(Duration::from_millis(100).min(Duration::from_millis(wait)));
    }
}

/// What the run says when the rounds were used up and a lens that blocks had not approved.
fn not_pushed(unsatisfied: &[(String, prepush::Outcome)], rounds: i32) -> String {
    let mut details = Vec::new();
    for (pack, outcome) in unsatisfied {
        match outcome {
            prepush::Outcome::Revise(findings) => {
                let titles: Vec<&str> = findings.iter().map(|f| f.title.as_str()).collect();
                details.push(format!("lens {pack} found: {}", titles.join("; ")));
            }
            prepush::Outcome::Unread(reason) => {
                details.push(format!("lens {pack} gave no approval: {reason}"));
            }
            prepush::Outcome::Approved => {}
        }
    }
    format!(
        "the change was read under its lenses for {rounds} round(s) and a lens that blocks did not approve it, so: {}. Nothing was pushed, and the workspace is kept.",
        details.join("; ")
    )
}

/// Read the change under every lens it needs before it is pushed, and push it only when each
/// lens that blocks has approved the commit about to be pushed. What blocks goes back to the
/// implementing agent, the gates run again on what it changed, and the commit is rewritten, in
/// as many rounds as the workload allows. A change that is still blocked when they are used
/// up is not pushed.
#[allow(
    clippy::too_many_lines,
    reason = "one loop, read top to bottom: read, decide, revise, gate, amend, push"
)]
fn read_before_push<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    manifest: &Manifest,
    since: &str,
    stream: &mut Stream<'_, W>,
) -> Result<(Outcome, String), Refused> {
    let (options, secrets) = (asking.options, asking.secrets);
    let Some(token) = secrets.get(secrets::GITHUB_TOKEN) else {
        return Ok((Outcome::Failed, "no token to push with".to_owned()));
    };
    // Everything spent so far is the implementation's.
    let mut marked = stream.costs().clone();
    note_step(
        asking,
        StepKind::Implementation,
        "",
        0,
        "",
        (
            spent_between(&BTreeMap::new(), &marked),
            stream.step_models(),
        ),
    );

    // The gates come first, and a gate that fails is not the end of the run: the agent is
    // resumed, told what the gate printed as data, and the gates run again, for as many turns
    // as there are rounds.
    let mut fixes = 0;
    let mut deferred = loop {
        match run_gates(
            manifest,
            workspace,
            since,
            secrets,
            options.heartbeat,
            asking.deadline,
            stream,
        )? {
            Ok(deferred) => break deferred,
            Err(failed) => {
                if fixes >= workload.prepush_rounds || heph::process::cancelled() {
                    return Ok((Outcome::Failed, failed.with_output()));
                }
                fixes += 1;
                let asked = prepush::as_revision(workload, fixes, failed.checks);
                step_started(stream, StepKind::Revision, fixes, "")?;
                let ended = agent::run(
                    asking.adapter,
                    &asked,
                    workspace,
                    options.heartbeat,
                    secrets,
                    asking.spent,
                    stream,
                )?;
                step_finished(stream, StepKind::Revision, fixes, "", "")?;
                match ended {
                    End::Done => {}
                    End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                    End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                    End::Cancelled => return Ok((Outcome::Failed, String::new())),
                }
                let now = stream.costs().clone();
                note_step(
                    asking,
                    StepKind::Revision,
                    "",
                    fixes,
                    "",
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
            }
        }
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
        return Ok((
            Outcome::Completed,
            "nothing to bring in: the branch already holds the base branch".to_owned(),
        ));
    }
    // A merge of the base alone has no change of the agent's to read.
    let merge_only = committed.kind == deliver::Kind::MergeOnly;
    let reading = Reading {
        adapter: asking.adapter,
        heartbeat: options.heartbeat,
        secrets,
        spent: asking.spent,
    };
    let rounds = if merge_only {
        0
    } else {
        workload.prepush_rounds
    };
    let mut round = 1;
    loop {
        if merge_only {
            break;
        }
        if heph::process::cancelled() {
            return Ok((
                Outcome::Failed,
                "cancelled while the change was being read".to_owned(),
            ));
        }
        let head = match git_output(&["rev-parse", "HEAD"], workspace) {
            Ok(head) => head.trim().to_owned(),
            Err(reason) => return Ok((Outcome::Failed, reason)),
        };
        let chosen = match lenses_needed(workload, manifest, workspace, since) {
            Ok(chosen) => chosen,
            Err(reason) => return Ok((Outcome::Failed, reason)),
        };

        // Every chosen lens reads the commit, each with a fresh agent.
        let mut unsatisfied: Vec<(String, prepush::Outcome)> = Vec::new();
        for lens in chosen {
            // A reader that could not run is tried again in this round, so an outage of the
            // API does not use up a round that is the implementing agent's chance to fix what
            // the readers find. A verdict that was given is the reader's judgement and is not.
            let mut tries = 1;
            let said = loop {
                step_started(stream, StepKind::Review, round, &lens.pack)?;
                let said = prepush::read(&reading, workload, lens, workspace, &head, stream)?;
                let now = stream.costs().clone();
                let verdict = said
                    .as_ref()
                    .ok()
                    .and_then(|value| value["verdict"].as_str())
                    .unwrap_or_default();
                step_finished(stream, StepKind::Review, round, &lens.pack, verdict)?;
                note_step(
                    asking,
                    StepKind::Review,
                    &lens.pack,
                    round,
                    verdict,
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
                let again = match &said {
                    Err(none) => {
                        tries < prepush::TRIES
                            && none.retryable()
                            && !heph::process::cancelled()
                    }
                    Ok(_) => false,
                };
                if !again {
                    break said;
                }
                tries += 1;
                wait_before_trying_again();
            };
            // A lens that does not block is read and reported, and never stops the push.
            let outcome = prepush::outcome(&said);
            // What a lens found is kept as it was found, and says what became of what it found
            // the round before. A reading that gave no verdict says nothing of either.
            match &outcome {
                prepush::Outcome::Approved => stream.keep_reading(&lens.pack, round, &[]),
                prepush::Outcome::Revise(found) => stream.keep_reading(&lens.pack, round, found),
                prepush::Outcome::Unread(_) => {}
            }
            if prepush::blocks(lens) && !matches!(outcome, prepush::Outcome::Approved) {
                unsatisfied.push((lens.pack.clone(), outcome));
            }
        }
        if unsatisfied.is_empty() {
            break;
        }
        if round >= rounds {
            return Ok((Outcome::Failed, not_pushed(&unsatisfied, rounds)));
        }

        // What blocks goes back to the implementing agent, as data. A lens that could not
        // review has nothing to send back, so it is read again in the next round.
        let findings: Vec<(&str, Vec<prepush::Finding>)> = unsatisfied
            .iter()
            .filter_map(|(pack, outcome)| match outcome {
                prepush::Outcome::Revise(found) => Some((pack.as_str(), found.clone())),
                _ => None,
            })
            .collect();
        if !findings.is_empty() {
            let asked = prepush::as_revision(workload, round, prepush::failures(&findings));
            step_started(stream, StepKind::Revision, round, "")?;
            let ended = agent::run(
                asking.adapter,
                &asked,
                workspace,
                options.heartbeat,
                secrets,
                asking.spent,
                stream,
            )?;
            step_finished(stream, StepKind::Revision, round, "", "")?;
            match ended {
                End::Done => {}
                End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                End::Cancelled => return Ok((Outcome::Failed, String::new())),
            }
            let now = stream.costs().clone();
            note_step(
                asking,
                StepKind::Revision,
                "",
                round,
                "",
                (spent_between(&marked, &now), stream.step_models()),
            );
            marked = now;
            // A fix can break a gate: an unformatted file after the last edit is enough. As for
            // the first change, what the gate printed goes back to the agent instead of ending
            // the run with the work lost, once for each round, and the gates then decide.
            let mut handed_back = false;
            loop {
                let failed = match run_gates(
                    manifest,
                    workspace,
                    since,
                    secrets,
                    options.heartbeat,
                    asking.deadline,
                    stream,
                )? {
                    Ok(still_deferred) => {
                        deferred = still_deferred;
                        break;
                    }
                    Err(failed) => failed,
                };
                if handed_back || heph::process::cancelled() {
                    return Ok((Outcome::Failed, failed.with_output()));
                }
                handed_back = true;
                let asked = prepush::as_revision(workload, round, failed.checks);
                step_started(stream, StepKind::Revision, round, "")?;
                let ended = agent::run(
                    asking.adapter,
                    &asked,
                    workspace,
                    options.heartbeat,
                    secrets,
                    asking.spent,
                    stream,
                )?;
                step_finished(stream, StepKind::Revision, round, "", "")?;
                match ended {
                    End::Done => {}
                    End::Failed(reason) => return Ok((Outcome::Failed, reason)),
                    End::TimedOut(reason) => return Ok((Outcome::TimedOut, reason)),
                    End::Cancelled => return Ok((Outcome::Failed, String::new())),
                }
                let now = stream.costs().clone();
                note_step(
                    asking,
                    StepKind::Revision,
                    "",
                    round,
                    "",
                    (spent_between(&marked, &now), stream.step_models()),
                );
                marked = now;
            }
            ask_for_message(asking, workload, workspace, stream)?;
            if let Err(reason) = deliver::settle_message(workload, workspace)
                .and_then(|()| deliver::amend_locally(&committed, workspace))
            {
                return Ok((Outcome::Failed, reason));
            }
        }
        round += 1;
    }

    publish(
        &Publishing {
            options,
            workload,
            workspace,
            checked: (manifest, since),
            token,
            deferred: &deferred,
            committed: &committed,
            asking,
            secrets,
        },
        stream,
    )
}

/// Ask the agent to resolve what the base changed and reconfirm its change, and check what it
/// left. The inner error is how the run ended, when it did not go on.
fn resolve_merge<W: Write>(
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
fn carry_if<W: Write>(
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

/// Arguments for a git command that makes a commit or a merge, with an identity of its own
/// so that nothing depends on the checkout's configuration.
fn with_identity<'a>(args: &[&'a str]) -> Vec<&'a str> {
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

/// The exit code of a git command, for one whose failure is an answer.
fn git_exit(args: &[&str], directory: &Path) -> Result<i32, String> {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    match execute(&command, directory, CLONE_TIMEOUT, true, say) {
        Ok((Ended::Exited(code), _)) => Ok(code),
        _ => Err(format!("git {} could not be run", args.join(" "))),
    }
}

/// What a git command wrote to standard output.
fn git_output(args: &[&str], directory: &Path) -> Result<String, String> {
    let mut command = vec!["git".to_owned()];
    command.extend(args.iter().map(|a| (*a).to_owned()));
    match execute(&command, directory, CLONE_TIMEOUT, true, say) {
        Ok((Ended::Exited(0), Some(bytes))) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        _ => Err(format!("git {} failed", args.join(" "))),
    }
}

/// Where the environment is read from, for what a gate needs and whether the
/// toolchain is already entered.
fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// How many of its last lines a gate that failed is remembered by, and how many bytes of them.
const GATE_TAIL_LINES: usize = 60;
const GATE_TAIL_BYTES: usize = 4_000;
/// How many of a gate's last lines the run record keeps for the dashboard.
const GATE_RECORD_LINES: usize = 40;

/// Gates that did not pass: what the run says, and each one that did not with what it printed
/// last, so the implementing agent can be told.
struct GatesFailed {
    summary: String,
    checks: Vec<contracts::v1alpha1::FailedCheck>,
}

impl GatesFailed {
    /// What the run says when it ends on them: the summary, and what each printed.
    fn with_output(&self) -> String {
        let mut text = self.summary.clone();
        for check in self.checks.iter().filter(|check| !check.excerpt.is_empty()) {
            let _ = write!(text, "\n{} printed:\n{}", check.name, check.excerpt);
        }
        text
    }
}

/// A gate that did not pass, as the implementing agent is told of it.
fn failed_gate(name: &str, result: String, excerpt: String) -> contracts::v1alpha1::FailedCheck {
    contracts::v1alpha1::FailedCheck {
        name: format!("gate {name}"),
        result,
        excerpt,
    }
}

/// The last of what a gate printed, cut to what is worth keeping.
fn gate_tail(tail: &heph::process::Tail) -> String {
    let text = tail.text();
    if text.len() <= GATE_TAIL_BYTES {
        return text;
    }
    let mut start = text.len() - GATE_TAIL_BYTES;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    text[start..].to_owned()
}

/// Run `wait` with a tick that writes a heartbeat to the stream at `every`, so that a wait with
/// a process to tick on is not taken for a run that went silent. A heartbeat that cannot be
/// written stops the wait, which then ends as cancelled, and is the error returned.
fn beating<W: Write, T>(
    every: Duration,
    stream: &mut Stream<'_, W>,
    wait: impl FnOnce(&mut Tick<'_>) -> T,
) -> Result<T, std::io::Error> {
    let mut write_failed: Option<std::io::Error> = None;
    let mut beat = || match stream.emit(Kind::Heartbeat(Heartbeat {})) {
        Ok(()) => heph::process::Go::On,
        Err(error) => {
            write_failed = Some(error);
            heph::process::Go::Stop
        }
    };
    let result = wait(&mut Tick {
        every,
        call: &mut beat,
    });
    write_failed.map_or(Ok(result), Err)
}

/// Run one gate. One the workspace could not run, or that timed out, that the repository says a
/// check on the pull request runs too, is left to that check.
#[expect(
    clippy::too_many_arguments,
    reason = "each says one separate thing: which gate, where, what changed, what it may be given, where its output goes, and what to do while it runs"
)]
fn run_one_gate(
    manifest: &Manifest,
    name: &str,
    declared: &heph::manifest::Gate,
    workspace: &Path,
    changed: &[String],
    secrets: &Secrets,
    printed: &heph::process::Tail,
    tick: heph::process::Tick<'_>,
) -> Result<gate::GateResult, gate::NotRun> {
    // A gate's secret is the one the executor holds, or else the environment's.
    let lookup = |variable: &str| {
        secrets
            .gate(variable)
            .map(str::to_owned)
            .or_else(|| environment(variable))
    };
    let command = gate::command_for(manifest, declared, lookup);
    match gate::run_named_with_tail(
        manifest,
        name,
        Some(changed),
        workspace,
        lookup,
        say,
        Some(printed),
        Some(tick),
    ) {
        Err(gate::NotRun::Missing(missing)) => gate::deferred(
            name,
            declared,
            command,
            0,
            format!(
                "what it needs is not set: {}",
                gate::describe_missing(&missing)
            ),
        )
        .map_or_else(|| Err(gate::NotRun::Missing(missing)), Ok),
        Ok(result) if result.outcome == gate::Outcome::TimedOut => gate::deferred(
            name,
            declared,
            result.command.clone(),
            result.duration_ms,
            format!(
                "timed out after {}s{}",
                declared.timeout_seconds,
                load_note()
            ),
        )
        .map_or(Ok(result), Ok),
        other => other,
    }
}

/// What to add to a timeout so that a slow machine reads as slow: the load average the worker
/// saw when it stopped the command.
fn load_note() -> String {
    format!("; {}", heph::process::load_average_sentence())
}

/// Run every gate the manifest declares in the workspace, in name order, and
/// say what each did.
///
/// Every gate runs even if an earlier one failed, so a failure shows all that is
/// wrong at once. The outer error is a failure to write an event. The inner
/// result is the workload's: why it failed, if any gate did, and what each that
/// failed printed last. A heartbeat is written every `heartbeat` while a gate runs, so a gate
/// that takes minutes is not taken for a run that went silent.
fn run_gates<W: Write>(
    manifest: &Manifest,
    workspace: &Path,
    since: &str,
    secrets: &Secrets,
    heartbeat: Duration,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
) -> Result<Result<Vec<deliver::Deferred>, GatesFailed>, Refused> {
    let began = Instant::now();
    let ran = run_gates_untimed(
        manifest, workspace, since, secrets, heartbeat, deadline, stream,
    );
    stream.add_time(Phase::Gates, began);
    ran
}

fn run_gates_untimed<W: Write>(
    manifest: &Manifest,
    workspace: &Path,
    since: &str,
    secrets: &Secrets,
    heartbeat: Duration,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
) -> Result<Result<Vec<deliver::Deferred>, GatesFailed>, Refused> {
    let changed = match changed_files(workspace, since) {
        Ok(changed) => changed,
        Err(reason) => {
            return Ok(Err(GatesFailed {
                summary: reason,
                checks: Vec::new(),
            }));
        }
    };

    let mut failures = Vec::new();
    let mut checks: Vec<contracts::v1alpha1::FailedCheck> = Vec::new();
    let mut deferred = Vec::new();
    for (name, declared) in &manifest.gates {
        if heph::process::cancelled() {
            break;
        }
        stream.emit(Kind::GateStarted(GateStarted { name: name.clone() }))?;
        // What the gate prints is shown as it was, and the last of it is kept in case the gate
        // fails.
        let printed = heph::process::Tail::new(GATE_TAIL_LINES);
        let outcome = beating(heartbeat, stream, |tick| {
            run_one_gate(
                manifest,
                name,
                declared,
                workspace,
                &changed,
                secrets,
                &printed,
                tick.reborrow(),
            )
        })?;
        match outcome {
            Ok(result) => {
                if matches!(
                    result.outcome,
                    gate::Outcome::Failed | gate::Outcome::TimedOut
                ) {
                    let load = if result.outcome == gate::Outcome::TimedOut {
                        load_note()
                    } else {
                        String::new()
                    };
                    failures.push(format!("gate {name} {}{load}", result.outcome));
                    checks.push(failed_gate(
                        name,
                        result.outcome.to_string(),
                        gate_tail(&printed),
                    ));
                }
                if let (gate::Outcome::Deferred, Some(check), Some(reason)) =
                    (result.outcome, &result.ci_check, &result.reason)
                {
                    deferred.push(deliver::Deferred {
                        gate: name.clone(),
                        reason: reason.clone(),
                        ci_check: check.clone(),
                    });
                }
                let value = serde_json::to_value(&result).map_err(|e| Refused(e.to_string()))?;
                let result = serde_json::from_value(value).map_err(|e| Refused(e.to_string()))?;
                let (output, omitted) = printed.last(GATE_RECORD_LINES);
                stream.emit_gate(
                    GateFinished {
                        name: name.clone(),
                        result: Some(result),
                    },
                    output,
                    u32::try_from(omitted).unwrap_or(u32::MAX),
                )?;
            }
            Err(gate::NotRun::Could(gate::CouldNotRun::Cancelled)) => break,
            Err(error) => {
                failures.push(format!("gate {name} could not be run: {error}"));
                checks.push(failed_gate(
                    name,
                    "could not be run".to_owned(),
                    error.to_string(),
                ));
            }
        }
    }
    run_stack(
        manifest,
        workspace,
        secrets,
        heartbeat,
        deadline,
        stream,
        (&mut failures, &mut checks),
    )?;
    if heph::process::cancelled() {
        failures.push("cancelled while the gates ran".to_owned());
    }
    Ok(if failures.is_empty() {
        Ok(deferred)
    } else {
        Err(GatesFailed {
            summary: failures.join("; "),
            checks,
        })
    })
}

/// Run the repository's stack as a gate called `stack`, after the others have passed: start it,
/// reach it, drive its journey, keep the evidence and stop it. A stack that fails is a failed
/// gate; one the machine cannot run is a skipped gate that says why.
fn run_stack<W: Write>(
    manifest: &Manifest,
    workspace: &Path,
    secrets: &Secrets,
    heartbeat: Duration,
    deadline: Option<Instant>,
    stream: &mut Stream<'_, W>,
    (failures, checks): (&mut Vec<String>, &mut Vec<contracts::v1alpha1::FailedCheck>),
) -> Result<(), Refused> {
    // A stack is started for a change whose other gates passed, and not for one being stopped.
    let Some(declared) = manifest.stack.as_ref().filter(|_| failures.is_empty()) else {
        return Ok(());
    };
    if heph::process::cancelled() {
        return Ok(());
    }
    let name = crate::stack::GATE;
    stream.emit(Kind::GateStarted(GateStarted {
        name: name.to_owned(),
    }))?;
    let printed = heph::process::Tail::new(GATE_TAIL_LINES);
    let ran = beating(heartbeat, stream, |tick| {
        crate::stack::run(
            manifest,
            declared,
            workspace,
            |variable| {
                secrets
                    .gate(variable)
                    .map(str::to_owned)
                    .or_else(|| environment(variable))
            },
            &crate::stack::provided(),
            deadline,
            &printed,
            tick.reborrow(),
        )
    })?;
    if let Some(reason) = &ran.failure {
        failures.push(format!("gate {name}: {reason}"));
        checks.push(failed_gate(name, "failed".to_owned(), gate_tail(&printed)));
    }
    let value = serde_json::to_value(&ran.result).map_err(|e| Refused(e.to_string()))?;
    let result = serde_json::from_value(value).map_err(|e| Refused(e.to_string()))?;
    let (output, omitted) = printed.last(GATE_RECORD_LINES);
    stream.emit_gate(
        GateFinished {
            name: name.to_owned(),
            result: Some(result),
        },
        output,
        u32::try_from(omitted).unwrap_or(u32::MAX),
    )?;
    Ok(())
}

/// The files the workspace differs from the base commit by: those changed and
/// those new, and not those git ignores.
fn changed_files(workspace: &Path, base: &str) -> Result<Vec<String>, String> {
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

/// The credential the run's git commands that reach the host use: the token that pushes, or
/// failing that the read-only one, which is all a run that pushes nothing holds.
fn credential<'a>(options: &'a Options, secrets: &'a Secrets) -> deliver::Credential<'a> {
    deliver::Credential {
        gh: &options.gh,
        token: secrets
            .get(secrets::GITHUB_TOKEN)
            .or_else(|| secrets.get(secrets::READ_TOKEN)),
    }
}

fn clone(
    options: &Options,
    secrets: &Secrets,
    workload: &Workload,
    workspace: &Path,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let repository = workload.repository.as_ref().expect("checked when read");
    let source = options.source.clone().unwrap_or_else(|| {
        format!(
            "https://github.com/{}/{}.git",
            repository.owner, repository.name
        )
    });

    fs::create_dir_all(&options.work_dir)
        .map_err(|e| format!("could not create {}: {e}", options.work_dir.display()))?;
    let target = workspace.display().to_string();
    credential(options, secrets).git(
        &["clone", "--no-checkout", "--", &source, &target],
        &options.work_dir,
        "could not clone",
        tick,
    )?;
    git_ticking(
        &[
            "-c",
            "advice.detachedHead=false",
            "checkout",
            "--detach",
            &repository.base_commit,
        ],
        workspace,
        "could not check out the base commit in the clone",
        Some(tick.reborrow()),
    )?;

    // Where the agent leaves its commit message is never a change.
    let exclude = workspace.join(".git/info/exclude");
    let mut text = fs::read_to_string(&exclude).unwrap_or_default();
    text.push('\n');
    text.push_str(deliver::MESSAGE_FILE);
    text.push('\n');
    text.push_str(deliver::RESOLUTION_FILE);
    text.push('\n');
    text.push_str(deliver::QUESTION_FILE);
    text.push('\n');
    text.push_str(deliver::DESCRIPTION_FILE);
    text.push('\n');
    text.push_str(review::VERDICT_FILE);
    text.push('\n');
    text.push_str(completeness::VERDICT_FILE);
    text.push('\n');
    text.push_str(gap::STEP_FILE);
    text.push('\n');
    text.push_str(findings::FILE);
    text.push('\n');
    fs::write(&exclude, text)
        .map_err(|e| format!("could not keep the commit message out of the changes: {e}"))
}

/// Where what a command says about itself goes: standard error, because
/// standard output carries only events.
///
/// What it says has the value of every secret taken out, once [`keep_out_of_the_log`] has
/// said which they are.
pub fn say(message: &str) {
    eprintln!("{}", for_the_log(message));
}

static LOGGED: std::sync::OnceLock<Redactor> = std::sync::OnceLock::new();

/// Take the value of every secret `secrets` holds out of everything [`say`] writes from now on.
/// Called once, before anything is run; a second call changes nothing.
pub fn keep_out_of_the_log(secrets: &Secrets) {
    let _ = LOGGED.set(secrets.redactor());
}

/// `message` as the executor's own log says it.
#[must_use]
pub fn for_the_log(message: &str) -> String {
    LOGGED
        .get()
        .map_or_else(|| message.to_owned(), |redactor| redactor.text(message))
}

fn git(args: &[&str], directory: &Path, what: &str) -> Result<(), String> {
    git_ticking(args, directory, what, None)
}

/// [`git`], calling `tick` at its interval for as long as the command runs, for one that can
/// take long enough to be taken for a run that went silent.
fn git_ticking(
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

/// How long to wait before each new try of a bootstrap step that failed on the network. A
/// dropped connection to a package registry is usually back within seconds, so the first wait is
/// short; a registry that is still down after that is likelier in a brief outage than a blip, so
/// the second is four times longer. Two more tries in all keep the 25 seconds spent waiting
/// small against the run's 30 minutes, and a longer outage is better failed than held for.
const RETRY_WAITS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(20)];

/// Whether what a failed step printed says the network dropped it, and not that the step is wrong.
fn failed_on_the_network(output: &str) -> bool {
    let output = output.to_lowercase();
    [
        "econnreset",
        "econnrefused",
        "etimedout",
        "eai_again",
        "enotfound",
        "socket hang up",
        "network socket disconnected",
        "could not resolve host",
        "connection reset",
        "connection refused",
        "connection timed out",
        "tls handshake timeout",
        ":nxdomain",
    ]
    .iter()
    .any(|sign| output.contains(sign))
}

/// Wait `wait`, calling `tick` every `tick.every` so the run keeps sending its heartbeat. `sleep`
/// is how time passes, so that a test need not wait. Says whether to carry on.
fn pause(wait: Duration, tick: &mut Tick<'_>, mut sleep: impl FnMut(Duration)) -> Go {
    let mut left = wait;
    while !left.is_zero() {
        if matches!((tick.call)(), Go::Stop) {
            return Go::Stop;
        }
        let slice = left.min(tick.every.max(Duration::from_millis(1)));
        sleep(slice);
        left -= slice;
    }
    Go::On
}

/// Run `attempt` (which gives its failure and what the step last printed), and again after each
/// of `waits` while it fails on the network, saying so each time.
fn retrying(
    waits: &[Duration],
    tick: &mut Tick<'_>,
    mut sleep: impl FnMut(Duration),
    mut attempt: impl FnMut(&mut Tick<'_>) -> Result<(), (String, String)>,
) -> Result<(), String> {
    let mut waits = waits.iter();
    loop {
        let (failure, printed) = match attempt(tick) {
            Ok(()) => return Ok(()),
            Err(failed) => failed,
        };
        let Some(wait) = waits.next().filter(|_| failed_on_the_network(&printed)) else {
            return Err(failure);
        };
        say(&format!(
            "{failure}, on the network; trying again in {} seconds",
            wait.as_secs()
        ));
        if matches!(pause(*wait, tick, &mut sleep), Go::Stop) {
            return Err(failure);
        }
    }
}

fn bootstrap(
    manifest: &Manifest,
    number: usize,
    step: &BootstrapStep,
    workspace: &Path,
    tools: &[(String, String)],
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    retrying(&RETRY_WAITS, tick, std::thread::sleep, |tick| {
        let tail = Tail::new(40);
        bootstrap_once(manifest, number, step, workspace, tools, &tail, tick)
            .map_err(|failure| (failure, tail.text()))
    })
}

fn bootstrap_once(
    manifest: &Manifest,
    number: usize,
    step: &BootstrapStep,
    workspace: &Path,
    tools: &[(String, String)],
    tail: &Tail,
    tick: &mut Tick<'_>,
) -> Result<(), String> {
    let directory: PathBuf = match &step.root {
        Some(root) => workspace.join(root),
        None => workspace.to_path_buf(),
    };
    let described = format!("bootstrap step {number} (`{}`)", step.run.join(" "));
    let said = RefCell::new(String::new());
    let executed = heph::container::contained(|| {
        execute_with_tail(
            &heph::container::wrap(
                &gate::wrap(manifest, &step.run, environment),
                &directory,
                tools,
            ),
            &directory,
            Duration::from_secs(step.timeout_seconds),
            false,
            tools,
            |message| {
                say(message);
                message.clone_into(&mut said.borrow_mut());
            },
            Some(tail),
            Some(tick.reborrow()),
        )
    });
    match executed {
        Ok((Ended::Exited(0), _)) => Ok(()),
        Ok((Ended::Exited(code), _)) => Err(format!("{described} exited with code {code}")),
        Ok((Ended::TimedOut, _)) => Err(format!(
            "{described} timed out after {} seconds",
            step.timeout_seconds
        )),
        Ok((Ended::Cancelled, _)) => Err(format!("{described} was cancelled")),
        Ok((Ended::NotRun(_), _)) => Err(format!(
            "{described} could not be started: {}",
            said.into_inner()
        )),
        Err(error) => Err(format!("{described}: {error}")),
    }
}

/// Write the record, with the value of every secret held taken out of it.
fn write_record(path: &Path, record: &RunRecord, redactor: &Redactor) -> Result<(), Refused> {
    // Every record is written here, so none leaves without saying what it ran under.
    let mut record = record.clone();
    record.provenance = Some(crate::provenance::of(&record));
    let record = &record;
    let mut text = serde_json::to_string_pretty(record).map_err(|e| Refused(e.to_string()))?;
    if !redactor.is_empty() {
        let mut value = serde_json::to_value(record).map_err(|e| Refused(e.to_string()))?;
        // A record that holds no secret is written as it was made.
        if redactor.json(&mut value) {
            text = serde_json::to_string_pretty(&value).map_err(|e| Refused(e.to_string()))?;
        }
    }
    fs::write(path, text + "\n").map_err(|e| {
        Refused(format!(
            "the record could not be written to {}: {e}",
            path.display()
        ))
    })
}

/// The options with every path made absolute, once. A relative path means
/// relative to where the executor was started, and every command the executor
/// runs, from the work directory or from the workspace, must mean the same by it.
fn resolved(options: &Options) -> Result<Options, Refused> {
    let absolute = |path: &Path| {
        std::path::absolute(path).map_err(|e| Refused(format!("{}: {e}", path.display())))
    };
    let mut resolved = options.clone();
    resolved.work_dir = absolute(&options.work_dir)?;
    contain(&resolved)?;
    resolved.transcript = options.transcript.as_deref().map(absolute).transpose()?;
    if let Some(source) = &options.source
        && Path::new(source).exists()
    {
        resolved.source = Some(absolute(Path::new(source))?.display().to_string());
    }
    Ok(resolved)
}

/// The adapter the options select. A transcript is checked before anything
/// runs, and played by printing it.
fn adapter_for(options: &Options, workload: &Workload) -> Result<Box<dyn Adapter>, Refused> {
    if let Some(path) = &options.transcript {
        let text =
            fs::read_to_string(path).map_err(|e| Refused(format!("{}: {e}", path.display())))?;
        transcript::check(&text).map_err(|e| Refused(format!("{}: {e}", path.display())))?;
        return Ok(Box::new(Stub {
            command: vec!["cat".to_owned(), path.display().to_string()],
            env_names: vec!["PATH".to_owned()],
        }));
    }
    if let Some(command) = &options.agent_command {
        return Ok(Box::new(Stub {
            command: command.clone(),
            env_names: options.agent_env.clone(),
        }));
    }
    let kind = workload.runtime.as_ref().map_or(0, |runtime| runtime.kind);
    match AgentKind::try_from(kind) {
        Ok(AgentKind::ClaudeCode) => Ok(Box::new(ClaudeCode)),
        Ok(other) => Err(Refused(format!(
            "no adapter exists yet for the {other:?} runtime: pass --transcript or --agent-command for development"
        ))),
        Err(_) => Err(Refused("the workload names no agent runtime".to_owned())),
    }
}

#[cfg(test)]
mod bootstrap_retry_tests {
    use super::*;
    use std::cell::{Cell, RefCell};

    const NETWORK: &str = "npm ERR! code ECONNRESET";

    /// Run `retrying` over `outcomes` (one per try, the last repeated), with no real waiting.
    /// Gives the result, the tries made, the waits slept, and the heartbeats written.
    fn drive(
        outcomes: &[Result<(), (&str, &str)>],
        every: Duration,
    ) -> (Result<(), String>, usize, Vec<Duration>, usize) {
        let tries = Cell::new(0);
        let slept = RefCell::new(Vec::new());
        let beats = Cell::new(0);
        let mut beat = || {
            beats.set(beats.get() + 1);
            Go::On
        };
        let mut tick = Tick {
            every,
            call: &mut beat,
        };
        let result = retrying(
            &RETRY_WAITS,
            &mut tick,
            |wait| slept.borrow_mut().push(wait),
            |_| {
                let at = tries.get().min(outcomes.len() - 1);
                tries.set(tries.get() + 1);
                outcomes[at].map_err(|(failure, printed)| (failure.to_owned(), printed.to_owned()))
            },
        );
        (result, tries.get(), slept.into_inner(), beats.get())
    }

    #[test]
    fn a_step_that_fails_once_with_a_network_error_and_then_succeeds_does_not_fail_the_run() {
        let (result, tries, slept, _) = drive(
            &[Err(("exited with code 202", NETWORK)), Ok(())],
            Duration::from_secs(5),
        );
        assert_eq!(result, Ok(()));
        assert_eq!(tries, 2);
        assert_eq!(slept.iter().sum::<Duration>(), Duration::from_secs(5));
    }

    #[test]
    fn a_step_that_keeps_failing_on_the_network_is_tried_three_times_after_waits_of_5_then_20() {
        let (result, tries, slept, _) = drive(
            &[Err(("exited with code 202", NETWORK))],
            Duration::from_secs(60),
        );
        assert_eq!(result, Err("exited with code 202".to_owned()));
        assert_eq!(tries, 3);
        assert_eq!(
            slept,
            [Duration::from_secs(5), Duration::from_secs(20)].to_vec()
        );
    }

    #[test]
    fn a_step_that_fails_for_another_reason_is_run_once() {
        let (result, tries, slept, _) = drive(
            &[Err(("exited with code 1", "error: test failed"))],
            Duration::from_secs(5),
        );
        assert!(result.is_err());
        assert_eq!(tries, 1);
        assert_eq!(slept.len(), 0, "{slept:?}");
    }

    #[test]
    fn a_heartbeat_is_written_during_a_wait() {
        // Waits of 5 and 20 seconds at one beat every 5 seconds: 1 beat, then 4.
        let (_, _, _, beats) = drive(
            &[
                Err(("exited with code 202", NETWORK)),
                Err(("x", NETWORK)),
                Ok(()),
            ],
            Duration::from_secs(5),
        );
        assert_eq!(beats, 5);
    }

    #[test]
    fn the_signs_of_a_network_failure_are_known_and_others_are_not() {
        for sign in [
            "ECONNRESET",
            "connect ECONNREFUSED 1.2.3.4:443",
            "ETIMEDOUT",
            "getaddrinfo EAI_AGAIN registry.npmjs.org",
            "curl: Could not resolve host: repo.hex.pm",
        ] {
            assert!(failed_on_the_network(sign), "{sign}");
        }
        assert!(!failed_on_the_network("error TS2304: cannot find name"));
    }
}
