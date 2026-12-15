//! Running one workload: prepare a workspace, play the agent, say how it ended.

use std::cell::{Cell, RefCell};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use contracts::v1alpha1::agent_runtime::Kind as AgentKind;
use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::finished::Outcome;
use contracts::v1alpha1::step::Kind as StepKind;
use contracts::v1alpha1::{Heartbeat, RunRecord, Started, Step, Workload};
use heph::manifest::Manifest;
use heph::process::Tick;

use crate::adapter::{Adapter, Stub};
use crate::agent::{self, End};
use crate::claude_code::ClaudeCode;
use crate::cli::Options;
use crate::deliver;
use crate::redact::Redactor;
use crate::secrets::{self, Secrets};
use crate::stream::{Layer, ReachKind, Stream};
use crate::{transcript, workload};

mod before_push;
mod bootstrap;
mod delivery;
mod gates;
mod judging;
mod log;
mod merge;
mod revision;
mod steps;

pub use self::bootstrap::NO_CONTAINER;
pub use self::log::{for_the_log, keep_out_of_the_log, say};

use self::before_push::{read_before_push, reads_before_push};
use self::bootstrap::{Begun, begin, with_own_change};
use self::delivery::{blocked_reason_for, deliver_if_asked, draft_for_resolved, stops_to_ask};
use self::gates::run_gates;
use self::judging::{
    Diagnosing, Said, diagnose_if_asked, judge_skills_if_asked, judged, keep, snapshot_if_read_only,
};
use self::merge::{Carried, Merge, carry_if, conclude_conflict, resolve_merge, with_conflict};
use self::revision::with_branch;
use self::steps::{step_finished, step_started};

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
    // What the workload has spent on every agent it has run, so that asking the agent a
    // second time spends from the budget the first left and not from a new one.
    let spent = Cell::new(0.0_f64);
    // Which agents the run started and what each spent, when it reads its own change.
    let steps = RefCell::new(Vec::<Step>::new());
    // When the run began, so that asking the agent again is held to the time the run has left.
    let started = Instant::now();
    let asking = Asking {
        adapter: adapter.as_ref(),
        options,
        secrets,
        spent: &spent,
        steps: &steps,
        started,
        deadline: deadline_of(&workload, started),
        asked: Cell::new(false),
    };
    let mut verdict: Option<Said> = None;
    // A ticket whose list of paths could not be read is put to a person before a workspace is
    // made or an agent is paid: whatever it changed could not be held to a list nobody can read.
    let begun = match unusable_list(&workload) {
        Some(question) => {
            stream.ask(&question);
            Begun::Ended(
                Outcome::Blocked,
                "the ticket's list of the paths it may change cannot be used, and a person is asked to put it right".to_owned(),
            )
        }
        None => begin(
            options,
            &workload,
            &workspace,
            secrets,
            asking.deadline,
            &mut stream,
        )?,
    };
    let (outcome, reason) = match begun {
        Begun::Ready {
            manifest,
            since,
            conflict,
        } => {
            // What the agent is told, when the base conflicted with the branch, includes the
            // commits that came in and the files in conflict.
            let told = with_branch(&with_conflict(&workload, conflict.as_ref()), &manifest);
            match work(
                &asking,
                &told,
                &workspace,
                (&manifest, since, conflict.as_ref()),
                &mut stream,
            )? {
                Worked::Ended(outcome, reason) => (outcome, reason),
                Worked::Read(said) => {
                    verdict = Some(said);
                    (Outcome::Completed, String::new())
                }
                Worked::WorkspaceUnread(reason) => {
                    return finish_failed(
                        stream,
                        &told,
                        &reason,
                        options,
                        executor_version,
                        &redactor,
                    );
                }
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

/// What a person is asked when the workload's ticket names a list of paths that could not be used.
fn unusable_list(workload: &Workload) -> Option<String> {
    // What only reads changes nothing, so no list holds it.
    if workload.reads_only() {
        return None;
    }
    let problem = &workload.ticket.as_ref()?.change_paths_problem;
    (!problem.is_empty()).then(|| crate::change_paths::problem_question(problem))
}

/// How the work of a run that began ended.
enum Worked {
    /// With this outcome and why.
    Ended(Outcome, String),
    /// A run that only reads, and the verdict it left.
    Read(Said),
    /// The workspace of a run that must change nothing could not be looked at beforehand, so the
    /// run is ended failed before its agent is asked anything.
    WorkspaceUnread(String),
}

/// The agent's own part of the run: ask it, then judge what it left if the run only reads, or
/// finish the run's work if it makes a change.
fn work<W: Write>(
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    (manifest, since, conflict): (&Manifest, String, Option<&Merge>),
    stream: &mut Stream<'_, W>,
) -> Result<Worked, Refused> {
    // A review or an evaluation is held to changing nothing, so what the
    // workspace is before the agent runs is kept to compare with what it is after.
    let before = match snapshot_if_read_only(workload, workspace) {
        Ok(before) => before,
        Err(reason) => return Ok(Worked::WorkspaceUnread(reason)),
    };
    let ended = run_first_agent(asking, workload, workspace, stream)?;
    Ok(match ended {
        End::Done if workload.reads_only() => {
            match judged(workload, workspace, before.as_ref(), stream.account()) {
                Ok(said) => Worked::Read(said),
                Err(reason) => Worked::Ended(Outcome::Failed, reason),
            }
        }
        End::Done => {
            let (outcome, reason) = finish_first_run(
                asking, workload, workspace, manifest, since, conflict, stream,
            )?;
            Worked::Ended(outcome, reason)
        }
        stopped => {
            let (outcome, reason) = stopped.into_outcome();
            Worked::Ended(outcome, reason)
        }
    })
}

/// What the run left beside its workspace that the record says: the loads it made under the
/// bounded helper, and the observations of live systems it ran.
fn note_what_the_run_left(record: &mut RunRecord, workspace: &Path) {
    record.loads = agent::loads_of(workspace);
    // What the agent proposed is read once the run has an outcome of its own. A run that failed,
    // timed out or was stopped may have been cut off in the middle of writing it.
    if matches!(
        Outcome::try_from(record.outcome),
        Ok(Outcome::Completed | Outcome::Blocked | Outcome::PushedWithoutPullRequest)
    ) {
        let proposed = crate::followups::read(workspace);
        record.follow_ups = proposed.entries;
        record.follow_ups_note = proposed.note;
    }
    let refusals = crate::observe::refused(workspace)
        .into_iter()
        .map(|(name, why)| (Layer::Observation, format!("observe {name}"), why))
        .chain(
            record
                .loads
                .iter()
                .filter(|load| !load.refused.is_empty())
                .map(|load| (Layer::Load, load.command.clone(), load.refused.clone())),
        )
        .collect::<Vec<_>>();
    record
        .refused
        .extend(
            refusals
                .into_iter()
                .map(|(layer, what, why)| contracts::v1alpha1::Refused {
                    layer: layer.name().to_owned(),
                    what: what.chars().take(300).collect(),
                    why,
                }),
        );
    record
        .reached
        .extend(crate::observe::made(workspace).into_iter().map(|name| {
            contracts::v1alpha1::Reached {
                kind: ReachKind::Observation.name().to_owned(),
                target: name,
            }
        }));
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
    asking: &Asking<'_>,
    workload: &Workload,
    workspace: &Path,
    stream: &mut Stream<'_, W>,
) -> Result<End, Refused> {
    let told = asking.options.deliver
        && asking.secrets.get(secrets::GITHUB_TOKEN).is_some()
        && reads_before_push(workload);
    if told {
        step_started(stream, StepKind::Implementation, 0, "")?;
    }
    let ended = agent::run(
        asking.adapter,
        workload,
        workspace,
        asking.options.heartbeat,
        asking.secrets,
        asking.spent,
        stream,
    )?;
    if told {
        step_finished(stream, StepKind::Implementation, 0, "", "")?;
    }
    Ok(ended)
}

/// Contain what the run starts in the container the options name, or nothing when they name none.
/// A container whose network is not limited is not started unless the operator said so.
fn contain(options: &Options) -> Result<(), Refused> {
    let container = &options.container;
    let kept = options.record.with_file_name(heph::attach::CONTAINER_FILE);
    let Some(image) = &container.image else {
        heph::container::set(None);
        let _ = std::fs::remove_file(&kept);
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
    // What a person who later drops into the run needs to start the same container. Without it,
    // `heph attach` refuses the run, and never guesses at one.
    let _ = std::fs::write(
        &kept,
        serde_json::json!({
            "image": image,
            "network": container.network,
            "proxy": container.proxy,
            "openNetwork": container.open,
        })
        .to_string(),
    );
    Ok(())
}

/// Contain what the run starts from here on in `image`, which the repository's manifest named or
/// the worker's own is, under the limits the run was already given, and keep it for a person who
/// later drops into the run.
fn use_image(options: &Options, image: &str) {
    heph::container::use_image(image);
    let kept = options.record.with_file_name(heph::attach::CONTAINER_FILE);
    let Ok(text) = fs::read_to_string(&kept) else {
        return;
    };
    if let Ok(mut value) = serde_json::from_str::<serde_json::Value>(&text) {
        value["image"] = serde_json::Value::String(image.to_owned());
        let _ = fs::write(&kept, value.to_string());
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
        return Ok((Outcome::Blocked, blocked_reason_for(workload, workspace)));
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

/// Where the environment is read from, for what a gate needs and whether the
/// toolchain is already entered.
fn environment(name: &str) -> Option<String> {
    std::env::var(name).ok()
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
