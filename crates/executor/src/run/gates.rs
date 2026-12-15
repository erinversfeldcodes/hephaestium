//! Running the repository's gates and its stack in the workspace.

use std::fmt::Write as _;
use std::io::Write;
use std::path::Path;
use std::time::{Duration, Instant};

use contracts::v1alpha1::event::Kind;
use contracts::v1alpha1::{GateFinished, GateStarted};
use heph::gate;
use heph::manifest::Manifest;

use super::{Refused, beating, environment, say};
use crate::deliver;
use crate::git;
use crate::secrets::Secrets;
use crate::stream::{Phase, Stream};

/// How many of its last lines a gate that failed is remembered by, and how many bytes of them.
const GATE_TAIL_LINES: usize = 60;

const GATE_TAIL_BYTES: usize = 4_000;

/// How many of a gate's last lines the run record keeps for the dashboard.
const GATE_RECORD_LINES: usize = 40;

/// Gates that did not pass: what the run says, and each one that did not with what it printed
/// last, so the implementing agent can be told.
pub(super) struct GatesFailed {
    pub(super) summary: String,
    pub(super) checks: Vec<contracts::v1alpha1::FailedCheck>,
}

impl GatesFailed {
    /// What the run says when it ends on them: the summary, and what each printed.
    pub(super) fn with_output(&self) -> String {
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
    crate::text::end_of(&text, GATE_TAIL_BYTES).to_owned()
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
    // A gate's secret is the one the executor holds, or else the environment's. The database of a
    // contained run is the one started for it, and no other.
    let lookup = |variable: &str| -> Option<String> {
        if let Some(database) = crate::toolenv::declared(variable, environment) {
            return database;
        }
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
pub(super) fn run_gates<W: Write>(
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
    let changed = match git::changed_files(workspace, since) {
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
                emit_gate_result(stream, name, &result, &printed)?;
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
    // Typed, so that it is read for any lifetime of the name it is asked about.
    let lookup = |variable: &str| -> Option<String> {
        if let Some(database) = crate::toolenv::declared(variable, environment) {
            return database;
        }
        secrets
            .gate(variable)
            .map(str::to_owned)
            .or_else(|| environment(variable))
    };
    let ran = beating(heartbeat, stream, |tick| {
        crate::stack::run(
            crate::stack::Launch {
                manifest,
                stack: declared,
                workspace,
                lookup,
                services: &crate::stack::provided(),
                deadline,
                printed: &printed,
            },
            tick.reborrow(),
        )
    })?;
    if let Some(reason) = &ran.failure {
        failures.push(format!("gate {name}: {reason}"));
        checks.push(failed_gate(name, "failed".to_owned(), gate_tail(&printed)));
    }
    emit_gate_result(stream, name, &ran.result, &printed)
}

/// Say that a gate finished: its result as the gate produced it, and the last lines it printed,
/// which the record keeps beside the result.
fn emit_gate_result<W: Write>(
    stream: &mut Stream<'_, W>,
    name: &str,
    result: &impl serde::Serialize,
    printed: &heph::process::Tail,
) -> Result<(), Refused> {
    let value = serde_json::to_value(result).map_err(|e| Refused(e.to_string()))?;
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
